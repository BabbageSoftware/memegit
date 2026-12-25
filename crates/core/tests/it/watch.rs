//! Change detection on real repositories and the real file system watcher.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::common::TestRepo;
use memegit_core::watch::{self, ChangeScope, Watcher};

/// Every callback the watcher made, in order.
#[derive(Clone, Default)]
struct Calls(Arc<Mutex<Vec<Vec<ChangeScope>>>>);

impl Calls {
    fn watch(&self, t: &TestRepo) -> Watcher {
        let calls = self.clone();
        let watcher = watch::watch(&t.repo(), move |scopes| {
            calls.0.lock().unwrap().push(scopes)
        })
        .expect("start watching");
        // Let the stream start before the test changes anything.
        std::thread::sleep(Duration::from_millis(300));
        self.0.lock().unwrap().clear();
        watcher
    }

    fn all(&self) -> Vec<Vec<ChangeScope>> {
        self.0.lock().unwrap().clone()
    }

    /// Waits up to five seconds for a callback that includes `scope`.
    fn wait_for(&self, scope: ChangeScope) -> bool {
        wait_until(Duration::from_secs(5), || {
            self.all().iter().any(|scopes| scopes.contains(&scope))
        })
    }
}

fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

#[test]
fn classify_sorts_paths() {
    let workdir = Path::new("/work/repo");
    let git_dir = Path::new("/work/repo/.git");
    let classify = |rel: &str| watch::classify(git_dir, workdir, &workdir.join(rel));
    assert_eq!(classify(".git/index"), Some(ChangeScope::Index));
    for refs in [
        ".git/HEAD",
        ".git/refs/heads/x",
        ".git/packed-refs",
        ".git/MERGE_HEAD",
    ] {
        assert_eq!(classify(refs), Some(ChangeScope::Refs), "{refs}");
    }
    // Every fetch rewrites FETCH_HEAD, even one that brought nothing; memegit shows
    // nothing from it, and a fetch that changed a reference changes `refs/` as well.
    for ignored in [".git/objects/ab/cd", ".git/index.lock", ".git/FETCH_HEAD"] {
        assert_eq!(classify(ignored), None, "{ignored}");
    }
    assert_eq!(classify("src/a.rs"), Some(ChangeScope::Worktree));
    assert_eq!(
        watch::classify(git_dir, workdir, Path::new("/elsewhere/a.rs")),
        None
    );
}

#[test]
fn changes_are_reported_by_scope() {
    let t = TestRepo::new();
    t.write("a.txt", b"one\n");
    t.commit("first");
    let calls = Calls::default();
    let _watcher = calls.watch(&t);

    t.write("a.txt", b"two\n");
    assert!(calls.wait_for(ChangeScope::Worktree), "{:?}", calls.all());
    t.git(&["add", "a.txt"]);
    assert!(calls.wait_for(ChangeScope::Index), "{:?}", calls.all());
    t.git(&["commit", "-q", "-m", "second"]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
}

#[test]
fn ignored_directory_changes_do_not_fire() {
    let t = TestRepo::new();
    t.write(".gitignore", b"node_modules/\ntarget/\n");
    t.commit("ignore");
    t.write("node_modules/.keep", b"");
    let calls = Calls::default();
    let _watcher = calls.watch(&t);

    for i in 0..200 {
        t.write(&format!("node_modules/pkg{}/lib/index{i}.js", i % 10), b"x");
        t.write(&format!("target/debug/deps/{i}.o"), b"x");
    }
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(calls.all(), Vec::<Vec<ChangeScope>>::new());

    t.write("src/kept.rs", b"x");
    assert!(
        calls.wait_for(ChangeScope::Worktree),
        "the watcher still works"
    );
}

#[test]
fn ten_thousand_events_produce_at_most_three_callbacks() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let calls = Calls::default();
    let _watcher = calls.watch(&t);

    let start = Instant::now();
    std::thread::scope(|scope| {
        for writer in 0..4 {
            let t = &t;
            scope.spawn(move || {
                for i in 0..2_500 {
                    t.write(&format!("many/{writer}/{i}.txt"), b"x");
                }
            });
        }
    });
    let writing = start.elapsed();
    std::thread::sleep(Duration::from_secs(1));
    let all = calls.all();
    assert!(
        (1..=3).contains(&all.len()),
        "{} callbacks for 10,000 files written in {writing:?}: {all:?}",
        all.len()
    );
    assert!(all.iter().all(|s| s == &[ChangeScope::Worktree]));
}

#[test]
fn deleting_the_workdir_reports_gone_without_panicking() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let gone = Arc::new(AtomicBool::new(false));
    let calls = Calls::default();
    let watcher = {
        let (gone, calls) = (gone.clone(), calls.clone());
        watch::watch_with_gone(
            &t.repo(),
            move |scopes| calls.0.lock().unwrap().push(scopes),
            move || gone.store(true, Ordering::SeqCst),
        )
        .expect("start watching")
    };
    std::thread::sleep(Duration::from_millis(300));

    std::fs::remove_dir_all(t.path()).unwrap();
    assert!(
        wait_until(Duration::from_secs(5), || gone.load(Ordering::SeqCst)),
        "gone was reported"
    );
    // Nothing more is reported once the folder is gone, and dropping the watcher is prompt.
    let after = calls.all().len();
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(calls.all().len(), after);
    let start = Instant::now();
    drop(watcher);
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn dropping_the_watcher_stops_callbacks() {
    let t = TestRepo::new();
    let calls = Calls::default();
    let watcher = calls.watch(&t);
    drop(watcher);
    t.write("a.txt", b"a\n");
    std::thread::sleep(Duration::from_millis(500));
    assert!(calls.all().is_empty());
}

/// Watches the repository at `path` (not necessarily a `TestRepo`'s own folder).
fn watch_path(calls: &Calls, path: &Path) -> Watcher {
    let repo = memegit_core::Repo::open_isolated(path).expect("open");
    let sink = calls.clone();
    let watcher = watch::watch(&repo, move |scopes| sink.0.lock().unwrap().push(scopes))
        .expect("start watching");
    std::thread::sleep(Duration::from_millis(300));
    calls.0.lock().unwrap().clear();
    watcher
}

#[test]
fn a_linked_worktree_sees_its_commits_and_branches() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let linked = t.path().parent().unwrap().join("linked");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "feature",
        linked.to_str().unwrap(),
    ]);
    let calls = Calls::default();
    let _watcher = watch_path(&calls, &linked);

    std::fs::write(linked.join("b.txt"), b"b\n").unwrap();
    let in_linked = |args: &[&str]| {
        let mut all = vec!["-C", linked.to_str().unwrap()];
        all.extend_from_slice(args);
        t.git(&all);
    };
    in_linked(&["add", "b.txt"]);
    assert!(calls.wait_for(ChangeScope::Index), "{:?}", calls.all());
    calls.0.lock().unwrap().clear();
    in_linked(&["commit", "-q", "-m", "in linked"]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
    calls.0.lock().unwrap().clear();
    // A branch made elsewhere lives in the shared refs.
    t.git(&["branch", "other"]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
}

#[test]
fn a_separate_git_dir_sees_index_and_refs() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let separate = t.path().parent().unwrap().join("separate.git");
    t.git(&[
        "init",
        "-q",
        "--separate-git-dir",
        separate.to_str().unwrap(),
    ]);
    let calls = Calls::default();
    let _watcher = calls.watch(&t);

    t.write("b.txt", b"b\n");
    t.git(&["add", "b.txt"]);
    assert!(calls.wait_for(ChangeScope::Index), "{:?}", calls.all());
    t.git(&["commit", "-q", "-m", "second"]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
}

#[test]
fn renaming_the_workdir_away_reports_gone() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let gone = Arc::new(AtomicBool::new(false));
    let watcher = {
        let gone = gone.clone();
        watch::watch_with_gone(
            &t.repo(),
            |_| {},
            move || gone.store(true, Ordering::SeqCst),
        )
        .expect("start watching")
    };
    std::thread::sleep(Duration::from_millis(300));

    let moved = t.path().parent().unwrap().join("moved");
    std::fs::rename(t.path(), &moved).unwrap();
    assert!(
        wait_until(Duration::from_secs(5), || gone.load(Ordering::SeqCst)),
        "gone was reported"
    );
    drop(watcher);
    std::fs::rename(&moved, t.path()).unwrap();
}

#[test]
fn classify_counts_the_worktree_records_as_references() {
    let workdir = Path::new("/work/repo");
    let git_dir = Path::new("/work/repo/.git");
    let classify = |rel: &str| watch::classify(git_dir, workdir, &workdir.join(rel));
    for refs in [
        ".git/worktrees",
        ".git/worktrees/login",
        ".git/worktrees/login/HEAD",
        ".git/worktrees/login/locked",
        ".git/worktrees/login/gitdir",
    ] {
        assert_eq!(classify(refs), Some(ChangeScope::Refs), "{refs}");
    }
    // Another worktree's index and logs are its own tab's business.
    for ignored in [
        ".git/worktrees/login/index",
        ".git/worktrees/login/logs/HEAD",
        ".git/worktrees/login/HEAD.lock",
    ] {
        assert_eq!(classify(ignored), None, "{ignored}");
    }
}

#[test]
fn a_worktree_added_or_removed_outside_the_app_is_a_references_change() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let calls = Calls::default();
    let _watcher = calls.watch(&t);
    let linked = t.path().parent().unwrap().join("linked");
    // Detached: no branch is made, so only the worktree record changes in the main tab.
    t.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        linked.to_str().unwrap(),
    ]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
    calls.0.lock().unwrap().clear();
    t.git(&["worktree", "remove", linked.to_str().unwrap()]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
}

#[test]
fn another_worktree_moving_its_detached_head_is_a_references_change() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let linked = t.path().parent().unwrap().join("linked");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        linked.to_str().unwrap(),
    ]);
    let calls = Calls::default();
    let _watcher = calls.watch(&t);
    t.git(&[
        "-C",
        linked.to_str().unwrap(),
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "x",
    ]);
    assert!(calls.wait_for(ChangeScope::Refs), "{:?}", calls.all());
}

#[test]
fn a_worktree_nested_in_the_working_folder_causes_no_status_reads() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let nested = t.path().join("nested/wt");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        nested.to_str().unwrap(),
    ]);
    let calls = Calls::default();
    let _watcher = calls.watch(&t);
    for i in 0..20 {
        std::fs::write(nested.join(format!("f{i}.txt")), b"x\n").unwrap();
    }
    std::thread::sleep(Duration::from_millis(800));
    assert!(
        calls
            .all()
            .iter()
            .all(|s| !s.contains(&ChangeScope::Worktree)),
        "{:?}",
        calls.all()
    );
    // The main working folder is still watched.
    t.write("b.txt", b"b\n");
    assert!(calls.wait_for(ChangeScope::Worktree), "{:?}", calls.all());
}

#[test]
fn a_fetch_that_brings_nothing_in_a_linked_worktree_is_no_references_change_anywhere() {
    // Auto fetch's rule: a background fetch that changed nothing causes no references
    // read. In a linked worktree Git writes FETCH_HEAD under `worktrees/<id>/`, which the
    // main tab watches as worktree records; that file is none of them.
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"a\n");
    seed.commit("first");
    seed.git(&["push", "-q", "origin", "main"]);
    let t = TestRepo::clone_from(&remote);
    let linked = t.path().parent().unwrap().join("linked");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        linked.to_str().unwrap(),
    ]);
    let main_calls = Calls::default();
    let _main = main_calls.watch(&t);
    let linked_calls = Calls::default();
    let _linked = watch_path(&linked_calls, &linked);
    for _ in 0..3 {
        t.git(&[
            "-C",
            linked.to_str().unwrap(),
            "fetch",
            "-q",
            "--prune",
            "origin",
        ]);
    }
    assert!(
        std::fs::read_dir(t.path().join(".git/worktrees"))
            .unwrap()
            .flatten()
            .any(|e| e.path().join("FETCH_HEAD").exists()),
        "the fetch wrote its FETCH_HEAD in the worktree's record"
    );
    std::thread::sleep(Duration::from_millis(800));
    for (who, calls) in [("main", &main_calls), ("linked", &linked_calls)] {
        assert!(
            calls.all().iter().all(|s| !s.contains(&ChangeScope::Refs)),
            "{who}: {:?}",
            calls.all()
        );
    }
}

/// B89: a change to a tracked file inside an ignored folder refreshes the status, as
/// `git status` shows it; untracked files there still wake nothing.
#[test]
fn a_tracked_file_in_an_ignored_folder_wakes_the_status() {
    let t = TestRepo::new();
    t.write("vendor/kept.txt", b"one\n");
    t.commit("tracked");
    t.write(".gitignore", b"vendor/\n");
    t.commit("ignore");
    let calls = Calls::default();
    let _watcher = calls.watch(&t);

    t.write("vendor/untracked.txt", b"x");
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(calls.all(), Vec::<Vec<ChangeScope>>::new());

    t.write("vendor/kept.txt", b"two\n");
    assert!(calls.wait_for(ChangeScope::Worktree), "{:?}", calls.all());
}

/// B90: in a linked worktree, a change to the common directory's `info/exclude` is a
/// working tree change and resets the remembered ignore answers.
#[test]
fn a_linked_worktree_sees_the_common_info_exclude_change() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let linked = t.path().parent().unwrap().join("linked");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "feature",
        linked.to_str().unwrap(),
    ]);
    let calls = Calls::default();
    let _watcher = watch_path(&calls, &linked);

    // Seen, so the ignore rules are read and remembered.
    std::fs::write(linked.join("first.tmp"), b"x").unwrap();
    assert!(calls.wait_for(ChangeScope::Worktree), "{:?}", calls.all());
    std::thread::sleep(Duration::from_millis(300));
    calls.0.lock().unwrap().clear();

    std::fs::create_dir_all(t.path().join(".git/info")).unwrap();
    std::fs::write(t.path().join(".git/info/exclude"), b"*.tmp\n").unwrap();
    assert!(calls.wait_for(ChangeScope::Worktree), "{:?}", calls.all());
    std::thread::sleep(Duration::from_millis(300));
    calls.0.lock().unwrap().clear();

    std::fs::write(linked.join("second.tmp"), b"x").unwrap();
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(calls.all(), Vec::<Vec<ChangeScope>>::new());
}

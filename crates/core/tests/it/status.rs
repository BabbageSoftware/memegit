//! Working tree status against real repositories. Every test checks that the `git` and
//! `gix` implementations agree, so the benchmark compares two correct answers.

use crate::common::TestRepo;
use memegit_core::platform::locate_git;
use memegit_core::read::commits::{ChangeKind, FileChange};
use memegit_core::read::status::{self, OpKind, Status};

/// The status of `t` from both implementations, which must agree with each other and
/// with the one memegit ships.
fn status_of(t: &TestRepo) -> Status {
    let repo = t.repo();
    let git = locate_git().expect("git is installed");
    let by_git = status::status_with_git(&repo, &git).expect("git status");
    let by_gix = status::status_with_gix(&repo).expect("gix status");
    assert_eq!(by_git, by_gix, "the git and gix implementations disagree");
    assert_eq!(crate::common::status(&repo).expect("status"), by_git);
    by_git
}

fn change(path: &str, kind: ChangeKind) -> FileChange {
    FileChange {
        path: path.into(),
        old_path: None,
        kind,
    }
}

fn renamed(from: &str, to: &str) -> FileChange {
    FileChange {
        path: to.into(),
        old_path: Some(from.into()),
        kind: ChangeKind::Renamed,
    }
}

/// `f.txt` changed differently on `main` and on `other`; `main` is checked out.
fn diverged() -> TestRepo {
    let t = TestRepo::new();
    t.write("f.txt", b"base\n");
    t.commit("base");
    t.git(&["checkout", "-q", "-b", "other"]);
    t.write("f.txt", b"other\n");
    t.write("g.txt", b"only on other\n");
    t.commit("other");
    t.git(&["checkout", "-q", "main"]);
    t.write("f.txt", b"main\n");
    t.commit("main");
    t
}

#[test]
fn staged_unstaged_and_untracked_are_separated() {
    let t = TestRepo::new();
    for name in ["a.txt", "b.txt", "c.txt"] {
        t.write(name, b"one\n");
    }
    t.commit("first");
    t.write("a.txt", b"two\n");
    t.write("d.txt", b"new\n");
    t.git(&["add", "a.txt", "d.txt"]);
    t.write("b.txt", b"two\n");
    std::fs::remove_file(t.path().join("c.txt")).unwrap();
    t.write("e.txt", b"untracked\n");
    t.write("newdir/x.txt", b"x\n");
    t.write("newdir/deeper/y.txt", b"y\n");

    let s = status_of(&t);
    assert_eq!(
        s.staged,
        [
            change("a.txt", ChangeKind::Modified),
            change("d.txt", ChangeKind::Added)
        ]
    );
    assert_eq!(
        s.unstaged,
        [
            change("b.txt", ChangeKind::Modified),
            change("c.txt", ChangeKind::Deleted),
            change("e.txt", ChangeKind::Untracked),
            change("newdir/", ChangeKind::Untracked),
        ]
    );
    assert!(s.conflicted.is_empty());
    assert_eq!(s.in_progress, None);
}

#[test]
fn status_works_in_an_empty_repository() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.git(&["add", "a.txt"]);
    t.write("b.txt", b"b\n");

    let s = status_of(&t);
    assert_eq!(s.staged, [change("a.txt", ChangeKind::Added)]);
    assert_eq!(s.unstaged, [change("b.txt", ChangeKind::Untracked)]);
}

#[test]
fn a_file_can_be_both_staged_and_unstaged() {
    let t = TestRepo::new();
    t.write("a.txt", b"one\n");
    t.commit("first");
    t.write("a.txt", b"two\n");
    t.git(&["add", "a.txt"]);
    t.write("a.txt", b"three\n");

    let s = status_of(&t);
    assert_eq!(s.staged, [change("a.txt", ChangeKind::Modified)]);
    assert_eq!(s.unstaged, [change("a.txt", ChangeKind::Modified)]);
}

#[test]
fn renames_are_detected_in_the_index() {
    let t = TestRepo::new();
    t.write(
        "old.txt",
        b"a line long enough to be recognised after the move\n",
    );
    t.commit("first");
    t.git(&["mv", "old.txt", "new.txt"]);

    let s = status_of(&t);
    assert_eq!(s.staged, [renamed("old.txt", "new.txt")]);
    assert!(s.unstaged.is_empty());
}

#[test]
fn conflicted_paths_are_listed_once() {
    let t = diverged();
    t.git(&["checkout", "-q", "other"]);
    t.write("h.txt", b"added on other\n");
    t.commit("h on other");
    t.git(&["checkout", "-q", "main"]);
    t.write("h.txt", b"added on main\n");
    t.commit("h on main");
    assert!(!t.try_git(&["merge", "other"]), "the merge conflicts");

    let s = status_of(&t);
    assert_eq!(s.conflicted, ["f.txt", "h.txt"]);
    assert_eq!(s.staged, [change("g.txt", ChangeKind::Added)]);
    assert!(s.unstaged.is_empty());
    assert_eq!(s.in_progress, Some(OpKind::Merge));
}

#[test]
fn in_progress_reports_each_operation() {
    let t = diverged();
    assert!(!t.try_git(&["merge", "other"]));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::Merge));

    let t = diverged();
    assert!(!t.try_git(&["rebase", "other"]));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::Rebase));

    let t = diverged();
    assert!(!t.try_git(&["cherry-pick", "other"]));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::CherryPick));

    let t = TestRepo::new();
    t.write("f.txt", b"base\n");
    t.commit("base");
    t.write("f.txt", b"one\n");
    let one = t.commit("one");
    t.write("f.txt", b"two\n");
    t.commit("two");
    assert!(!t.try_git(&["revert", "--no-edit", &one]));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::Revert));

    let t = diverged();
    assert_eq!(status_of(&t).in_progress, None);
}

/// What `git status` itself says is in progress: the oracle for the sequencer cases.
fn git_says_in_progress(t: &TestRepo) -> Option<OpKind> {
    let text = t.git(&["status"]);
    if text.contains("You are currently cherry-picking")
        || text.contains("Cherry-pick currently in progress")
    {
        Some(OpKind::CherryPick)
    } else if text.contains("You are currently reverting")
        || text.contains("Revert currently in progress")
    {
        Some(OpKind::Revert)
    } else {
        None
    }
}

#[test]
fn a_multi_commit_pick_or_revert_stopped_between_commits_is_in_progress() {
    // `other` gets a second commit; its first conflicts with `main`.
    let t = diverged();
    t.git(&["checkout", "-q", "other"]);
    t.write("k.txt", b"second\n");
    t.commit("second on other");
    t.git(&["checkout", "-q", "main"]);
    assert!(!t.try_git(&["cherry-pick", "other~1", "other"]));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::CherryPick));
    // Resolving and committing by hand ends the first pick: only `sequencer/` is left.
    t.write("f.txt", b"resolved\n");
    t.git(&["add", "f.txt"]);
    t.git(&["commit", "-q", "--no-edit"]);
    assert!(!t.path().join(".git/CHERRY_PICK_HEAD").exists());
    assert!(t.path().join(".git/sequencer/todo").exists());
    assert_eq!(git_says_in_progress(&t), Some(OpKind::CherryPick));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::CherryPick));

    let t = TestRepo::new();
    t.write("f.txt", b"base\n");
    t.commit("base");
    t.write("f.txt", b"one\n");
    let one = t.commit("one");
    t.write("g.txt", b"g\n");
    let two = t.commit("two");
    t.write("f.txt", b"three\n");
    t.commit("three");
    // Reverting `one` conflicts with `three`; `two` would follow it.
    assert!(!t.try_git(&["revert", "--no-edit", &one, &two]));
    t.write("f.txt", b"resolved\n");
    t.git(&["add", "f.txt"]);
    t.git(&["commit", "-q", "--no-edit"]);
    assert!(!t.path().join(".git/REVERT_HEAD").exists());
    assert_eq!(git_says_in_progress(&t), Some(OpKind::Revert));
    assert_eq!(status_of(&t).in_progress, Some(OpKind::Revert));
}

#[test]
fn ignored_files_are_absent() {
    let t = TestRepo::new();
    t.write(".gitignore", b"target/\n*.log\n");
    t.commit("ignore");
    t.write("target/debug/out.bin", b"\0\x01");
    t.write("debug.log", b"log\n");
    t.write("src/debug.log", b"log\n");
    t.write("kept.txt", b"kept\n");

    let s = status_of(&t);
    assert_eq!(s.unstaged, [change("kept.txt", ChangeKind::Untracked)]);
    assert!(s.staged.is_empty());
}

#[test]
fn paths_with_spaces_quotes_newline_and_leading_dash_are_exact() {
    let t = TestRepo::new();
    let tracked = [
        "with space.txt",
        "quote\"d 'both'.txt",
        "new\nline.txt",
        "-dash.txt",
        "ünïcödé.txt",
    ];
    for name in tracked {
        t.write(
            name,
            format!("{name} first contents, long enough to rename\n").as_bytes(),
        );
    }
    t.commit("awkward names");
    for name in &tracked[..3] {
        t.write(name, b"changed\n");
    }
    t.git(&["mv", "--", "-dash.txt", "-moved dash.txt"]);
    t.write("-new \"file\"\n.txt", b"untracked\n");

    let s = status_of(&t);
    assert_eq!(s.staged, [renamed("-dash.txt", "-moved dash.txt")]);
    let mut expected = vec![
        change("with space.txt", ChangeKind::Modified),
        change("quote\"d 'both'.txt", ChangeKind::Modified),
        change("new\nline.txt", ChangeKind::Modified),
        change("-new \"file\"\n.txt", ChangeKind::Untracked),
    ];
    expected.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(s.unstaged, expected);
}

#[test]
fn a_missing_working_tree_is_an_error_not_a_panic() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let repo = t.repo();
    std::fs::remove_dir_all(t.path()).unwrap();
    assert!(crate::common::status(&repo).is_err());
    assert!(status::status_with_gix(&repo).is_err());
}

#[test]
fn untracked_files_deep_in_large_folders_are_found_once() {
    // Enough tracked files under `src/` that the search for untracked files splits it.
    let t = TestRepo::new();
    t.write(".gitignore", b"build/\n");
    for dir in ["a", "b", "c/d"] {
        for i in 0..20 {
            t.write(&format!("src/{dir}/f{i}.txt"), b"tracked\n");
        }
    }
    t.write("top.txt", b"tracked\n");
    t.commit("tree");
    t.write("src/a/new.txt", b"untracked\n");
    t.write("src/c/d/e/deep.txt", b"untracked\n");
    t.write("src/newdir/x.txt", b"untracked\n");
    t.write("src/b/build/out.o", b"ignored\n");
    t.write("src/only-ignored/build/out.o", b"ignored\n");
    t.write("loose.txt", b"untracked\n");

    let s = status_of(&t);
    assert_eq!(
        s.unstaged,
        [
            change("loose.txt", ChangeKind::Untracked),
            change("src/a/new.txt", ChangeKind::Untracked),
            change("src/c/d/e/", ChangeKind::Untracked),
            change("src/newdir/", ChangeKind::Untracked),
        ]
    );
}

#[test]
fn a_tree_with_many_top_level_entries_is_walked_whole() {
    let t = TestRepo::new();
    for i in 0..150 {
        t.write(&format!("tracked{i}.txt"), b"tracked\n");
        t.write(&format!("dir{i}/f.txt"), b"tracked\n");
    }
    t.commit("wide");
    t.write("dir7/new.txt", b"untracked\n");
    t.write("untracked/x.txt", b"untracked\n");
    t.write("zz.txt", b"untracked\n");

    let s = status_of(&t);
    assert_eq!(
        s.unstaged,
        [
            change("dir7/new.txt", ChangeKind::Untracked),
            change("untracked/", ChangeKind::Untracked),
            change("zz.txt", ChangeKind::Untracked),
        ]
    );
}

#[test]
fn intent_to_add_is_an_unstaged_addition() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    t.write("later.txt", b"later\n");
    t.git(&["add", "-N", "later.txt"]);

    let s = status_of(&t);
    assert!(s.staged.is_empty());
    assert_eq!(s.unstaged, [change("later.txt", ChangeKind::Added)]);
}

/// Runs a command that is not `git` in the working tree; panics on failure.
fn run(t: &TestRepo, program: &str, args: &[&str]) {
    let ok = std::process::Command::new(program)
        .args(args)
        .current_dir(t.path())
        .status()
        .expect("run command")
        .success();
    assert!(ok, "{program} {args:?} failed");
}

#[test]
fn type_changes_are_reported() {
    let t = TestRepo::new();
    t.write("link.txt", b"was a file\n");
    t.write("dir", b"was a file\n");
    t.write("target.txt", b"target\n");
    t.commit("files");
    std::fs::remove_file(t.path().join("link.txt")).unwrap();
    run(&t, "ln", &["-s", "target.txt", "link.txt"]);
    std::fs::remove_file(t.path().join("dir")).unwrap();
    t.write("dir/inside.txt", b"now a folder\n");

    let s = status_of(&t);
    assert_eq!(
        s.unstaged,
        [
            // Git lists no `dir/` here (normal untracked mode): only the file's deletion.
            change("dir", ChangeKind::Deleted),
            change("link.txt", ChangeKind::TypeChanged),
        ]
    );
}

#[test]
fn a_staged_file_deleted_from_the_working_tree_is_both() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    t.write("c.txt", b"c\n");
    t.git(&["add", "c.txt"]);
    std::fs::remove_file(t.path().join("c.txt")).unwrap();

    let s = status_of(&t);
    assert_eq!(s.staged, [change("c.txt", ChangeKind::Added)]);
    assert_eq!(s.unstaged, [change("c.txt", ChangeKind::Deleted)]);
}

#[test]
fn a_nested_untracked_repository_is_one_folder() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    t.write("nested/file.txt", b"inside\n");
    run(&t, "git", &["-C", "nested", "init", "-q"]);

    let s = status_of(&t);
    assert_eq!(s.unstaged, [change("nested/", ChangeKind::Untracked)]);
}

/// A repository with a submodule `sub` checked out and committed.
fn with_submodule() -> (TestRepo, TestRepo) {
    let sub = TestRepo::new();
    sub.write("s.txt", b"s\n");
    sub.commit("sub first");
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    let url = sub.path().to_str().unwrap().to_owned();
    t.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &url,
        "sub",
    ]);
    t.commit("add submodule");
    (t, sub)
}

#[test]
fn a_clean_submodule_is_not_listed() {
    let (t, _sub) = with_submodule();
    let s = status_of(&t);
    assert_eq!(s, Status::default());
}

#[test]
fn a_submodule_with_a_new_commit_is_modified() {
    let (t, _sub) = with_submodule();
    run(
        &t,
        "git",
        &[
            "-C",
            "sub",
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@e",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "new",
        ],
    );
    let s = status_of(&t);
    assert_eq!(s.unstaged, [change("sub", ChangeKind::Modified)]);
}

#[test]
fn a_submodule_with_only_untracked_content_is_modified() {
    let (t, _sub) = with_submodule();
    t.write("sub/untracked.txt", b"new\n");
    let s = status_of(&t);
    assert_eq!(s.unstaged, [change("sub", ChangeKind::Modified)]);
}

#[test]
fn negated_and_nested_ignore_patterns_apply() {
    let t = TestRepo::new();
    t.write(".gitignore", b"*.log\n!keep.log\n");
    t.write("src/.gitignore", b"gen/\n");
    t.write("src/main.rs", b"fn main() {}\n");
    t.commit("ignores");
    t.write("debug.log", b"log\n");
    t.write("keep.log", b"kept\n");
    t.write("src/gen/out.rs", b"generated\n");
    t.write("gen/top.rs", b"not ignored at the top\n");

    let s = status_of(&t);
    assert_eq!(
        s.unstaged,
        [
            change("gen/", ChangeKind::Untracked),
            change("keep.log", ChangeKind::Untracked),
        ]
    );
}

#[test]
fn a_racily_clean_file_is_still_seen_as_modified() {
    let t = TestRepo::new();
    t.write("a.txt", b"aaaa\n");
    t.commit("first");
    // Same size, and the same modification time as the index: only content tells.
    t.write("a.txt", b"bbbb\n");
    let index = t.path().join(".git/index");
    let when = std::fs::metadata(&index).unwrap().modified().unwrap();
    let file = std::fs::File::options()
        .write(true)
        .open(t.path().join("a.txt"))
        .unwrap();
    file.set_modified(when).unwrap();

    let s = status_of(&t);
    assert_eq!(s.unstaged, [change("a.txt", ChangeKind::Modified)]);
}

#[test]
fn a_case_only_rename_is_a_rename() {
    let t = TestRepo::new();
    t.write(
        "a.txt",
        b"a line long enough to be recognised after the move\n",
    );
    t.commit("first");
    t.git(&["mv", "-f", "a.txt", "A.txt"]);

    let s = status_of(&t);
    assert_eq!(s.staged, [renamed("a.txt", "A.txt")]);
    assert!(s.unstaged.is_empty());
}

/// A repository whose `*.bin` files go through filter driver `probe`, whose clean
/// command is `clean`; `required` as given. `a.bin` is committed, then touched so its
/// stat no longer matches the index and its content must be checked again.
fn filtered(clean: &str, required: bool) -> TestRepo {
    let t = TestRepo::new();
    t.write(".gitattributes", b"*.bin filter=probe\n");
    t.write("a.bin", b"content\n");
    t.commit("init");
    t.git(&["config", "filter.probe.clean", clean]);
    t.git(&["config", "filter.probe.smudge", "cat"]);
    t.git(&[
        "config",
        "filter.probe.required",
        if required { "true" } else { "false" },
    ]);
    // Same content, new modification time: only a content check can tell it unchanged.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    t.write("a.bin", b"content\n");
    t
}

/// A program `name`, in a folder beside the repository, that runs `body`; returns the
/// folder.
fn program(t: &TestRepo, name: &str, body: &str) -> std::path::PathBuf {
    let bin = t.path().parent().unwrap().join("bin");
    crate::common::write_executable(&bin.join(name), &format!("#!/bin/sh\n{body}\n"));
    bin
}

/// The facts that decide the route: reading in-process runs a configured clean filter
/// inside this process, and a required one whose program is missing fails the read.
#[test]
fn the_in_process_read_would_run_a_configured_filter_and_fail_without_its_program() {
    let t = filtered("", false);
    let marker = t.path().join("filter-ran");
    let bin = program(&t, "probe", &format!("touch '{}'\ncat", marker.display()));
    t.git(&[
        "config",
        "filter.probe.clean",
        bin.join("probe").to_str().unwrap(),
    ]);
    status::status_with_gix(&t.repo()).unwrap();
    assert!(marker.exists(), "gix ran the filter's program");

    let t = filtered("memegit-no-such-filter-program clean", true);
    let err = status::status_with_gix(&t.repo()).unwrap_err();
    assert!(
        err.detail
            .unwrap_or_default()
            .contains("memegit-no-such-filter-program")
    );
}

#[test]
fn a_repository_with_a_filter_driver_is_read_by_git_with_the_runner_path() {
    // As Git LFS: required, its program found only on the login shell's PATH. `a.bin` was
    // touched, so reading it needs the filter.
    let t = filtered("lfs-like clean", true);
    let bin = program(&t, "lfs-like", "cat");
    t.write("b.txt", b"staged\n");
    t.git(&["add", "b.txt"]);
    let repo = t.repo();
    assert_eq!(
        status::status_route(&repo).unwrap(),
        status::StatusRoute::Git
    );

    let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
    env.extend(t.isolation_env());
    let git = |env: std::collections::HashMap<String, String>| status::GitStatus {
        git: locate_git().unwrap(),
        env: memegit_core::write::EnvSource::fixed(env),
    };
    // Without the program on its PATH, Git cannot read it either: the PATH given is used.
    assert!(status::status(&repo, &git(env.clone())).is_err());

    let path = format!(
        "{}:{}",
        bin.display(),
        env.get("PATH").cloned().unwrap_or_default()
    );
    env.insert("PATH".into(), path);
    let got = status::status(&repo, &git(env)).expect("git status with the runner's PATH");
    assert_eq!(got.staged, [change("b.txt", ChangeKind::Added)]);
    assert!(got.unstaged.is_empty(), "{:?}", got.unstaged);
}

#[test]
fn a_repository_without_a_filter_driver_is_read_in_process() {
    let t = TestRepo::new();
    t.write(".gitattributes", b"*.txt text eol=lf\n");
    t.write("a.txt", b"one\n");
    t.commit("init");
    // A filter attribute alone, with no driver configured, runs nothing.
    t.write(".gitattributes", b"*.txt filter=unset\n");
    t.git(&["config", "filter.other.required", "true"]);
    assert_eq!(
        status::status_route(&t.repo()).unwrap(),
        status::StatusRoute::InProcess
    );
    t.git(&["config", "filter.other.process", "x"]);
    assert_eq!(
        status::status_route(&t.repo()).unwrap(),
        status::StatusRoute::Git
    );
}

/// B10: a failed `git status` shows Git's output only redacted: no URL credentials and no
/// registered secret, on both the plain and the runner's route.
#[test]
fn a_failed_git_status_shows_git_s_output_without_a_password_or_token() {
    let t = filtered("", true);
    let bin = program(
        &t,
        "leaky",
        "echo 'cannot reach https://me:hunter2@example.com/x with b10-registered-token' >&2\nexit 1",
    );
    t.git(&[
        "config",
        "filter.probe.clean",
        bin.join("leaky").to_str().unwrap(),
    ]);
    memegit_core::oplog::OpLog::new(|_| {}).add_redaction("b10-registered-token".into());
    let repo = t.repo();
    let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
    env.extend(t.isolation_env());
    let routed = status::GitStatus {
        git: locate_git().unwrap(),
        env: memegit_core::write::EnvSource::fixed(env),
    };
    for err in [
        status::status_with_git(&repo, &locate_git().unwrap()).unwrap_err(),
        status::status(&repo, &routed).unwrap_err(),
    ] {
        let detail = err.detail.expect("Git's output is the detail");
        assert!(detail.contains("example.com/x"), "{detail}");
        assert!(!detail.contains("hunter2"), "{detail}");
        assert!(!detail.contains("me:"), "{detail}");
        assert!(!detail.contains("b10-registered-token"), "{detail}");
    }
}

/// B35: a `git status` that does not finish in time is ended with everything it started:
/// a hung filter driver does not survive it.
#[test]
fn a_hung_filter_driver_is_ended_with_git_status() {
    let t = filtered("", true);
    let pid_file = t.path().parent().unwrap().join("filter.pid");
    let bin = program(
        &t,
        "hangs",
        &format!("echo $$ > '{}'\nexec sleep 60", pid_file.display()),
    );
    t.git(&[
        "config",
        "filter.probe.clean",
        bin.join("hangs").to_str().unwrap(),
    ]);
    let err = status::status_with_git(&t.repo(), &locate_git().unwrap()).unwrap_err();
    assert!(err.message.contains("did not finish"), "{err:?}");
    let pid = std::fs::read_to_string(&pid_file)
        .unwrap()
        .trim()
        .to_string();
    let alive = |pid: &str| {
        let out = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .output()
            .unwrap();
        let stat = String::from_utf8_lossy(&out.stdout);
        out.status.success() && !stat.trim().is_empty() && !stat.trim().starts_with('Z')
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while alive(&pid) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let survived = alive(&pid);
    if survived {
        let _ = std::process::Command::new("kill").arg(&pid).status();
    }
    assert!(!survived, "the filter driver survived git status");
}

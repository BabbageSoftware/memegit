//! References and commit details, read with `gix` from real repositories made with `git`.

use std::time::{Duration, Instant};

use crate::common::TestRepo;
use memegit_core::read::commits::{self, ChangeKind, FileChange};
use memegit_core::read::refs::{self, RefTarget};
use memegit_core::{ErrorKind, HeadState};

fn target(name: &str, oid: Option<&str>) -> RefTarget {
    RefTarget {
        name: name.into(),
        oid: oid.map(Into::into),
    }
}

fn change(path: &str, old_path: Option<&str>, kind: ChangeKind) -> FileChange {
    FileChange {
        path: path.into(),
        old_path: old_path.map(Into::into),
        kind,
    }
}

/// Configures `origin` with the default fetch refspec, without contacting anything.
fn add_origin(t: &TestRepo) {
    t.git(&["config", "remote.origin.url", "."]);
    t.git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
}

/// Makes `origin/<branch>` the upstream of local `branch`.
fn track(t: &TestRepo, branch: &str) {
    t.git(&["config", &format!("branch.{branch}.remote"), "origin"]);
    t.git(&[
        "config",
        &format!("branch.{branch}.merge"),
        &format!("refs/heads/{branch}"),
    ]);
}

#[test]
fn lists_locals_remotes_tags_and_stashes() {
    let t = TestRepo::new();
    t.write("a.txt", b"one\n");
    let first = t.commit("first");
    t.git(&["branch", "feature"]);
    t.git(&["tag", "v1.0"]);
    t.git(&["tag", "-a", "v1.1", "-m", "annotated"]);
    add_origin(&t);
    t.git(&["update-ref", "refs/remotes/origin/main", &first]);
    t.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    t.write("a.txt", b"two\n");
    t.git(&["stash", "push", "-q", "-m", "older"]);
    t.write("a.txt", b"three\n");
    t.git(&["stash", "push", "-q", "-m", "newer"]);
    let newest = t.git(&["rev-parse", "stash@{0}"]);
    let oldest = t.git(&["rev-parse", "stash@{1}"]);

    let r = refs::list(&t.repo()).unwrap();

    assert_eq!(r.head, HeadState::Branch("main".into()));
    let locals: Vec<_> = r
        .locals
        .iter()
        .map(|b| (b.name.as_str(), b.oid.as_str(), b.is_head))
        .collect();
    assert_eq!(
        locals,
        [
            ("feature", first.as_str(), false),
            ("main", first.as_str(), true)
        ]
    );
    assert_eq!(
        r.remotes,
        [target("origin/main", Some(&first))],
        "the symbolic origin/HEAD is not listed"
    );
    assert_eq!(
        r.tags,
        [target("v1.0", Some(&first)), target("v1.1", Some(&first))]
    );
    let stashes: Vec<_> = r
        .stashes
        .iter()
        .map(|s| (s.index, s.message.as_str(), s.oid.as_str()))
        .collect();
    assert_eq!(
        stashes,
        [
            (0, "On main: newer", newest.as_str()),
            (1, "On main: older", oldest.as_str())
        ]
    );
}

#[test]
fn remote_names_lists_every_configured_remote_sorted_fetched_or_not() {
    let t = TestRepo::new();
    t.write("a.txt", b"one\n");
    let first = t.commit("first");
    assert_eq!(
        refs::list(&t.repo()).unwrap().remote_names,
        Vec::<String>::new()
    );

    t.git(&["remote", "add", "upstream", "https://github.com/o/up.git"]);
    add_origin(&t);
    t.git(&["update-ref", "refs/remotes/origin/main", &first]);
    let r = refs::list(&t.repo()).unwrap();
    assert_eq!(r.remote_names, ["origin", "upstream"]);
    // `upstream` has no fetched branch and is still listed; only origin's branch is.
    assert_eq!(r.remotes, [target("origin/main", Some(&first))]);
}

#[test]
fn remote_branches_and_tags_carry_the_commit_they_point_at() {
    let t = TestRepo::new();
    t.write("a.txt", b"one\n");
    let first = t.commit("first");
    t.write("a.txt", b"two\n");
    let second = t.commit("second");
    add_origin(&t);
    t.git(&["update-ref", "refs/remotes/origin/old", &first]);
    // Annotated (pointing at the older commit), lightweight, and on a blob.
    t.git(&["tag", "-a", "annotated", "-m", "a tag object", &first]);
    t.git(&["tag", "light"]);
    let blob = t.git(&["rev-parse", "HEAD:a.txt"]);
    t.git(&["tag", "on-blob", &blob]);
    t.git(&[
        "tag",
        "-a",
        "annotated-blob",
        "-m",
        "a tag of a blob",
        &blob,
    ]);

    let r = refs::list(&t.repo()).unwrap();

    assert_eq!(r.remotes, [target("origin/old", Some(&first))]);
    assert_eq!(
        r.tags,
        [
            target("annotated", Some(&first)),
            target("annotated-blob", None),
            target("light", Some(&second)),
            target("on-blob", None),
        ]
    );
}

#[test]
fn ahead_behind_counts_against_upstream() {
    let t = TestRepo::new();
    t.commit("base");
    let remote = t.commit("remote only");
    t.git(&["reset", "-q", "--hard", "HEAD~1"]);
    t.commit("local one");
    t.commit("local two");
    add_origin(&t);
    t.git(&["update-ref", "refs/remotes/origin/main", &remote]);
    track(&t, "main");

    let r = refs::list(&t.repo()).unwrap();

    let main = &r.locals[0];
    assert_eq!(main.name, "main");
    assert_eq!(main.upstream.as_deref(), Some("origin/main"));
    assert_eq!((main.ahead, main.behind), (2, 1));
}

/// Commits made in the same second tie on time, so the walk order depends on their ids;
/// different messages give different ids, and every order must count the same.
#[test]
fn ahead_behind_counts_through_merges() {
    for variant in 0..12 {
        let t = TestRepo::new();
        t.commit(&format!("base {variant}"));
        t.git(&["checkout", "-q", "-b", "side"]);
        t.commit(&format!("side {variant}"));
        t.git(&["checkout", "-q", "main"]);
        t.commit(&format!("main {variant}"));
        let upstream = t.git(&["rev-parse", "HEAD"]);
        t.git(&["merge", "-q", "--no-edit", "side"]);
        add_origin(&t);
        t.git(&["update-ref", "refs/remotes/origin/main", &upstream]);
        track(&t, "main");

        let r = refs::list(&t.repo()).unwrap();

        let main = r.locals.iter().find(|b| b.name == "main").unwrap();
        assert_eq!(
            (main.ahead, main.behind),
            (2, 0),
            "variant {variant}: the merge and the side commit"
        );
    }
}

#[test]
fn branch_without_upstream_or_with_a_missing_one_has_none() {
    let t = TestRepo::new();
    t.commit("base");
    t.git(&["branch", "gone"]);
    add_origin(&t);
    track(&t, "gone");

    let r = refs::list(&t.repo()).unwrap();

    for b in &r.locals {
        assert_eq!(b.upstream, None, "{}", b.name);
        assert_eq!((b.ahead, b.behind), (0, 0), "{}", b.name);
    }
}

#[test]
fn broken_ref_files_are_skipped_not_fatal() {
    let t = TestRepo::new();
    let base = t.commit("base");
    t.git(&["branch", "feature"]);
    t.git(&["tag", "v1.0"]);
    // What a crash or a full disk can leave behind.
    t.write(".git/refs/heads/broken", b"");
    t.write(".git/refs/tags/bad", b"garbage, not an id\n");

    let r = refs::list(&t.repo()).unwrap();

    let locals: Vec<_> = r.locals.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(locals, ["feature", "main"]);
    assert_eq!(r.tags, [target("v1.0", Some(&base))]);
}

#[test]
fn branch_pointing_at_a_missing_commit_is_still_listed() {
    let t = TestRepo::new();
    t.commit("base");
    let missing = "0123456789abcdef0123456789abcdef01234567";
    t.write(".git/refs/heads/ghost", format!("{missing}\n").as_bytes());

    let r = refs::list(&t.repo()).unwrap();

    let ghost = r.locals.iter().find(|b| b.name == "ghost").unwrap();
    assert_eq!(ghost.oid, missing);
    assert!(r.locals.iter().any(|b| b.name == "main"));
}

#[test]
fn unreadable_commit_leaves_only_that_branch_uncounted() {
    let t = TestRepo::new();
    t.commit("base");
    t.git(&["branch", "other"]);
    let ok_upstream = t.commit("ahead on main");
    t.git(&["reset", "-q", "--hard", "HEAD~1"]);
    let corrupt = t.git_with_stdin(
        &[
            "hash-object",
            "-t",
            "commit",
            "--literally",
            "-w",
            "--stdin",
        ],
        b"this is not a commit\n",
    );
    add_origin(&t);
    t.write(
        ".git/refs/remotes/origin/main",
        format!("{corrupt}\n").as_bytes(),
    );
    t.write(
        ".git/refs/remotes/origin/other",
        format!("{ok_upstream}\n").as_bytes(),
    );
    track(&t, "main");
    track(&t, "other");

    let r = refs::list(&t.repo()).unwrap();

    let main = r.locals.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.upstream.as_deref(), Some("origin/main"));
    assert_eq!((main.ahead, main.behind), (0, 0));
    let other = r.locals.iter().find(|b| b.name == "other").unwrap();
    assert_eq!((other.ahead, other.behind), (0, 1));
}

#[test]
fn detached_head_marks_no_branch_as_head() {
    let t = TestRepo::new();
    let first = t.commit("first");
    t.commit("second");
    t.git(&["checkout", "-q", "--detach", &first]);

    let r = refs::list(&t.repo()).unwrap();

    assert_eq!(r.head, HeadState::Detached(first));
    assert!(r.locals.iter().all(|b| !b.is_head));
}

#[test]
fn empty_repository_lists_no_refs_and_unborn_head() {
    let t = TestRepo::new();

    let r = refs::list(&t.repo()).unwrap();

    assert_eq!(r.head, HeadState::Unborn("main".into()));
    assert!(r.locals.is_empty());
    assert!(r.remotes.is_empty());
    assert!(r.tags.is_empty());
    assert!(r.stashes.is_empty());
}

#[test]
fn details_of_a_root_commit_lists_all_files_as_added() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.write("dir/b.txt", b"b\n");
    let oid = t.commit("root\n\nbody line");

    let d = commits::details(&t.repo(), &oid).unwrap();

    assert_eq!(d.oid, oid);
    assert_eq!(d.message, "root\n\nbody line\n");
    assert_eq!(d.author.name, "Test");
    assert_eq!(d.author.email, "test@example.com");
    assert_eq!(d.committer.name, "Test");
    let time: i64 = t.git(&["log", "-1", "--format=%at"]).parse().unwrap();
    assert_eq!(d.time, time);
    assert!(d.parents.is_empty());
    assert_eq!(
        d.files,
        [
            change("a.txt", None, ChangeKind::Added),
            change("dir/b.txt", None, ChangeKind::Added)
        ]
    );
}

#[test]
fn details_of_a_merge_diffs_against_first_parent() {
    let t = TestRepo::new();
    t.write("base.txt", b"base\n");
    t.commit("base");
    t.git(&["checkout", "-q", "-b", "side"]);
    t.write("side.txt", b"side\n");
    let side = t.commit("side");
    t.git(&["checkout", "-q", "main"]);
    t.write("main.txt", b"main\n");
    let main = t.commit("main");
    t.git(&["merge", "-q", "--no-edit", "side"]);
    let merge = t.git(&["rev-parse", "HEAD"]);

    let d = commits::details(&t.repo(), &merge).unwrap();

    assert_eq!(d.parents, [main, side]);
    assert_eq!(d.files, [change("side.txt", None, ChangeKind::Added)]);
}

#[test]
fn details_detects_a_rename() {
    let t = TestRepo::new();
    let body = (0..20).map(|i| format!("line {i}\n")).collect::<String>();
    t.write("old.txt", body.as_bytes());
    t.write("gone.txt", b"gone\n");
    t.write("kept.txt", b"kept\n");
    t.commit("base");
    t.git(&["mv", "old.txt", "new.txt"]);
    t.git(&["rm", "-q", "gone.txt"]);
    t.write("new.txt", format!("{body}one more\n").as_bytes());
    t.write("kept.txt", b"changed\n");
    let oid = t.commit("rename");

    let d = commits::details(&t.repo(), &oid).unwrap();

    assert_eq!(
        d.files,
        [
            change("gone.txt", None, ChangeKind::Deleted),
            change("kept.txt", None, ChangeKind::Modified),
            change("new.txt", Some("old.txt"), ChangeKind::Renamed),
        ]
    );
}

/// As Git does, symbolic links are matched as renames only when exact, and a file
/// renamed from CRLF to LF line endings is a rename.
#[cfg(unix)]
#[test]
fn details_matches_links_exactly_and_ignores_crlf_in_similarity() {
    let t = TestRepo::new();
    let body: String = (0..20).map(|i| format!("line number {i}\r\n")).collect();
    t.write("crlf.txt", body.as_bytes());
    // Targets that share their first 128 bytes: similar by content, never exact.
    let prefix = "long/".repeat(26);
    std::os::unix::fs::symlink(format!("{prefix}one"), t.path().join("old-link")).unwrap();
    t.commit("base");
    t.git(&["rm", "-q", "crlf.txt", "old-link"]);
    t.write("lf.txt", body.replace("\r\n", "\n").as_bytes());
    std::os::unix::fs::symlink(format!("{prefix}two"), t.path().join("new-link")).unwrap();
    let oid = t.commit("rename");

    let d = commits::details(&t.repo(), &oid).unwrap();

    assert_eq!(
        d.files,
        [
            change("lf.txt", Some("crlf.txt"), ChangeKind::Renamed),
            change("new-link", None, ChangeKind::Added),
            change("old-link", None, ChangeKind::Deleted),
        ]
    );
    // Git agrees.
    let git = t.git(&["show", "--format=", "--name-status", "-M", &oid]);
    let mut lines: Vec<&str> = git.lines().collect();
    lines.sort();
    assert_eq!(lines.len(), 3, "{git}");
    assert!(lines[0].starts_with("A\tnew-link"), "{git}");
    assert!(lines[1].starts_with("D\told-link"), "{git}");
    assert!(
        lines[2].starts_with('R') && lines[2].ends_with("crlf.txt\tlf.txt"),
        "{git}"
    );
}

/// A commit whose first parent is missing in a repository that is not shallow is
/// corrupt: refused, not shown as if every file were added.
#[test]
fn details_refuses_a_missing_parent_outside_a_shallow_clone() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    let parent = t.commit("first");
    t.write("a.txt", b"b\n");
    let child = t.commit("second");
    // The parent's object goes; the repository is not shallow.
    let object = t
        .path()
        .join(format!(".git/objects/{}/{}", &parent[..2], &parent[2..]));
    std::fs::remove_file(&object).unwrap();

    let err = commits::details(&t.repo(), &child).unwrap_err();
    assert!(err.message.contains(&child), "{err:?}");
    assert!(err.message.contains("parent"), "{err:?}");
}

/// B141: renames are keyed by the paths' bytes: two paths that are not valid UTF-8 and
/// read the same once made readable are told apart.
#[cfg(unix)]
#[test]
fn details_keys_renames_by_the_path_s_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let t = TestRepo::new();
    // The file system refuses such names: the index is written directly.
    let stage = |path: &[u8], content: Option<&str>| {
        let mut cmd = std::process::Command::new("git");
        cmd.current_dir(t.path()).env_clear().envs(t.clean_env());
        match content {
            Some(content) => {
                let blob = t.path().join("blob");
                std::fs::write(&blob, content).unwrap();
                let id = t.git(&["hash-object", "-w", "blob"]);
                std::fs::remove_file(&blob).unwrap();
                cmd.args(["update-index", "--add", "--cacheinfo"]).arg(
                    std::ffi::OsStr::from_bytes(
                        &[format!("100644,{},", id.trim()).as_bytes(), path].concat(),
                    ),
                );
            }
            None => {
                cmd.args(["update-index", "--force-remove", "--"])
                    .arg(std::ffi::OsStr::from_bytes(path));
            }
        }
        assert!(cmd.status().unwrap().success());
    };
    let body = |tag: &str| (0..20).map(|i| format!("{tag} {i}\n")).collect::<String>();
    // Both read as "x\u{FFFD}.txt".
    stage(b"x\xff.txt", Some(&body("first")));
    stage(b"x\xfe.txt", Some(&body("second")));
    t.git(&["commit", "-q", "-m", "base"]);
    stage(b"x\xff.txt", None);
    stage(b"x\xfe.txt", None);
    stage(b"one.txt", Some(&body("first")));
    t.git(&["commit", "-q", "-m", "rename one, delete the other"]);
    let oid = t.git(&["rev-parse", "HEAD"]).trim().to_string();

    let d = commits::details(&t.repo(), &oid).unwrap();

    let kinds: Vec<(Option<String>, ChangeKind)> = d
        .files
        .iter()
        .map(|f| (f.old_path.clone(), f.kind))
        .collect();
    assert_eq!(d.files.len(), 2, "{:?}", d.files);
    assert!(
        kinds.contains(&(None, ChangeKind::Deleted)),
        "{:?}",
        d.files
    );
    assert!(
        kinds
            .iter()
            .any(|(old, kind)| *kind == ChangeKind::Renamed && old.is_some()),
        "{:?}",
        d.files
    );
}

#[cfg(unix)]
#[test]
fn details_reports_a_type_change() {
    let t = TestRepo::new();
    t.write("link", b"target\n");
    t.commit("file");
    std::fs::remove_file(t.path().join("link")).unwrap();
    std::os::unix::fs::symlink("target", t.path().join("link")).unwrap();
    let oid = t.commit("symlink");

    let d = commits::details(&t.repo(), &oid).unwrap();

    assert_eq!(d.files, [change("link", None, ChangeKind::TypeChanged)]);
}

#[test]
fn details_of_a_shallow_boundary_commit_lists_files_as_added() {
    let source = TestRepo::new();
    source.write("a.txt", b"1\n");
    source.commit("one");
    source.write("a.txt", b"2\n");
    source.commit("two");
    source.write("b.txt", b"b\n");
    let tip = source.commit("three");
    let parent = source.git(&["rev-parse", "HEAD~1"]);
    let t = TestRepo::new();
    let url = format!("file://{}", source.path().display());
    t.git(&["fetch", "-q", "--depth", "1", &url, "main"]);
    assert_eq!(t.git(&["rev-parse", "FETCH_HEAD"]), tip);
    assert!(t.path().join(".git/shallow").exists());

    let d = commits::details(&t.repo(), &tip).unwrap();

    assert_eq!(d.parents, [parent]);
    assert_eq!(
        d.files,
        [
            change("a.txt", None, ChangeKind::Added),
            change("b.txt", None, ChangeKind::Added)
        ]
    );
}

#[test]
fn non_utf8_commit_message_is_decoded_lossily_not_rejected() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    let first = t.commit("first");
    let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
    // `git commit` would re-encode the message as UTF-8, so write the object directly.
    let mut raw = format!(
        "tree {tree}\nparent {first}\n\
         author "
    )
    .into_bytes();
    raw.extend_from_slice(b"Jos\xe9 <test@example.com> 1700000000 +0000\n");
    raw.extend_from_slice(b"committer Test <test@example.com> 1700000000 +0000\n\n");
    raw.extend_from_slice(b"caf\xe9 \xff\n");
    let oid = t.git_with_stdin(&["hash-object", "-t", "commit", "-w", "--stdin"], &raw);
    assert_eq!(
        t.git(&["cat-file", "-p", &oid]).lines().last(),
        Some("caf\u{FFFD} \u{FFFD}")
    );

    let d = commits::details(&t.repo(), &oid).unwrap();

    assert_eq!(d.message, "caf\u{FFFD} \u{FFFD}\n");
    assert_eq!(d.author.name, "Jos\u{FFFD}");
}

#[test]
fn details_shows_a_non_utf8_path_lossily() {
    let t = TestRepo::new();
    let blob = t.git_with_stdin(&["hash-object", "-w", "--stdin"], b"x\n");
    // The file system may refuse such a name, so put it straight into the index.
    let mut entry = format!("100644 {blob}\t").into_bytes();
    entry.extend_from_slice(b"bad\xff.txt\n");
    t.git_with_stdin(&["update-index", "--index-info"], &entry);
    t.git(&["commit", "-q", "-m", "odd name"]);
    let oid = t.git(&["rev-parse", "HEAD"]);

    let d = commits::details(&t.repo(), &oid).unwrap();

    assert_eq!(
        d.files,
        [change("bad\u{FFFD}.txt", None, ChangeKind::Added)]
    );
}

#[test]
fn details_rejects_a_malformed_or_unknown_oid() {
    let t = TestRepo::new();
    let oid = t.commit("first");
    let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
    let repo = t.repo();

    for bad in [
        "",
        "HEAD",
        &oid[..39],
        &format!("{oid}0"),
        &oid.to_uppercase(),
    ] {
        let err = commits::details(&repo, bad).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal, "{bad:?}");
    }
    let missing = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        commits::details(&repo, missing).unwrap_err().kind,
        ErrorKind::Internal
    );
    assert_eq!(
        commits::details(&repo, &tree).unwrap_err().kind,
        ErrorKind::Internal,
        "a tree is not a commit"
    );
}

/// The speed check on the shared 100,000-commit fixture: `refs::list` must stay well under
/// 200 ms. Run with
/// `cargo test --release -p memegit-core --test it read_refs:: -- --ignored --nocapture`.
#[test]
#[ignore = "timing: needs target/fixtures/history and a release build"]
fn refs_list_on_history_fixture_is_fast() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history");
    let repo = memegit_core::Repo::open_isolated(&path).expect("open the history fixture");
    let start = Instant::now();
    let _ = refs::list(&repo).unwrap();
    println!("first refs::list after open: {:?}", start.elapsed());
    let start = Instant::now();
    let r = refs::list(&repo).unwrap();
    let elapsed = start.elapsed();
    println!(
        "refs::list on history fixture: {elapsed:?} ({} locals, {} tags)",
        r.locals.len(),
        r.tags.len()
    );
    assert_eq!(r.locals.len(), 521);
    assert!(elapsed.as_millis() < 200, "{elapsed:?}");
}

/// The same fixture shared into a clone where every one of the 521 local branches tracks
/// `origin/<name>` and points at its first parent, so every branch is counted; the counts
/// must match `git for-each-ref`'s.
#[test]
#[ignore = "timing: needs target/fixtures/history and a release build"]
fn refs_list_with_upstreams_on_history_fixture_is_fast() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/fixtures/history")
        .canonicalize()
        .expect("history fixture");
    let t = TestRepo::new();
    t.git(&["remote", "add", "origin", fixture.to_str().unwrap()]);
    std::fs::write(
        t.path().join(".git/objects/info/alternates"),
        format!("{}\n", fixture.join(".git/objects").display()),
    )
    .unwrap();
    let mut updates = String::new();
    let mut config = String::new();
    for line in t
        .git(&["ls-remote", "--heads", "origin"])
        .lines()
        .filter(|l| !l.is_empty())
    {
        let (oid, name) = line.split_once('\t').unwrap();
        let branch = name.strip_prefix("refs/heads/").unwrap();
        updates.push_str(&format!("update refs/remotes/origin/{branch} {oid}\n"));
        updates.push_str(&format!("update {name} {oid}~1\n"));
        config.push_str(&format!(
            "[branch \"{branch}\"]\n\tremote = origin\n\tmerge = {name}\n"
        ));
    }
    t.git_with_stdin(&["update-ref", "--stdin"], updates.as_bytes());
    let mut cfg = std::fs::read_to_string(t.path().join(".git/config")).unwrap();
    cfg.push_str(&config);
    std::fs::write(t.path().join(".git/config"), cfg).unwrap();

    let repo = t.repo();
    let start = Instant::now();
    let _ = refs::list(&repo).unwrap();
    println!("first refs::list after open: {:?}", start.elapsed());
    let start = Instant::now();
    let r = refs::list(&repo).unwrap();
    let elapsed = start.elapsed();
    println!("refs::list with 521 upstreams: {elapsed:?}");
    assert_eq!(r.locals.len(), 521);
    // Git's own counts, e.g. "main [ahead 1, behind 2]", for comparison.
    let git_counts: std::collections::HashMap<String, (u32, u32)> = t
        .git(&[
            "for-each-ref",
            "--format=%(refname:short) %(upstream:track)",
            "refs/heads",
        ])
        .lines()
        .map(|line| {
            let (name, track) = line.split_once(' ').unwrap();
            let count = |word: &str| {
                track
                    .split(['[', ']', ','])
                    .filter_map(|part| part.trim().strip_prefix(word))
                    .map(|n| n.trim().parse::<u32>().unwrap())
                    .next()
                    .unwrap_or(0)
            };
            (name.to_string(), (count("ahead"), count("behind")))
        })
        .collect();
    let wrong: Vec<_> = r
        .locals
        .iter()
        .filter(|b| {
            b.upstream.is_none()
                || b.behind == 0
                || Some(&(b.ahead, b.behind)) != git_counts.get(&b.name)
        })
        .map(|b| (&b.name, b.ahead, b.behind, git_counts.get(&b.name)))
        .collect();
    assert!(wrong.is_empty(), "{wrong:?}");
    assert!(elapsed.as_millis() < 200, "{elapsed:?}");
}

#[test]
fn details_bounds_the_rename_search_on_huge_files() {
    let t = TestRepo::new();
    let big: String = (0..5_000_000).map(|i| format!("line {i}\n")).collect();
    assert!(big.len() > 50 * 1024 * 1024);
    t.write("big_a.txt", big.as_bytes());
    t.commit("big");
    std::fs::remove_file(t.path().join("big_a.txt")).unwrap();
    t.write("big_b.txt", format!("{big}one more\n").as_bytes());
    let oid = t.commit("near-copy");
    let repo = t.repo();

    // Timed in the thread's CPU time: the read and its rename search run on the calling
    // thread.
    let started = crate::cpu_time::thread_cpu_time();
    let d = commits::details(&repo, &oid).unwrap();
    let elapsed = crate::cpu_time::thread_cpu_time() - started;
    assert!(elapsed < Duration::from_millis(100), "took {elapsed:?}");
    // Each is larger than the diff size limit, so they are not compared.
    assert_eq!(
        d.files,
        [
            change("big_a.txt", None, ChangeKind::Deleted),
            change("big_b.txt", None, ChangeKind::Added),
        ]
    );
}

#[test]
fn details_bounds_the_rename_search_on_many_files() {
    let t = TestRepo::new();
    for i in 0..3_000 {
        t.write(
            &format!("old/{i}.txt"),
            format!("old file {i}\n").as_bytes(),
        );
    }
    t.write("keep/x.txt", b"moved unchanged\n");
    t.commit("old");
    t.git(&["rm", "-q", "-r", "old"]);
    for i in 0..3_000 {
        t.write(
            &format!("new/{i}.txt"),
            format!("new file {i}\n").as_bytes(),
        );
    }
    t.git(&["mv", "keep/x.txt", "moved.txt"]);
    let oid = t.commit("new");
    let repo = t.repo();

    let started = Instant::now();
    let d = commits::details(&repo, &oid).unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
    assert_eq!(d.files.len(), 6_001);
    // Past the pair limit only exact renames are found.
    assert!(d.files.contains(&change(
        "moved.txt",
        Some("keep/x.txt"),
        ChangeKind::Renamed
    )));
    assert!(
        d.files
            .contains(&change("old/7.txt", None, ChangeKind::Deleted))
    );
    assert!(
        d.files
            .contains(&change("new/7.txt", None, ChangeKind::Added))
    );
}

#[test]
fn a_branch_whose_upstream_is_a_local_branch_counts_as_configured() {
    let t = TestRepo::new();
    t.commit("first");
    t.git(&["branch", "feat"]);
    t.git(&["branch", "--set-upstream-to=main", "feat"]);
    t.git(&["branch", "x"]);
    t.git(&["config", "branch.x.remote", "origin"]);

    let r = refs::list(&t.repo()).unwrap();
    let configured = |name: &str| {
        r.locals
            .iter()
            .find(|b| b.name == name)
            .unwrap()
            .upstream_configured
    };
    assert!(configured("feat"), "an upstream of `remote = .` counts");
    // Changed on purpose (active remote): "has no upstream configured"
    // means neither `branch.<b>.remote` nor `.merge` is set, the one definition the push
    // decides `--set-upstream` from; a push to `x` must not rewrite its `remote`.
    assert!(
        configured("x"),
        "a remote without a merge branch is still a configured upstream"
    );
    assert!(!configured("main"));
}

/// `branch`'s `(upstream_remote, upstream_branch, upstream_configured)` in `r`.
fn upstream_of(r: &refs::Refs, branch: &str) -> (Option<String>, Option<String>, bool) {
    let b = r.locals.iter().find(|b| b.name == branch).unwrap();
    (
        b.upstream_remote.clone(),
        b.upstream_branch.clone(),
        b.upstream_configured,
    )
}

fn some(remote: &str, branch: &str) -> (Option<String>, Option<String>, bool) {
    (Some(remote.into()), Some(branch.into()), true)
}

#[test]
fn a_branch_carries_its_configured_upstream_remote_and_branch() {
    let t = TestRepo::new();
    let first = t.commit("first");
    add_origin(&t);
    t.git(&["update-ref", "refs/remotes/origin/main", &first]);
    track(&t, "main");
    // Another name on the remote; its tracking reference was never fetched (or was pruned).
    t.git(&["branch", "other"]);
    t.git(&["config", "branch.other.remote", "origin"]);
    t.git(&["config", "branch.other.merge", "refs/heads/trunk"]);
    // A local upstream.
    t.git(&["branch", "feat"]);
    t.git(&["branch", "--set-upstream-to=main", "feat"]);
    // A remote that was removed: still configured, but its name is no configured remote's.
    t.git(&["branch", "gone"]);
    t.git(&["config", "branch.gone.remote", "fork"]);
    t.git(&["config", "branch.gone.merge", "refs/heads/gone"]);
    t.git(&["branch", "none"]);

    let r = refs::list(&t.repo()).unwrap();

    assert_eq!(upstream_of(&r, "main"), some("origin", "main"));
    assert_eq!(upstream_of(&r, "other"), some("origin", "trunk"));
    assert_eq!(
        r.locals
            .iter()
            .find(|b| b.name == "other")
            .unwrap()
            .upstream,
        None,
        "the tracking reference is missing, the settings are still carried"
    );
    assert_eq!(upstream_of(&r, "feat"), some(".", "main"));
    assert_eq!(
        upstream_of(&r, "gone"),
        (None, Some("gone".into()), true),
        "a remote that is not configured is not named"
    );
    assert_eq!(upstream_of(&r, "none"), (None, None, false));
}

#[test]
fn a_hand_written_bad_upstream_value_is_not_carried_anywhere() {
    let bad = [
        "-x",
        "https://user:ghp_secret0123456789@github.com/o/r.git",
        "two\nlines",
        "refs/tags/x",
    ];
    for value in bad {
        let t = TestRepo::new();
        t.commit("first");
        add_origin(&t);
        t.git(&["branch", "r"]);
        t.git(&["config", "branch.r.remote", value]);
        t.git(&["config", "branch.r.merge", "refs/heads/r"]);
        t.git(&["branch", "m"]);
        t.git(&["config", "branch.m.remote", "origin"]);
        t.git(&["config", "branch.m.merge", value]);
        // Also as the branch part, after a valid prefix.
        // (`refs/heads/refs/tags/x` would be a valid branch name, `refs/tags/x`: not that one.)
        t.git(&["branch", "p"]);
        t.git(&["config", "branch.p.remote", "origin"]);
        if value != "refs/tags/x" {
            t.git(&["config", "branch.p.merge", &format!("refs/heads/{value}")]);
        }

        let r = refs::list(&t.repo()).unwrap();

        assert_eq!(
            upstream_of(&r, "r"),
            (None, Some("r".into()), true),
            "{value:?}"
        );
        assert_eq!(
            upstream_of(&r, "m"),
            (Some("origin".into()), None, true),
            "{value:?}"
        );
        assert_eq!(
            upstream_of(&r, "p"),
            (Some("origin".into()), None, true),
            "{value:?}"
        );
        let shown = format!("{r:?}");
        let found = shown.contains(value) || shown.contains(&value.escape_debug().to_string());
        assert!(!found, "{value:?} appears in {shown}");
    }
}

/// The git flow settings (`gitflow.*`), read in-process and sent with the references.
mod flow {
    use std::process::Command;

    use super::TestRepo;
    use memegit_core::Repo;
    use memegit_core::read::flow::{Flow, FlowState};
    use memegit_core::read::refs;

    /// `main` with a commit and a `develop` branch beside it.
    fn with_branches() -> TestRepo {
        let t = TestRepo::new();
        t.commit("base");
        t.git(&["branch", "develop"]);
        t
    }

    /// Sets the six keys git flow's defaults would write, in the repository's own
    /// configuration, with `scope` added to `git config` (for example `--global`).
    fn set_up(t: &TestRepo, scope: &[&str]) {
        for (key, value) in [
            ("gitflow.branch.master", "main"),
            ("gitflow.branch.develop", "develop"),
            ("gitflow.prefix.feature", "feature/"),
            ("gitflow.prefix.release", "release/"),
            ("gitflow.prefix.hotfix", "hotfix/"),
            ("gitflow.prefix.versiontag", ""),
        ] {
            let mut args = vec!["config"];
            args.extend_from_slice(scope);
            args.extend_from_slice(&[key, value]);
            t.git(&args);
        }
    }

    fn flow_of(t: &TestRepo) -> Option<Flow> {
        refs::list(&t.repo()).unwrap().flow
    }

    fn state_of(t: &TestRepo) -> FlowState {
        flow_of(t).expect("the settings are read").state
    }

    /// Read in an isolated child: a branch key in the machine's global configuration
    /// would make settings of it.
    #[test]
    fn a_repository_without_the_keys_has_no_flow() {
        let t = with_branches();
        t.git(&["config", "gitflow.prefix.feature", "feature/"]);
        in_isolated_child("no_flow_in_isolation", &t);
    }

    #[test]
    #[ignore = "run by a_repository_without_the_keys_has_no_flow in an isolated child"]
    fn no_flow_in_isolation() {
        let Some(flow) = settings_in_isolation() else {
            return a_repository_without_the_keys_has_no_flow();
        };
        assert_eq!(flow, None);
    }

    #[test]
    fn a_set_up_repository_is_ready() {
        let t = with_branches();
        set_up(&t, &[]);
        assert_eq!(
            flow_of(&t),
            Some(Flow {
                production: "main".into(),
                development: "develop".into(),
                feature: "feature/".into(),
                release: "release/".into(),
                hotfix: "hotfix/".into(),
                version_tag: String::new(),
                state: FlowState::Ready,
            })
        );
        t.git(&["config", "gitflow.prefix.versiontag", "v"]);
        let flow = flow_of(&t).unwrap();
        assert_eq!(flow.version_tag, "v");
        assert_eq!(flow.state, FlowState::Ready);
    }

    #[test]
    fn a_named_branch_that_does_not_exist_is_said() {
        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["branch", "-D", "develop"]);
        assert_eq!(state_of(&t), FlowState::MissingBranch("develop".into()));
        t.git(&["config", "gitflow.branch.master", "production"]);
        assert_eq!(state_of(&t), FlowState::MissingBranch("production".into()));
    }

    #[test]
    fn the_same_branch_twice_is_incomplete() {
        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["config", "gitflow.branch.develop", "main"]);
        assert_eq!(state_of(&t), FlowState::Incomplete);
    }

    #[test]
    fn a_prefix_that_begins_another_is_incomplete() {
        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["config", "gitflow.prefix.feature", "f/"]);
        t.git(&["config", "gitflow.prefix.release", "f/r/"]);
        assert_eq!(state_of(&t), FlowState::Incomplete);
        t.git(&["config", "gitflow.prefix.release", "f/"]);
        assert_eq!(state_of(&t), FlowState::Incomplete);
    }

    #[test]
    fn an_empty_prefix_is_incomplete() {
        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["config", "gitflow.prefix.hotfix", ""]);
        assert_eq!(state_of(&t), FlowState::Incomplete);
    }

    /// Read in an isolated child: a hotfix prefix in the machine's global configuration
    /// would fill the gap.
    #[test]
    fn an_unset_prefix_is_incomplete() {
        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["config", "--unset", "gitflow.prefix.hotfix"]);
        in_isolated_child("unset_prefix_in_isolation", &t);
    }

    #[test]
    #[ignore = "run by an_unset_prefix_is_incomplete in an isolated child"]
    fn unset_prefix_in_isolation() {
        let Some(flow) = flow_in_isolation() else {
            return an_unset_prefix_is_incomplete();
        };
        assert_eq!(flow.state, FlowState::Incomplete);
    }

    /// Only one branch key set is still settings, not none. Read in an isolated child: the
    /// machine's global configuration could set the others.
    #[test]
    fn one_branch_key_alone_is_incomplete() {
        let t = with_branches();
        t.git(&["config", "gitflow.branch.develop", "develop"]);
        in_isolated_child("one_branch_key_in_isolation", &t);
    }

    #[test]
    #[ignore = "run by one_branch_key_alone_is_incomplete in an isolated child"]
    fn one_branch_key_in_isolation() {
        let Some(flow) = flow_in_isolation() else {
            return one_branch_key_alone_is_incomplete();
        };
        assert_eq!(flow.state, FlowState::Incomplete);
    }

    /// A production or development branch named under a flow prefix would be offered a
    /// finish that deletes it: the settings are not ready.
    #[test]
    fn a_named_branch_under_a_prefix_is_incomplete() {
        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["branch", "release/prod"]);
        t.git(&["config", "gitflow.branch.master", "release/prod"]);
        assert_eq!(state_of(&t), FlowState::Incomplete);

        let t = with_branches();
        set_up(&t, &[]);
        t.git(&["branch", "feature/next"]);
        t.git(&["config", "gitflow.branch.develop", "feature/next"]);
        assert_eq!(state_of(&t), FlowState::Incomplete);
    }

    #[test]
    fn a_setting_git_could_read_as_an_option_is_never_ready() {
        for (key, value) in [
            ("gitflow.branch.master", "-x"),
            ("gitflow.prefix.feature", "--force/"),
            ("gitflow.prefix.versiontag", "-v"),
        ] {
            let t = with_branches();
            set_up(&t, &[]);
            if key == "gitflow.branch.master" {
                // The branch exists, so only the name itself can refuse it.
                t.git(&["update-ref", "refs/heads/-x", "HEAD"]);
            }
            t.git(&["config", key, value]);
            assert_ne!(state_of(&t), FlowState::Ready, "{key} = {value}");
        }
    }

    /// Names the repository an isolated child test reads: see [`in_isolated_child`].
    const FLOW_REPO: &str = "MEMEGIT_TEST_FLOW_REPO";

    /// Runs the ignored test `child` in a child of this test binary whose environment
    /// points Git's global configuration at `t`'s file and names `t` in [`FLOW_REPO`]:
    /// the core reads configuration in this process, so setting the variables here would
    /// change every other test running beside this one. Panics if the child's check fails.
    fn in_isolated_child(child: &str, t: &TestRepo) {
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                crate::common::test_name(module_path!(), child).as_str(),
                "--exact",
                "--ignored",
            ])
            .env_clear()
            .envs(t.clean_env())
            .env(FLOW_REPO, t.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{stdout}");
        // A name that matches no test also exits 0: the child must have run the check.
        assert!(stdout.contains("1 passed"), "{stdout}");
    }

    /// The settings of the repository [`FLOW_REPO`] names, read in the isolated child.
    /// `None` outside one: the caller then runs its whole check itself, so a run of the
    /// ignored tests by hand never passes having checked nothing.
    fn flow_in_isolation() -> Option<Flow> {
        settings_in_isolation().map(|flow| flow.expect("the settings are read"))
    }

    /// [`flow_in_isolation`] for a repository that may have no settings at all.
    fn settings_in_isolation() -> Option<Option<Flow>> {
        let path = std::env::var_os(FLOW_REPO)?;
        let repo = Repo::open(std::path::Path::new(&path)).unwrap();
        Some(refs::list(&repo).unwrap().flow)
    }

    /// The keys only in the test's global configuration count.
    #[test]
    fn the_global_configuration_counts() {
        let t = with_branches();
        set_up(&t, &["--global"]);
        assert!(!t.try_git(&["config", "--local", "--get", "gitflow.branch.master"]));
        in_isolated_child("global_configuration_in_isolation", &t);
    }

    #[test]
    #[ignore = "run by the_global_configuration_counts in an isolated child"]
    fn global_configuration_in_isolation() {
        let Some(flow) = flow_in_isolation() else {
            return the_global_configuration_counts();
        };
        assert_eq!(flow.state, FlowState::Ready);
        assert_eq!(flow.production, "main");
        assert_eq!(flow.development, "develop");
    }

    /// The last value wins across scopes: the repository's own value overrides the
    /// global one. The global development branch does not exist and the global feature
    /// prefix is another; the repository's own values make it ready.
    #[test]
    fn the_repository_value_overrides_the_global_one() {
        let t = with_branches();
        set_up(&t, &["--global"]);
        t.git(&["config", "--global", "gitflow.branch.develop", "missing"]);
        t.git(&["config", "--global", "gitflow.prefix.feature", "f/"]);
        t.git(&["config", "gitflow.branch.develop", "develop"]);
        t.git(&["config", "gitflow.prefix.feature", "feature/"]);
        in_isolated_child("repository_value_in_isolation", &t);
    }

    #[test]
    #[ignore = "run by the_repository_value_overrides_the_global_one in an isolated child"]
    fn repository_value_in_isolation() {
        let Some(flow) = flow_in_isolation() else {
            return the_repository_value_overrides_the_global_one();
        };
        assert_eq!(flow.state, FlowState::Ready);
        assert_eq!(flow.development, "develop");
        assert_eq!(flow.feature, "feature/");
        assert_eq!(flow.production, "main");
    }
}

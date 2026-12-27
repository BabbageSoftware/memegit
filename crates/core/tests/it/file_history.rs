//! A file's history and blame (`read::history`, `read::blame`), with real Git run through
//! the test runner (its environment built from nothing: own home, no global or system
//! configuration).

use std::fmt::Write as _;
use std::time::Instant;

use crate::common::TestRepo;
use memegit_core::ErrorKind;
use memegit_core::prompt::{PromptAsker, PromptContext, PromptOperation};
use memegit_core::read::blame::{BlameAnswer, BlameOf, BlameRefusal, blame};
use memegit_core::read::diff::{MAX_DIFF_BYTES, WorktreeSide};
use memegit_core::read::git_read::GitRead;
use memegit_core::read::history::{HistoryCommit, PAGE, file_history};
use memegit_core::write::{CancelToken, GitRunner};

/// The context a read's run carries: repository tab 1.
fn context() -> PromptContext {
    PromptContext {
        op_id: None,
        operation: PromptOperation::OtherGitCommand,
        asker: PromptAsker::Repository {
            id: 1,
            name: "repo".into(),
        },
    }
}

/// `file_history` on `t` with a fresh token.
async fn history(
    t: &TestRepo,
    runner: &GitRunner,
    path: &str,
    from: Option<&str>,
    skip: u32,
) -> memegit_core::Result<memegit_core::read::history::HistoryPage> {
    let cancel = CancelToken::new();
    let read = GitRead {
        runner,
        context: context(),
        cancel: &cancel,
    };
    file_history(&t.repo(), &read, path, from, skip).await
}

/// `blame` on `t` with a fresh token.
async fn blamed(
    t: &TestRepo,
    runner: &GitRunner,
    path: &str,
    of: BlameOf,
) -> memegit_core::Result<BlameAnswer> {
    let cancel = CancelToken::new();
    let read = GitRead {
        runner,
        context: context(),
        cancel: &cancel,
    };
    blame(&t.repo(), &read, path, &of).await
}

/// The blame's owner of each line, 1-based line order: its summary, or `None` when not
/// committed yet.
fn owners(answer: &BlameAnswer) -> Vec<Option<String>> {
    let BlameAnswer::Blamed(b) = answer else {
        panic!("refused: {answer:?}");
    };
    let mut out = Vec::new();
    for block in &b.blocks {
        let c = &b.commits[block.commit as usize];
        for _ in 0..block.lines {
            out.push((!c.uncommitted).then(|| c.summary.clone()));
        }
    }
    assert_eq!(out.len(), b.lines as usize);
    out
}

/// `git fast-import` input for `commits` commits on `main`, one minute apart, each writing
/// `file` with `text(n)`; at commit `rename_at` the file moves to `renamed` instead.
fn import(commits: usize, file: &str, renamed: &str, rename_at: usize) -> Vec<u8> {
    let mut out = String::new();
    for n in 0..commits {
        let time = 1_700_000_000 + 60 * n;
        let parent = if n == 0 {
            String::new()
        } else {
            format!("from :{n}\n")
        };
        let path = if n < rename_at { file } else { renamed };
        // The rename keeps the content, so Git finds it as an exact rename.
        let version = if n == rename_at { n - 1 } else { n };
        let text = format!("line one\nversion {version}\n");
        let change = if n == rename_at {
            format!(
                "D {file}\nM 100644 inline {renamed}\ndata {}\n{text}\n",
                text.len()
            )
        } else {
            format!("M 100644 inline {path}\ndata {}\n{text}\n", text.len())
        };
        let msg = format!("commit {n}");
        write!(
            out,
            "commit refs/heads/main\nmark :{}\nauthor A <a@example.com> {time} +0000\n\
             committer A <a@example.com> {time} +0000\ndata {}\n{msg}\n{parent}{change}",
            n + 1,
            msg.len()
        )
        .unwrap();
    }
    out.push_str("done\n");
    out.into_bytes()
}

#[tokio::test]
async fn a_rename_is_followed_and_marked() {
    let t = TestRepo::new();
    t.write("old name.txt", b"one\n");
    t.commit("first");
    t.write("old name.txt", b"one\ntwo\n");
    t.commit("second");
    t.git(&["mv", "old name.txt", "new name.txt"]);
    t.commit("rename");
    t.write("new name.txt", b"one\ntwo\nthree\n");
    t.write("other.txt", b"x\n");
    t.commit("third");
    t.write("other.txt", b"y\n");
    t.commit("unrelated");
    let (runner, log) = t.runner();

    let page = history(&t, &runner, "new name.txt", None, 0).await.unwrap();
    let rows: Vec<(&str, &str, Option<&str>)> = page
        .commits
        .iter()
        .map(|c| {
            (
                c.summary.as_str(),
                c.path.as_str(),
                c.renamed_from.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("third", "new name.txt", None),
            ("rename", "new name.txt", Some("old name.txt")),
            ("second", "old name.txt", None),
            ("first", "old name.txt", None),
        ]
    );
    assert!(!page.more && !page.capped);
    assert_eq!(
        page.start.as_deref(),
        Some(t.git(&["rev-parse", "HEAD"]).as_str())
    );
    // A read is not logged: the path asked about reaches no log line.
    assert!(log.list().is_empty(), "{:?}", log.list());
}

#[tokio::test]
async fn history_from_a_commit_starts_there() {
    let t = TestRepo::new();
    t.write("f", b"1\n");
    let first = t.commit("first");
    t.write("f", b"2\n");
    let second = t.commit("second");
    t.write("f", b"3\n");
    t.commit("third");
    let (runner, _) = t.runner();
    let page = history(&t, &runner, "f", Some(&second), 0).await.unwrap();
    let ids: Vec<&str> = page.commits.iter().map(|c| c.oid.as_str()).collect();
    assert_eq!(ids, [second.as_str(), first.as_str()]);
}

#[tokio::test]
async fn pages_continue_exactly_after_each_other_across_a_rename() {
    let t = TestRepo::new();
    t.git_with_stdin(
        &["fast-import", "--quiet", "--done"],
        &import(450, "a.txt", "b.txt", 300),
    );
    t.git(&["reset", "-q", "--hard", "main"]);
    let (runner, _) = t.runner();
    let mut all: Vec<HistoryCommit> = Vec::new();
    let first = history(&t, &runner, "b.txt", None, 0).await.unwrap();
    assert_eq!(first.commits.len(), PAGE as usize);
    assert!(first.more);
    let start = first.start.clone().unwrap();
    all.extend(first.commits);
    loop {
        let page = history(&t, &runner, "b.txt", Some(&start), all.len() as u32)
            .await
            .unwrap();
        let more = page.more;
        all.extend(page.commits);
        if !more {
            break;
        }
    }
    let expected = t.git(&["log", "--follow", "--format=%H", "--", "b.txt"]);
    let expected: Vec<&str> = expected.lines().collect();
    let got: Vec<&str> = all.iter().map(|c| c.oid.as_str()).collect();
    assert_eq!(got.len(), 450);
    assert_eq!(got, expected, "every commit once, in Git's order");
    // The rename is marked, and the commits before it have the old path.
    let rename = &all[449 - 300];
    assert_eq!(rename.renamed_from.as_deref(), Some("a.txt"));
    assert_eq!(all[449 - 299].path, "a.txt");
    assert_eq!(all[0].path, "b.txt");
}

#[tokio::test]
async fn a_path_outside_the_repository_is_refused_before_git_runs() {
    let t = TestRepo::new();
    t.write("f", b"1\n");
    t.commit("first");
    let (runner, _) = t.runner();
    for path in ["../f", "/etc/passwd", ".git/config", "", "a/../../f"] {
        let err = history(&t, &runner, path, None, 0).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path:?}");
        let err = blamed(&t, &runner, path, BlameOf::Worktree(WorktreeSide::Unstaged))
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path:?}");
    }
    for oid in ["HEAD", "--output=x", "abc"] {
        let err = history(&t, &runner, "f", Some(oid), 0).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal, "{oid:?}");
        let err = blamed(&t, &runner, "f", BlameOf::Commit(oid.into()))
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal, "{oid:?}");
    }
}

#[tokio::test]
async fn a_path_that_starts_with_a_dash_or_holds_pathspec_magic_is_a_path() {
    let t = TestRepo::new();
    t.write("-n1", b"a\nb\n");
    t.write(":(glob)*", b"c\n");
    t.write("plain", b"d\n");
    t.commit("first");
    t.write("-n1", b"a\nb\nc\n");
    t.commit("second");
    let (runner, _) = t.runner();
    let page = history(&t, &runner, "-n1", None, 0).await.unwrap();
    assert_eq!(page.commits.len(), 2);
    #[cfg(unix)]
    {
        // Not a file name Windows allows.
        let page = history(&t, &runner, ":(glob)*", None, 0).await.unwrap();
        let paths: Vec<&str> = page.commits.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, [":(glob)*"]);
    }
    let answer = blamed(
        &t,
        &runner,
        "-n1",
        BlameOf::Worktree(WorktreeSide::Unstaged),
    )
    .await
    .unwrap();
    assert_eq!(
        owners(&answer),
        [
            Some("first".into()),
            Some("first".into()),
            Some("second".into())
        ]
    );
}

#[tokio::test]
async fn a_file_that_never_existed_has_an_empty_history() {
    let t = TestRepo::new();
    t.write("f", b"1\n");
    t.commit("first");
    let (runner, _) = t.runner();
    let page = history(&t, &runner, "never.txt", None, 0).await.unwrap();
    assert!(page.commits.is_empty() && !page.more);
    // No commit at all yet: nothing to list either.
    let empty = TestRepo::new();
    let page = history(&empty, &runner, "f", None, 0).await.unwrap();
    assert_eq!(page.start, None);
    assert!(page.commits.is_empty());
}

#[tokio::test]
async fn a_cancelled_read_never_starts_git() {
    let t = TestRepo::new();
    t.write("f", b"1\n");
    t.commit("first");
    let (runner, _) = t.runner();
    let cancel = CancelToken::new();
    cancel.cancel();
    let read = GitRead {
        runner: &runner,
        context: context(),
        cancel: &cancel,
    };
    let err = file_history(&t.repo(), &read, "f", None, 0)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    let of = BlameOf::Worktree(WorktreeSide::Unstaged);
    let err = blame(&t.repo(), &read, "f", &of).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn lines_belong_to_the_commits_that_last_changed_them() {
    let t = TestRepo::new();
    t.write("f.txt", b"a\nb\nc\n");
    t.commit("one");
    t.write("f.txt", b"a\nB\nc\nd\n");
    let two = t.commit("two");
    t.write("f.txt", b"a\nB\nc\nd\ne\n");
    t.commit("three");
    let (runner, _) = t.runner();
    let s = |x: &str| Some(x.to_string());

    let worktree = BlameOf::Worktree(WorktreeSide::Unstaged);
    let answer = blamed(&t, &runner, "f.txt", worktree.clone())
        .await
        .unwrap();
    assert_eq!(
        owners(&answer),
        [s("one"), s("two"), s("one"), s("two"), s("three")]
    );
    let BlameAnswer::Blamed(b) = &answer else {
        unreachable!()
    };
    assert_eq!(b.blocks.len(), 5);
    let first = &b.commits[b.blocks[0].commit as usize];
    assert_eq!(
        (first.author.as_str(), first.email.as_str()),
        ("Test", "test@example.com")
    );

    // At a commit: that version.
    let at_two = blamed(&t, &runner, "f.txt", BlameOf::Commit(two))
        .await
        .unwrap();
    assert_eq!(owners(&at_two), [s("one"), s("two"), s("one"), s("two")]);

    // A line changed in the working tree is not committed yet.
    t.write("f.txt", b"a\nB\nchanged\nd\ne\n");
    let answer = blamed(&t, &runner, "f.txt", worktree.clone())
        .await
        .unwrap();
    assert_eq!(
        owners(&answer),
        [s("one"), s("two"), None, s("two"), s("three")]
    );

    // The index's version: staged lines are not committed yet; the working tree's own are not in it.
    t.git(&["add", "f.txt"]);
    t.write("f.txt", b"a\nB\nchanged\nd\ne\nmore\n");
    let staged = blamed(
        &t,
        &runner,
        "f.txt",
        BlameOf::Worktree(WorktreeSide::Staged),
    )
    .await
    .unwrap();
    assert_eq!(
        owners(&staged),
        [s("one"), s("two"), None, s("two"), s("three")]
    );

    // A new file that HEAD does not have: every line is not committed yet.
    t.write("new.txt", b"x\ny\n");
    let answer = blamed(&t, &runner, "new.txt", worktree).await.unwrap();
    assert_eq!(owners(&answer), [None, None]);
}

#[tokio::test]
async fn crlf_non_utf8_and_unusual_names_are_blamed_by_bytes() {
    let t = TestRepo::new();
    let name = "dir with space/naïve ünïcode.txt";
    std::fs::create_dir_all(t.path().join("dir with space")).unwrap();
    t.write(name, b"one\r\ntwo\r\n");
    t.write("latin1.txt", b"caf\xe9\nna\xefve\n");
    t.commit("first");
    t.write(name, b"one\r\ntwo\r\nthree\r\n");
    t.write("latin1.txt", b"caf\xe9\nna\xefve\n\xff\xfe end\n");
    t.commit("second \u{1F600} \x1b[31m");
    let (runner, _) = t.runner();
    let s = |x: &str| Some(x.to_string());
    let of = BlameOf::Worktree(WorktreeSide::Unstaged);
    let answer = blamed(&t, &runner, name, of.clone()).await.unwrap();
    let second = "second \u{1F600} \x1b[31m";
    assert_eq!(owners(&answer), [s("first"), s("first"), s(second)]);
    let answer = blamed(&t, &runner, "latin1.txt", of).await.unwrap();
    assert_eq!(owners(&answer), [s("first"), s("first"), s(second)]);
    let page = history(&t, &runner, name, None, 0).await.unwrap();
    assert_eq!(page.commits[0].path, name);
    assert_eq!(page.commits[0].summary, second);
}

#[tokio::test]
async fn binary_over_limit_and_non_files_are_refused_without_git() {
    let t = TestRepo::new();
    t.write("bin", b"a\0b\n");
    let big = vec![b'x'; MAX_DIFF_BYTES as usize + 1];
    t.write("big.txt", &big);
    let head = t.commit("first");
    let (runner, _) = t.runner();
    let refused = |a: BlameAnswer| match a {
        BlameAnswer::Refused(r) => r,
        other => panic!("blamed: {other:?}"),
    };
    let of = BlameOf::Worktree(WorktreeSide::Unstaged);
    let answer = blamed(&t, &runner, "bin", of.clone()).await.unwrap();
    assert_eq!(refused(answer), BlameRefusal::Binary);
    let answer = blamed(&t, &runner, "big.txt", of.clone()).await.unwrap();
    assert_eq!(
        refused(answer),
        BlameRefusal::TooLarge {
            bytes: MAX_DIFF_BYTES + 1
        }
    );
    let answer = blamed(&t, &runner, "big.txt", BlameOf::Commit(head.clone()))
        .await
        .unwrap();
    assert!(matches!(refused(answer), BlameRefusal::TooLarge { .. }));
    let answer = blamed(&t, &runner, "bin", BlameOf::Commit(head))
        .await
        .unwrap();
    assert_eq!(refused(answer), BlameRefusal::Binary);
    let answer = blamed(&t, &runner, "missing", of).await.unwrap();
    assert_eq!(refused(answer), BlameRefusal::NotAFile);
}

/// The speed of history and blame on a file of 20,000 lines changed by 500 commits. Run
/// by hand: `cargo test --offline -p memegit-core --test it file_history::speed -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "a measurement, run by hand"]
async fn speed_on_a_20000_line_file_of_500_commits() {
    const LINES: usize = 20_000;
    const COMMITS: usize = 500;
    let t = TestRepo::new();
    let mut lines: Vec<String> = (0..LINES).map(|i| format!("line {i} v0")).collect();
    let mut out = String::new();
    for n in 0..COMMITS {
        // Each commit rewrites 40 lines spread over the file.
        if n > 0 {
            for k in 0..40 {
                let at = (n * 7919 + k * 503) % LINES;
                lines[at] = format!("line {at} v{n}");
            }
        }
        let text = lines.join("\n") + "\n";
        let time = 1_700_000_000 + 60 * n;
        let parent = if n == 0 {
            String::new()
        } else {
            format!("from :{n}\n")
        };
        let msg = format!("commit {n}");
        write!(
            out,
            "commit refs/heads/main\nmark :{}\nauthor A <a@example.com> {time} +0000\n\
             committer A <a@example.com> {time} +0000\ndata {}\n{msg}\n{parent}\
             M 100644 inline big.txt\ndata {}\n{text}\n",
            n + 1,
            msg.len(),
            text.len()
        )
        .unwrap();
    }
    out.push_str("done\n");
    t.git_with_stdin(&["fast-import", "--quiet", "--done"], out.as_bytes());
    t.git(&["reset", "-q", "--hard", "main"]);
    let (runner, _) = t.runner();

    let clock = Instant::now();
    let page = history(&t, &runner, "big.txt", None, 0).await.unwrap();
    let first_page = clock.elapsed();
    let clock = Instant::now();
    let last = history(&t, &runner, "big.txt", page.start.as_deref(), 400)
        .await
        .unwrap();
    let third_page = clock.elapsed();
    assert_eq!(page.commits.len(), 200);
    assert_eq!(last.commits.len(), 100);

    let of = BlameOf::Worktree(WorktreeSide::Unstaged);
    let mut times = Vec::new();
    let mut blocks = 0;
    for _ in 0..3 {
        let clock = Instant::now();
        let answer = blamed(&t, &runner, "big.txt", of.clone()).await.unwrap();
        times.push(clock.elapsed());
        let BlameAnswer::Blamed(b) = answer else {
            panic!()
        };
        assert_eq!(b.lines as usize, LINES);
        blocks = b.blocks.len();
    }
    let clock = Instant::now();
    let raw = t.git_bytes(&["blame", "--incremental", "--", "big.txt"]);
    let git_alone = clock.elapsed();
    println!(
        "history page 1: {first_page:?}; page 3 (skip 400): {third_page:?}; blame: {times:?} \
         ({blocks} blocks); git blame --incremental alone: {git_alone:?} ({} bytes)",
        raw.len()
    );
}

/// A folder for marker files, and `name`'s marker script in it: a program that only
/// creates the file `name` there. Untouched when no Git runs the program.
#[cfg(unix)]
struct Markers {
    /// The folder.
    dir: tempfile::TempDir,
}

#[cfg(unix)]
impl Markers {
    /// An empty folder.
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// The path of a script that creates the marker `name` and exits with `code`.
    fn script(&self, name: &str, code: u8) -> String {
        let script = self.dir.path().join(format!("{name}.sh"));
        let marker = self.dir.path().join(name);
        crate::common::write_executable(
            &script,
            &format!("#!/bin/sh\ntouch '{}'\nexit {code}\n", marker.display()),
        );
        script.display().to_string()
    }

    /// The markers created so far (the scripts are not markers).
    fn created(&self) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(self.dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| !n.ends_with(".sh"))
            .collect();
        out.sort();
        out
    }

    /// Forgets the markers created so far.
    fn clear(&self) {
        for name in self.created() {
            std::fs::remove_file(self.dir.path().join(name)).unwrap();
        }
    }
}

/// A partial clone (`--filter=blob:none`) of a history whose file was renamed with an
/// edit, so `--follow` and blame need blobs the clone does not have.
fn partial_clone() -> (TestRepo, TestRepo) {
    let origin = TestRepo::new();
    origin.git(&["config", "uploadpack.allowFilter", "true"]);
    origin.write("g.txt", b"alpha\nbeta\ngamma\ndelta\n");
    origin.commit("one");
    origin.write("g.txt", b"alpha\nBETA\ngamma\ndelta\n");
    origin.commit("two");
    origin.git(&["mv", "g.txt", "h.txt"]);
    origin.write("h.txt", b"alpha\nBETA\ngamma\ndelta\nepsilon\n");
    origin.commit("rename with an edit");
    origin.write("h.txt", b"alpha\nBETA\ngamma\nDELTA\nepsilon\n");
    origin.commit("four");
    let t = TestRepo::new();
    t.git(&["remote", "add", "origin", &origin.url()]);
    t.git(&["fetch", "-q", "--filter=blob:none", "origin", "main"]);
    t.git(&["checkout", "-q", "-B", "main", "origin/main"]);
    (origin, t)
}

#[cfg(unix)]
#[tokio::test]
async fn a_partial_clone_never_fetches_and_says_its_history_is_not_here() {
    let (_origin, t) = partial_clone();
    let markers = Markers::new();
    t.git(&[
        "config",
        "remote.origin.uploadpack",
        &markers.script("uploadpack", 1),
    ]);
    // The fixture is what it claims: a plain blame runs the repository's program.
    assert!(!t.try_git(&["blame", "--", "h.txt"]));
    assert_eq!(markers.created(), ["uploadpack"]);
    markers.clear();

    let (runner, _) = t.runner();
    let head = t.git(&["rev-parse", "HEAD"]);
    t.write("h.txt", b"alpha\nBETA\ngamma\nDELTA\nepsilon\nzeta\n");
    for of in [
        BlameOf::Commit(head.clone()),
        BlameOf::Worktree(WorktreeSide::Unstaged),
        BlameOf::Worktree(WorktreeSide::Staged),
    ] {
        let answer = blamed(&t, &runner, "h.txt", of.clone()).await.unwrap();
        assert_eq!(
            answer,
            BlameAnswer::Refused(BlameRefusal::PartialClone),
            "{of:?}"
        );
    }
    let err = history(&t, &runner, "h.txt", None, 0).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert_eq!(
        err.message,
        "This repository is a partial clone, and the history of this file may not be on this computer."
    );
    // Git's own reason is kept, scrubbed as every failure's detail is.
    assert!(
        err.detail.as_deref().is_some_and(|d| !d.is_empty()),
        "{:?}",
        err.detail
    );
    assert_eq!(markers.created(), Vec::<String>::new());

    // Over SSH, with the repository's own SSH program: not run either.
    t.git(&["config", "--unset", "remote.origin.uploadpack"]);
    t.git(&["config", "remote.origin.url", "ssh://example.invalid/x"]);
    t.git(&["config", "core.sshCommand", &markers.script("ssh", 1)]);
    let answer = blamed(&t, &runner, "h.txt", BlameOf::Commit(head))
        .await
        .unwrap();
    assert_eq!(answer, BlameAnswer::Refused(BlameRefusal::PartialClone));
    history(&t, &runner, "h.txt", None, 0).await.unwrap_err();
    assert_eq!(markers.created(), Vec::<String>::new());
}

#[tokio::test]
async fn a_partial_clone_still_blames_what_it_has() {
    // Windows too: the guards are in every read's command, and a file whose blobs are all
    // here is blamed as in any repository.
    let (_origin, t) = partial_clone();
    t.write("new.txt", b"x\n");
    t.git(&["add", "new.txt"]);
    t.commit("local");
    let (runner, _) = t.runner();
    let head = t.git(&["rev-parse", "HEAD"]);
    let answer = blamed(&t, &runner, "new.txt", BlameOf::Commit(head))
        .await
        .unwrap();
    assert_eq!(owners(&answer), [Some("local".to_string())]);
}

#[cfg(unix)]
#[tokio::test]
async fn programs_the_repository_names_never_run_for_history_or_blame() {
    let t = TestRepo::new();
    t.write("f.txt", b"a\nb\nc\n");
    t.commit("one");
    t.write("f.txt", b"a\nB\nc\n");
    let two = t.commit("two");
    // A commit with a signature, so a signature check would have something to check.
    t.write("f.txt", b"a\nB\nc\nd\n");
    t.git(&["add", "f.txt"]);
    let tree = t.git(&["write-tree"]);
    let parent = t.git(&["rev-parse", "HEAD"]);
    let signed = format!(
        "tree {tree}\nparent {parent}\nauthor Test <test@example.com> 1700000000 +0000\n\
         committer Test <test@example.com> 1700000000 +0000\n\
         gpgsig -----BEGIN PGP SIGNATURE-----\n \n abcd\n -----END PGP SIGNATURE-----\n\nsigned\n"
    );
    let id = t.git_with_stdin(
        &["hash-object", "-t", "commit", "-w", "--stdin"],
        signed.as_bytes(),
    );
    t.git(&["update-ref", "refs/heads/main", &id]);
    t.git(&["reset", "-q", "--hard"]);

    let markers = Markers::new();
    let settings = [
        ("diff.evil.textconv", markers.script("textconv", 0)),
        ("diff.evil.command", markers.script("diff-command", 0)),
        ("diff.external", markers.script("external", 0)),
        ("core.fsmonitor", markers.script("fsmonitor", 0)),
        ("log.showSignature", "true".into()),
        ("gpg.program", markers.script("gpg", 0)),
        ("core.pager", markers.script("pager", 0)),
        ("pager.log", markers.script("pager-log", 0)),
        ("pager.blame", markers.script("pager-blame", 0)),
        ("core.hooksPath", markers.dir.path().display().to_string()),
    ];
    for (key, value) in &settings {
        t.git(&["config", key, value]);
    }
    std::fs::write(t.path().join(".git/info/attributes"), "* diff=evil\n").unwrap();
    // A revision to ignore, and a file of them that does not exist: neither changes blame.
    std::fs::write(t.path().join("ignore-revs"), format!("{two}\n")).unwrap();
    t.git(&["config", "blame.ignoreRevsFile", "ignore-revs"]);
    t.git(&["config", "--add", "blame.ignoreRevsFile", "missing-file"]);

    let (runner, _) = t.runner();
    let s = |x: &str| Some(x.to_string());
    let page = history(&t, &runner, "f.txt", None, 0).await.unwrap();
    let subjects: Vec<&str> = page.commits.iter().map(|c| c.summary.as_str()).collect();
    assert_eq!(subjects, ["signed", "two", "one"]);
    let at_head = blamed(&t, &runner, "f.txt", BlameOf::Commit(id))
        .await
        .unwrap();
    assert_eq!(
        owners(&at_head),
        [s("one"), s("two"), s("one"), s("signed")]
    );
    t.write("f.txt", b"a\nB\nc\nd\ne\n");
    let unstaged = blamed(
        &t,
        &runner,
        "f.txt",
        BlameOf::Worktree(WorktreeSide::Unstaged),
    )
    .await
    .unwrap();
    assert_eq!(
        owners(&unstaged),
        [s("one"), s("two"), s("one"), s("signed"), None]
    );
    // The test's own `git add` must not run the monitor either.
    t.git(&["-c", "core.fsmonitor=false", "add", "f.txt"]);
    let staged = blamed(
        &t,
        &runner,
        "f.txt",
        BlameOf::Worktree(WorktreeSide::Staged),
    )
    .await
    .unwrap();
    assert_eq!(
        owners(&staged),
        [s("one"), s("two"), s("one"), s("signed"), None]
    );
    assert_eq!(markers.created(), Vec::<String>::new());
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_a_filter_applies_to_is_not_blamed_and_no_filter_runs() {
    let t = TestRepo::new();
    t.write("l.txt", b"pointer one\n");
    t.write("plain.txt", b"p\n");
    t.commit("one");
    t.write("l.txt", b"pointer two\n");
    let head = t.commit("two");
    let markers = Markers::new();
    t.git(&["config", "filter.evil.clean", &markers.script("clean", 0)]);
    t.git(&["config", "filter.evil.smudge", &markers.script("smudge", 0)]);
    t.git(&[
        "config",
        "filter.evil.process",
        &markers.script("process", 0),
    ]);
    std::fs::write(t.path().join(".git/info/attributes"), "l.txt filter=evil\n").unwrap();
    let (runner, _) = t.runner();
    for side in [WorktreeSide::Unstaged, WorktreeSide::Staged] {
        let answer = blamed(&t, &runner, "l.txt", BlameOf::Worktree(side))
            .await
            .unwrap();
        assert_eq!(
            answer,
            BlameAnswer::Refused(BlameRefusal::Filtered),
            "{side:?}"
        );
    }
    // The stored form in a commit, and the history: no filter is involved.
    let at_head = blamed(&t, &runner, "l.txt", BlameOf::Commit(head))
        .await
        .unwrap();
    assert_eq!(owners(&at_head), [Some("two".to_string())]);
    assert_eq!(
        history(&t, &runner, "l.txt", None, 0)
            .await
            .unwrap()
            .commits
            .len(),
        2
    );
    // A file no filter applies to is blamed.
    let plain = blamed(
        &t,
        &runner,
        "plain.txt",
        BlameOf::Worktree(WorktreeSide::Unstaged),
    )
    .await
    .unwrap();
    assert_eq!(owners(&plain), [Some("one".to_string())]);
    assert_eq!(markers.created(), Vec::<String>::new());
}

#[tokio::test]
async fn the_repository_s_output_encoding_does_not_change_what_is_read() {
    let t = TestRepo::new();
    t.git(&["config", "user.name", "Zoë Ünal"]);
    t.write("f.txt", b"a\n");
    t.commit("café crème");
    let (runner, _) = t.runner();
    for encoding in ["ISO-8859-1", "UTF-16LE"] {
        t.git(&["config", "i18n.logOutputEncoding", encoding]);
        let page = history(&t, &runner, "f.txt", None, 0).await.unwrap();
        assert_eq!(page.commits[0].summary, "café crème", "{encoding}");
        assert_eq!(page.commits[0].author, "Zoë Ünal", "{encoding}");
        let answer = blamed(
            &t,
            &runner,
            "f.txt",
            BlameOf::Worktree(WorktreeSide::Unstaged),
        )
        .await
        .unwrap();
        let BlameAnswer::Blamed(b) = answer else {
            panic!("{encoding}: {answer:?}")
        };
        assert_eq!(b.commits[0].summary, "café crème", "{encoding}");
        assert_eq!(b.commits[0].author, "Zoë Ünal", "{encoding}");
    }
}

#[tokio::test]
async fn the_working_file_blamed_is_the_one_checked_not_read_again() {
    // The bytes checked go to Git on its standard input: a file changed on disk after the
    // check cannot reach Git. Shown here by blaming a version that is not on disk at all.
    let t = TestRepo::new();
    t.write("f.txt", b"a\nb\n");
    t.commit("one");
    t.write("f.txt", b"a\nb\nc\n");
    let (runner, _) = t.runner();
    let repo = t.repo();
    let of = BlameOf::Worktree(WorktreeSide::Unstaged);
    let memegit_core::read::blame::BlameStep::Run(job) =
        memegit_core::read::blame::plan_blame(&repo, "f.txt", &of).unwrap()
    else {
        panic!("not run")
    };
    // The file grows past what was checked; the blame is still of the checked version.
    t.write("f.txt", b"a\nb\nc\nd\ne\nf\n");
    let cancel = CancelToken::new();
    let read = GitRead {
        runner: &runner,
        context: context(),
        cancel: &cancel,
    };
    let printed = job.run(&read).await.unwrap();
    let answer = job.finish(printed).unwrap();
    assert_eq!(
        owners(&answer),
        [Some("one".into()), Some("one".into()), None]
    );
}

//! Resetting the current branch to a commit after choosing what happens to the work it
//! would lose (`reset_to`): kept on a new branch, stashed, or discarded; and the read of
//! what the dialog says first (`reset_look`). Among what they pin: each plan's parts and
//! the order undo walks them back in, every refusal changing nothing, and no refusal
//! echoing what was sent.

use crate::common::{RepoState, TestRepo, newest, undo_newest};
use memegit_core::ErrorKind;
use memegit_core::read::forecast::{self, ResetLook};
use memegit_core::read::status::GitStatus;
use memegit_core::steps::StepKind;
use memegit_core::write::ResetMode;
use memegit_core::write::branch_ops::NAME_PART_TOO_LONG;
use memegit_core::write::reset_ops::{
    BAD_NAME, BRANCH_FAILED, BRANCH_MOVED, IN_THE_WAY_NO_UNDO, IN_THE_WAY_TOO_LARGE, INTENT_TO_ADD,
    NAME_AMBIGUOUS, NAME_TAKEN, NOT_A_COMMIT, NOT_AN_ID, NOT_ON_BRANCH, NOT_THAT_BRANCH, ResetDone,
    ResetPlan,
};
use memegit_core::write::{CancelToken, EnvSource, OpOutcome, RepoWriter, cancellable};

/// `main` at `base` (with `staged.txt`, `edited.txt`), then three commits of its own;
/// then uncommitted work of every kind: a staged change, an unstaged change and an
/// untracked file. Returns the repository, `base` and the tip.
fn ahead_with_work() -> (TestRepo, String, String) {
    let repo = TestRepo::new();
    repo.write("staged.txt", b"base\n");
    repo.write("edited.txt", b"base\n");
    let base = repo.commit("base");
    for n in 1..=3 {
        repo.write(&format!("c{n}.txt"), format!("{n}\n").as_bytes());
        repo.commit(&format!("commit {n}"));
    }
    let tip = repo.git(&["rev-parse", "HEAD"]);
    repo.write("staged.txt", b"staged\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("edited.txt", b"unstaged\n");
    repo.write("new.txt", b"untracked\n");
    (repo, base, tip)
}

fn status_reader(t: &TestRepo) -> GitStatus {
    GitStatus {
        git: memegit_core::platform::locate_git().expect("locate git"),
        env: EnvSource::fixed(t.clean_env()),
    }
}

fn look(t: &TestRepo, oid: &str) -> ResetLook {
    forecast::reset_look(&t.repo(), &status_reader(t), oid).expect("look")
}

/// `reset_to` of `target` with `plan`, sent the branch HEAD is on and its commit now, as
/// the dialog sends what it showed (`main` when HEAD is detached).
async fn go(
    writer: &RepoWriter,
    repo: &TestRepo,
    target: &str,
    plan: &ResetPlan,
) -> memegit_core::Result<ResetDone> {
    let branch = if repo.try_git(&["symbolic-ref", "-q", "HEAD"]) {
        repo.git(&["symbolic-ref", "--short", "HEAD"])
    } else {
        "main".to_string()
    };
    let at = repo.git(&["rev-parse", "HEAD"]);
    writer.reset_to(target, plan, &branch, &at).await
}

fn keep(name: &str) -> ResetPlan {
    ResetPlan::Keep { name: name.into() }
}

fn rev(repo: &TestRepo, name: &str) -> String {
    repo.git(&["rev-parse", name])
}

/// The newest stash entry holds the three kinds of work `ahead_with_work` made.
fn stash_holds_the_work(repo: &TestRepo, short: &str) {
    assert_eq!(
        repo.git(&["log", "-g", "--format=%gs", "refs/stash"]),
        format!("On main: Before resetting main to {short}")
    );
    // The index commit, the working tree commit, the untracked files' commit.
    assert_eq!(repo.git(&["show", "stash@{0}^2:staged.txt"]), "staged");
    assert_eq!(repo.git(&["show", "stash@{0}:edited.txt"]), "unstaged");
    assert_eq!(repo.git(&["show", "stash@{0}^3:new.txt"]), "untracked");
}

/// The kinds of the steps filed, oldest first.
fn kinds(writer: &memegit_core::write::RepoWriter) -> Vec<StepKind> {
    writer.steps().steps.iter().rev().map(|s| s.kind).collect()
}

/// Undoes the newest step `n` times.
async fn undo_times(writer: &memegit_core::write::RepoWriter, n: usize) {
    for _ in 0..n {
        undo_newest(writer).await.expect("undo");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn keep_makes_a_branch_at_the_old_tip_stashes_and_resets() {
    let (repo, base, tip) = ahead_with_work();
    let (writer, _) = repo.writer();
    let done = go(&writer, &repo, &base, &keep("main-backup"))
        .await
        .expect("reset");
    // What was done, for the notice.
    assert_eq!(
        done,
        ResetDone {
            kept: Some("main-backup".into()),
            stashed: true
        }
    );
    assert_eq!(rev(&repo, "refs/heads/main-backup"), tip);
    assert_eq!(rev(&repo, "refs/heads/main"), base);
    assert_eq!(repo.git(&["symbolic-ref", "HEAD"]), "refs/heads/main");
    assert_eq!(
        repo.git(&["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
    stash_holds_the_work(&repo, &base[..7]);
    assert_eq!(
        kinds(&writer),
        [
            StepKind::BranchCreate,
            StepKind::StashSave,
            StepKind::ResetHard
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn stash_stashes_and_resets_with_no_branch() {
    let (repo, base, _) = ahead_with_work();
    let branches = repo.git(&["for-each-ref", "--format=%(refname)", "refs/heads"]);
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &ResetPlan::Stash)
        .await
        .expect("reset");
    assert_eq!(rev(&repo, "refs/heads/main"), base);
    assert_eq!(
        repo.git(&["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
    stash_holds_the_work(&repo, &base[..7]);
    assert_eq!(
        repo.git(&["for-each-ref", "--format=%(refname)", "refs/heads"]),
        branches
    );
    assert_eq!(kinds(&writer), [StepKind::StashSave, StepKind::ResetHard]);
}

#[tokio::test(flavor = "current_thread")]
async fn discard_is_the_hard_reset() {
    let (repo, base, _) = ahead_with_work();
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &ResetPlan::Discard)
        .await
        .expect("reset");
    assert_eq!(rev(&repo, "refs/heads/main"), base);
    // As `git reset --hard`: tracked changes gone, the untracked file kept.
    assert_eq!(repo.git(&["status", "--porcelain"]), "?? new.txt");
    assert_eq!(repo.git(&["show", "HEAD:staged.txt"]), "base");
    assert!(!repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/stash"]));
    assert_eq!(kinds(&writer), [StepKind::ResetHard]);
    assert_eq!(
        newest(&writer).title,
        format!("Reset main to {} (hard)", &base[..7])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_to_stash_makes_no_stash() {
    let (repo, base, tip) = ahead_with_work();
    repo.git(&["stash", "push", "-q", "--include-untracked"]);
    repo.git(&["stash", "drop", "-q"]);
    let (writer, _) = repo.writer();
    let done = go(&writer, &repo, &base, &keep("kept"))
        .await
        .expect("reset");
    assert_eq!(
        done,
        ResetDone {
            kept: Some("kept".into()),
            stashed: false
        }
    );
    assert_eq!(rev(&repo, "refs/heads/kept"), tip);
    assert!(!repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/stash"]));
    assert_eq!(
        kinds(&writer),
        [StepKind::BranchCreate, StepKind::ResetHard]
    );

    let (repo, base, _) = ahead_with_work();
    repo.git(&["stash", "push", "-q", "--include-untracked"]);
    repo.git(&["stash", "drop", "-q"]);
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &ResetPlan::Stash)
        .await
        .expect("reset");
    assert_eq!(rev(&repo, "refs/heads/main"), base);
    assert!(!repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/stash"]));
    assert_eq!(kinds(&writer), [StepKind::ResetHard]);
}

/// Runs `plan` to `target`, expects a refusal with `message`, and checks nothing changed
/// and no step was filed.
async fn refused(repo: &TestRepo, target: &str, plan: ResetPlan, message: &str, kind: ErrorKind) {
    let before: RepoState = repo.state();
    let (writer, _) = repo.writer();
    let e = go(&writer, repo, target, &plan).await.unwrap_err();
    assert_eq!(e.message, message);
    assert_eq!(e.kind, kind);
    assert!(e.detail.is_none(), "{:?}", e.detail);
    assert_eq!(repo.state(), before);
    assert!(writer.steps().steps.is_empty(), "no step filed");
}

#[tokio::test(flavor = "current_thread")]
async fn a_name_that_is_taken_or_not_valid_is_refused_changing_nothing() {
    let (repo, base, _) = ahead_with_work();
    repo.git(&["branch", "taken", &base]);
    let gf = ErrorKind::GitFailed;
    refused(&repo, &base, keep("taken"), NAME_TAKEN, gf).await;
    refused(&repo, &base, keep("main"), NAME_TAKEN, gf).await;
    for bad in [
        "bad..name",
        "-x",
        "",
        "HEAD",
        "refs/heads/x",
        "a b",
        "@{-1}",
        "a~1",
        "x.lock",
    ] {
        refused(&repo, &base, keep(bad), BAD_NAME, gf).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_detached_head_is_refused_changing_nothing() {
    let (repo, base, tip) = ahead_with_work();
    repo.git(&["stash", "push", "-q", "--include-untracked"]);
    repo.git(&["switch", "-q", "--detach", &tip]);
    repo.git(&["stash", "pop", "-q"]);
    for plan in [keep("x"), ResetPlan::Stash, ResetPlan::Discard] {
        refused(&repo, &base, plan, NOT_ON_BRANCH, ErrorKind::GitFailed).await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_operation_in_progress_is_refused_changing_nothing() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", b"other\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"main\n");
    repo.commit("main");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .merge("other", memegit_core::write::FastForward::Never)
            .await
            .unwrap(),
        OpOutcome::Conflicts
    );
    drop(writer);
    let stopped = "A merge is in progress. Continue or abort it first.";
    assert_eq!(look(&repo, &base).stopped.as_deref(), Some(stopped));
    // A stash cannot hold unmerged entries: the two plans that stash are refused.
    for plan in [keep("x"), ResetPlan::Stash] {
        refused(&repo, &base, plan, stopped, ErrorKind::GitFailed).await;
    }
    // The discard is today's hard reset: it clears the merge.
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &ResetPlan::Discard)
        .await
        .expect("discard");
    assert_eq!(rev(&repo, "refs/heads/main"), base);
    assert!(!repo.path().join(".git/MERGE_HEAD").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn a_conflict_left_by_a_stash_apply_is_cleared_by_discard_only() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    repo.write("a.txt", b"mine\n");
    repo.git(&["stash", "push", "-q"]);
    repo.write("a.txt", b"theirs\n");
    repo.commit("theirs");
    assert!(
        !repo.try_git(&["stash", "apply", "-q"]),
        "the apply conflicts"
    );
    let stopped = "Some files have unresolved conflicts. Resolve them first.";
    assert_eq!(look(&repo, &base).stopped.as_deref(), Some(stopped));
    for plan in [keep("x"), ResetPlan::Stash] {
        refused(&repo, &base, plan, stopped, ErrorKind::GitFailed).await;
    }
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &ResetPlan::Discard)
        .await
        .expect("discard");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[tokio::test(flavor = "current_thread")]
async fn a_target_that_is_not_a_commit_is_refused_without_echoing_it() {
    let (repo, base, _) = ahead_with_work();
    let blob = repo.git(&["rev-parse", &format!("{base}:staged.txt")]);
    let missing = "1".repeat(40);
    for target in [blob.as_str(), missing.as_str()] {
        for plan in [keep("x"), ResetPlan::Stash, ResetPlan::Discard] {
            refused(&repo, target, plan, NOT_A_COMMIT, ErrorKind::GitFailed).await;
        }
    }
    for bad in ["main", "HEAD", "--hard", &base[..7], "x\u{202e}"] {
        refused(
            &repo,
            bad,
            ResetPlan::Discard,
            NOT_AN_ID,
            ErrorKind::Internal,
        )
        .await;
    }
}

#[tokio::test(flavor = "current_thread")]
async fn undo_walks_each_plan_back_to_the_exact_start() {
    for (plan, parts) in [
        (keep("main-backup"), 3),
        (ResetPlan::Stash, 2),
        (ResetPlan::Discard, 1),
    ] {
        let (repo, base, _) = ahead_with_work();
        let start = repo.state();
        let (writer, _) = repo.writer();
        go(&writer, &repo, &base, &plan).await.expect("reset");
        assert_eq!(writer.steps().steps.len(), parts, "{plan:?}");
        // The reset first, then the stash, then the branch.
        let titles: Vec<String> = writer
            .steps()
            .steps
            .iter()
            .map(|s| s.title.clone())
            .collect();
        assert_eq!(titles[0], format!("Reset main to {} (hard)", &base[..7]));
        undo_times(&writer, parts).await;
        assert_eq!(repo.state(), start, "{plan:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_look_says_what_leaves_and_what_is_uncommitted() {
    let (repo, base, tip) = ahead_with_work();
    let seen = look(&repo, &base);
    assert_eq!(
        seen,
        ResetLook {
            branch: Some("main".into()),
            head: Some(tip.clone()),
            target: base.clone(),
            subject: "base".into(),
            leaves: 3,
            leaves_more: false,
            changed: 3,
            in_submodules: 0,
            stopped: None,
            intent_to_add: false,
            in_the_way: 0,
            in_the_way_names: Vec::new(),
            in_the_way_more: false,
            in_the_way_kept: true,
        }
    );
    let one = rev(&repo, "HEAD~1");
    assert_eq!(
        (look(&repo, &one).leaves, look(&repo, &one).leaves_more),
        (1, false)
    );
    let at_tip = look(&repo, &tip);
    assert_eq!(
        (at_tip.leaves, at_tip.leaves_more, at_tip.subject.as_str()),
        (0, false, "commit 3")
    );
    // Past the bound: the count stops there and says there are more.
    let bounded =
        forecast::reset_look_within(&repo.repo(), &status_reader(&repo), &base, 2).expect("look");
    assert_eq!((bounded.leaves, bounded.leaves_more), (2, true));
    let exact =
        forecast::reset_look_within(&repo.repo(), &status_reader(&repo), &base, 3).expect("look");
    assert_eq!((exact.leaves, exact.leaves_more), (3, false));
}

#[tokio::test(flavor = "current_thread")]
async fn the_look_on_a_clean_detached_head_and_its_refusals() {
    let (repo, base, tip) = ahead_with_work();
    repo.git(&["stash", "push", "-q", "--include-untracked"]);
    repo.git(&["switch", "-q", "--detach", &tip]);
    let seen = look(&repo, &base);
    assert_eq!((seen.branch, seen.changed, seen.leaves), (None, 0, 3));
    let reader = status_reader(&repo);
    let e = forecast::reset_look(&repo.repo(), &reader, "x\u{202e}").unwrap_err();
    assert_eq!(e.message, NOT_AN_ID);
    let e = forecast::reset_look(&repo.repo(), &reader, &"1".repeat(40)).unwrap_err();
    assert_eq!(e.message, NOT_A_COMMIT);
}

/// A writer whose `git` runs the real one but fails every command holding ` WORD `.
#[cfg(unix)]
fn writer_failing(repo: &TestRepo, word: &str, bin: &std::path::Path) -> RepoWriter {
    writer_scripted(
        repo,
        &format!("*\" {word} \"*) echo broken >&2; exit 128;;"),
        bin,
    )
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_part_that_fails_stops_the_rest_and_says_what_was_done() {
    let bin = tempfile::tempdir().unwrap();
    let cases = [
        (
            keep("kept"),
            "reset",
            "The new branch was created and your changes are in the newest stash; the reset did not happen.",
            true,
            true,
        ),
        (
            keep("kept"),
            "stash",
            "The new branch was created; your changes were not stashed and the reset did not happen.",
            true,
            false,
        ),
        (
            ResetPlan::Stash,
            "reset",
            "Your changes are in the newest stash; the reset did not happen.",
            false,
            true,
        ),
    ];
    for (plan, word, message, branch, stash) in cases {
        let (repo, base, tip) = ahead_with_work();
        let writer = writer_failing(&repo, word, bin.path());
        let e = go(&writer, &repo, &base, &plan).await.unwrap_err();
        assert_eq!(e.message, message, "{plan:?} {word}");
        assert!(e.log_entry.is_some(), "Git's own failure is logged");
        assert!(e.detail.unwrap_or_default().contains("broken"));
        assert_eq!(
            rev(&repo, "refs/heads/main"),
            tip,
            "the branch did not move"
        );
        assert_eq!(
            repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/heads/kept"]),
            branch
        );
        assert_eq!(
            repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/stash"]),
            stash
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_branch_left_or_moved_since_the_question_is_refused_changing_nothing() {
    let (repo, base, tip) = ahead_with_work();
    repo.git(&["branch", "feat", &tip]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    for plan in [keep("x"), ResetPlan::Stash, ResetPlan::Discard] {
        // The question was about feat; HEAD is on main.
        let e = writer
            .reset_to(&base, &plan, "feat", &tip)
            .await
            .unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.kind),
            (NOT_THAT_BRANCH, ErrorKind::GitFailed)
        );
        // The question saw main at base; it is at the tip.
        let e = writer
            .reset_to(&base, &plan, "main", &base)
            .await
            .unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.kind),
            (BRANCH_MOVED, ErrorKind::GitFailed)
        );
        assert!(e.detail.is_none());
    }
    // The tip seen is checked as an id too, and not echoed.
    let e = writer
        .reset_to(&base, &ResetPlan::Stash, "main", "x\u{202e}")
        .await
        .unwrap_err();
    assert_eq!(e.message, NOT_AN_ID);
    assert_eq!(repo.state(), before);
    assert!(writer.steps().steps.is_empty());
}

/// `main` at `base` tracking `secret.cfg` and `a.txt`; then a commit that stops tracking
/// `secret.cfg` and ignores it; then the ignored file holds `precious` and `a.txt` is
/// edited. A reset to `base` writes `secret.cfg` over the ignored file.
fn ignored_in_the_way() -> (TestRepo, String) {
    let repo = TestRepo::new();
    repo.write("secret.cfg", b"base\n");
    repo.write("a.txt", b"a\n");
    let base = repo.commit("base");
    repo.git(&["rm", "-q", "--cached", "secret.cfg"]);
    repo.write(".gitignore", b"secret.cfg\n");
    repo.commit("stop tracking secret.cfg");
    repo.write("secret.cfg", b"precious\n");
    repo.write("a.txt", b"edited\n");
    (repo, base)
}

fn read(repo: &TestRepo, path: &str) -> Vec<u8> {
    std::fs::read(repo.path().join(path)).expect("read")
}

#[tokio::test(flavor = "current_thread")]
async fn an_ignored_file_in_the_way_is_named_and_undo_brings_it_back() {
    let (repo, base) = ignored_in_the_way();
    let seen = look(&repo, &base);
    assert_eq!(
        (
            seen.in_the_way,
            seen.in_the_way_names,
            seen.in_the_way_kept,
            seen.changed
        ),
        (1, vec!["secret.cfg".to_string()], true, 1)
    );
    for (plan, parts) in [(keep("bk"), 3), (ResetPlan::Stash, 2)] {
        let (repo, base) = ignored_in_the_way();
        let start = repo.state();
        let (writer, _) = repo.writer();
        go(&writer, &repo, &base, &plan).await.expect("reset");
        assert_eq!(read(&repo, "secret.cfg"), b"base\n", "{plan:?}");
        // The reset kept a copy of what it overwrote: it can be undone.
        assert!(
            matches!(
                writer.steps().steps[0].undo,
                memegit_core::steps::UndoState::CanBeUndone
            ),
            "{plan:?}: the reset is undoable"
        );
        undo_times(&writer, parts).await;
        assert_eq!(read(&repo, "secret.cfg"), b"precious\n", "{plan:?}");
        assert_eq!(read(&repo, "a.txt"), b"edited\n", "{plan:?}");
        assert_eq!(repo.state(), start, "{plan:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_ignored_file_in_the_way_too_large_to_copy_refuses_keep_and_stash() {
    for plan in [keep("bk"), ResetPlan::Stash] {
        let (repo, base) = ignored_in_the_way();
        repo.write("secret.cfg", &[b'x'; 4096]);
        let before = repo.state();
        let (writer, _) = repo.writer();
        writer.set_copy_limit(1024);
        let e = go(&writer, &repo, &base, &plan).await.unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.kind),
            (IN_THE_WAY_TOO_LARGE, ErrorKind::GitFailed)
        );
        assert_eq!(read(&repo, "secret.cfg"), [b'x'; 4096]);
        assert_eq!(repo.state(), before);
        assert!(writer.steps().steps.is_empty());
    }
}

/// `main` at `base` tracking `a.txt` and `d/big.log`; then a commit that stops tracking the
/// log and ignores `*.log`; then the ignored log holds `big` (bytes), next to an untracked
/// `d/u.txt`, so the status lists `d/` as untracked as a whole; and `a.txt` is edited.
fn ignored_inside_an_untracked_folder(big: &[u8]) -> (TestRepo, String) {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.write("d/big.log", b"base\n");
    let base = repo.commit("base");
    repo.git(&["rm", "-q", "--cached", "d/big.log"]);
    repo.write(".gitignore", b"*.log\n");
    repo.commit("stop tracking the log");
    repo.write("d/big.log", big);
    repo.write("d/u.txt", b"untracked\n");
    repo.write("a.txt", b"edited\n");
    (repo, base)
}

#[tokio::test(flavor = "current_thread")]
async fn an_ignored_file_inside_an_untracked_folder_is_named_and_undo_brings_it_back() {
    let (repo, base) = ignored_inside_an_untracked_folder(b"precious\n");
    assert!(repo.git(&["status", "--porcelain"]).contains("?? d/"));
    let seen = look(&repo, &base);
    assert_eq!(
        (seen.in_the_way, seen.in_the_way_names, seen.in_the_way_more),
        (1, vec!["d/big.log".to_string()], false)
    );
    for (plan, parts) in [(keep("bk"), 3), (ResetPlan::Stash, 2)] {
        let (repo, base) = ignored_inside_an_untracked_folder(b"precious\n");
        let start = repo.state();
        let (writer, _) = repo.writer();
        go(&writer, &repo, &base, &plan).await.expect("reset");
        assert_eq!(read(&repo, "d/big.log"), b"base\n", "{plan:?}");
        undo_times(&writer, parts).await;
        assert_eq!(read(&repo, "d/big.log"), b"precious\n", "{plan:?}");
        assert_eq!(read(&repo, "d/u.txt"), b"untracked\n", "{plan:?}");
        assert_eq!(repo.state(), start, "{plan:?}");
    }
    // Past the bound of paths asked: said, and the work cannot be saved.
    let bounded =
        forecast::reset_look_within(&repo.repo(), &status_reader(&repo), &base, 0).expect("look");
    assert!(bounded.in_the_way_more);
    assert!(!bounded.in_the_way_kept);
}

/// Too large to copy: refused before the first part, so no stash is left half done.
#[tokio::test(flavor = "current_thread")]
async fn an_ignored_file_inside_an_untracked_folder_too_large_is_refused_before_the_stash() {
    for plan in [keep("bk"), ResetPlan::Stash] {
        let (repo, base) = ignored_inside_an_untracked_folder(&[b'x'; 4096]);
        let before = repo.state();
        let (writer, _) = repo.writer();
        writer.set_copy_limit(1024);
        let e = go(&writer, &repo, &base, &plan).await.unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.kind),
            (IN_THE_WAY_TOO_LARGE, ErrorKind::GitFailed)
        );
        assert_eq!(read(&repo, "d/big.log"), [b'x'; 4096]);
        assert_eq!(repo.state(), before);
        assert!(writer.steps().steps.is_empty());
    }
}

/// Where undo keeps no copies (a sparse checkout), anything in the way refuses Keep and
/// Stash before the first part, the file inside an untracked folder too.
#[tokio::test(flavor = "current_thread")]
async fn in_a_sparse_checkout_anything_in_the_way_refuses_keep_and_stash() {
    for plan in [keep("bk"), ResetPlan::Stash] {
        let (repo, base) = ignored_inside_an_untracked_folder(b"precious\n");
        repo.git(&["config", "core.sparseCheckout", "true"]);
        let seen = look(&repo, &base);
        assert_eq!((seen.in_the_way, seen.in_the_way_kept), (1, false));
        let before = repo.state();
        let (writer, _) = repo.writer();
        let e = go(&writer, &repo, &base, &plan).await.unwrap_err();
        assert_eq!(e.message, IN_THE_WAY_NO_UNDO);
        assert_eq!(read(&repo, "d/big.log"), b"precious\n");
        assert_eq!(repo.state(), before);
        assert!(writer.steps().steps.is_empty());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn discard_never_reaches_into_submodules() {
    let (repo, _sub, base) = submodule_work();
    repo.git(&["config", "submodule.recurse", "true"]);
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &ResetPlan::Discard)
        .await
        .expect("reset");
    assert_eq!(rev(&repo, "refs/heads/main"), base);
    assert_eq!(read(&repo, "sm/s.txt"), b"edited inside\n");
    undo_times(&writer, 1).await;
    assert_ne!(rev(&repo, "refs/heads/main"), base);
    assert_eq!(read(&repo, "sm/s.txt"), b"edited inside\n");
}

/// [`submodule_work`] with the submodule's commit moved after `base`: the tip records a
/// newer commit of `sm` than `base` does, and `sm/s.txt` is edited inside it.
fn moved_submodule_work() -> (TestRepo, TestRepo, String) {
    let (repo, sub, base) = submodule_work();
    let inside = [
        "-C",
        "sm",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    repo.git(&[&inside[..], &["checkout", "-q", "--", "s.txt"]].concat());
    repo.write("sm/t.txt", b"t\n");
    repo.git(&[&inside[..], &["add", "t.txt"]].concat());
    repo.git(&[&inside[..], &["commit", "-q", "-m", "sub second"]].concat());
    repo.git(&["add", "sm"]);
    repo.commit("move sm");
    repo.write("sm/s.txt", b"edited inside\n");
    (repo, sub, base)
}

/// Neither the reset nor its undo reaches into a submodule, even when the person's
/// configuration recurses and the submodule's commit differs between the tip and the
/// target: Cmd+Z leaves the edit inside it.
#[tokio::test(flavor = "current_thread")]
async fn undo_never_reaches_into_submodules() {
    for (plan, parts) in [
        (Some(keep("bk")), 2),
        (Some(ResetPlan::Stash), 1),
        (Some(ResetPlan::Discard), 1),
        (None, 1),
    ] {
        let (repo, _sub, base) = moved_submodule_work();
        repo.git(&["config", "submodule.recurse", "true"]);
        let tip = rev(&repo, "refs/heads/main");
        let (writer, _) = repo.writer();
        match &plan {
            Some(plan) => {
                go(&writer, &repo, &base, plan).await.expect("reset");
            }
            None => writer.reset(&base, ResetMode::Hard).await.expect("reset"),
        }
        assert_eq!(rev(&repo, "refs/heads/main"), base, "{plan:?}");
        assert_eq!(read(&repo, "sm/s.txt"), b"edited inside\n", "{plan:?}");
        undo_times(&writer, parts).await;
        assert_eq!(rev(&repo, "refs/heads/main"), tip, "{plan:?}");
        assert_eq!(read(&repo, "sm/s.txt"), b"edited inside\n", "{plan:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_intent_to_add_entry_refuses_the_plans_that_stash() {
    let (repo, base, _) = ahead_with_work();
    repo.write("n.txt", b"n\n");
    repo.git(&["add", "-N", "n.txt"]);
    assert!(look(&repo, &base).intent_to_add);
    for plan in [keep("x"), ResetPlan::Stash] {
        refused(&repo, &base, plan, INTENT_TO_ADD, ErrorKind::GitFailed).await;
    }
}

/// A repository with a submodule `sm` committed at `base`, then a commit of its own; and
/// an edit inside the submodule only. Returns it, the submodule's source, and `base`.
fn submodule_work() -> (TestRepo, TestRepo, String) {
    let sub = TestRepo::new();
    sub.write("s.txt", b"s\n");
    sub.commit("sub first");
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    let url = sub.path().to_str().unwrap().to_owned();
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &url,
        "sm",
    ]);
    let base = repo.commit("add submodule");
    repo.write("c.txt", b"c\n");
    repo.commit("more");
    repo.write("sm/s.txt", b"edited inside\n");
    (repo, sub, base)
}

#[tokio::test(flavor = "current_thread")]
async fn changes_inside_a_submodule_are_left_as_they_are_and_not_stashed() {
    let (repo, _sub, base) = submodule_work();
    let seen = look(&repo, &base);
    assert_eq!((seen.changed, seen.in_submodules), (0, 1));
    for (plan, parts) in [
        (ResetPlan::Stash, vec![StepKind::ResetHard]),
        (
            keep("bk"),
            vec![StepKind::BranchCreate, StepKind::ResetHard],
        ),
    ] {
        let (repo, _sub, base) = submodule_work();
        // Even when the person's configuration recurses into submodules.
        repo.git(&["config", "submodule.recurse", "true"]);
        let (writer, _) = repo.writer();
        go(&writer, &repo, &base, &plan).await.expect("reset");
        assert_eq!(rev(&repo, "refs/heads/main"), base);
        assert_eq!(kinds(&writer), parts, "{plan:?}");
        assert_eq!(read(&repo, "sm/s.txt"), b"edited inside\n", "{plan:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_name_too_long_or_another_refs_is_refused_changing_nothing() {
    let (repo, base, _) = ahead_with_work();
    let gf = ErrorKind::GitFailed;
    let long = "a".repeat(251);
    refused(&repo, &base, keep(&long), NAME_PART_TOO_LONG, gf).await;
    refused(
        &repo,
        &base,
        keep(&format!("x/{long}")),
        NAME_PART_TOO_LONG,
        gf,
    )
    .await;
    repo.git(&["tag", "v1", &base]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &base]);
    refused(&repo, &base, keep("v1"), NAME_AMBIGUOUS, gf).await;
    refused(&repo, &base, keep("origin/main"), NAME_AMBIGUOUS, gf).await;
    // 250 bytes is accepted.
    let (writer, _) = repo.writer();
    go(&writer, &repo, &base, &keep(&"b".repeat(250)))
        .await
        .expect("reset");
}

/// A writer whose `git` runs `script` (a `case " $* " in` body) before the real one.
#[cfg(unix)]
fn writer_scripted(repo: &TestRepo, script: &str, bin: &std::path::Path) -> RepoWriter {
    use memegit_core::oplog::OpLog;
    use memegit_core::write::GitRunner;
    use std::sync::Arc;
    let fake = bin.join("git");
    let mut git = memegit_core::platform::locate_git().expect("locate git");
    crate::common::write_executable(
        &fake,
        &format!(
            "#!/bin/sh\ncase \" $* \" in {script} esac\nexec '{}' \"$@\"\n",
            git.path.display()
        ),
    );
    git.path = fake;
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(git, EnvSource::fixed(repo.clean_env()), oplog, None, None);
    RepoWriter::new(repo.repo(), Arc::new(runner), 1)
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_failed_new_branch_is_said_in_a_fixed_sentence() {
    let bin = tempfile::tempdir().unwrap();
    let (repo, base, _) = ahead_with_work();
    let before = repo.state();
    let writer = writer_scripted(
        &repo,
        "*\" branch \"*) echo broken >&2; exit 128;;",
        bin.path(),
    );
    let e = go(&writer, &repo, &base, &keep("kept")).await.unwrap_err();
    assert_eq!(
        (e.message.as_str(), e.kind),
        (BRANCH_FAILED, ErrorKind::GitFailed)
    );
    assert!(e.detail.unwrap_or_default().contains("broken"));
    assert_eq!(repo.state(), before);
}

/// Runs `plan` with a `git` that stops at the part named by `word` until cancelled: before
/// running it, or, with `after`, once the real command has finished.
#[cfg(unix)]
async fn cancelled(
    plan: ResetPlan,
    word: &str,
    after: bool,
) -> (TestRepo, String, memegit_core::Result<ResetDone>) {
    let (repo, base, _) = ahead_with_work();
    let real = memegit_core::platform::locate_git()
        .expect("locate git")
        .path;
    let first = if after {
        format!("'{}' \"$@\"; ", real.display())
    } else {
        String::new()
    };
    let (writer, result) = cancelled_with(&repo, &base, plan, word, &first).await;
    drop(writer);
    (repo, base, result)
}

/// Runs `plan` in `repo` with a `git` that, at the part named by `word`, runs the shell
/// words `first`, then stops until cancelled. Returns the writer, for undo.
#[cfg(unix)]
async fn cancelled_with(
    repo: &TestRepo,
    base: &str,
    plan: ResetPlan,
    word: &str,
    first: &str,
) -> (
    memegit_core::write::RepoWriter,
    memegit_core::Result<ResetDone>,
) {
    let bin = tempfile::tempdir().unwrap();
    let started = bin.path().join("started");
    let writer = writer_scripted(
        repo,
        &format!(
            "*\" {word} \"*) {first}: > '{}'; exec sleep 30;;",
            started.display()
        ),
        bin.path(),
    );
    let token = CancelToken::new();
    let (fire, seen) = (token.clone(), started.clone());
    let watcher = std::thread::spawn(move || {
        while !seen.exists() {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        fire.cancel();
    });
    let result = cancellable(token, go(&writer, repo, base, &plan)).await;
    watcher.join().unwrap();
    // The script's folder outlives the run: undo runs Git through it too.
    std::mem::forget(bin);
    (writer, result)
}

/// [`cancelled`] before the part ran: its error.
#[cfg(unix)]
async fn cancelled_at(plan: ResetPlan, word: &str) -> memegit_core::CoreError {
    cancelled(plan, word, false).await.2.unwrap_err()
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_after_a_part_is_told_and_one_before_any_is_not() {
    let e = cancelled_at(ResetPlan::Stash, "reset").await;
    assert_eq!(
        (e.message.as_str(), e.kind),
        (
            "Your changes are in the newest stash; the reset did not happen.",
            ErrorKind::GitFailed
        )
    );
    assert!(e.detail.unwrap_or_default().starts_with("Cancelled."));
    let e = cancelled_at(keep("kept"), "stash").await;
    assert_eq!(
        (e.message.as_str(), e.kind),
        (
            "The new branch was created; your changes were not stashed and the reset did not \
             happen.",
            ErrorKind::GitFailed
        )
    );
    // The first part cancelled: nothing was done, and the cancel stays one.
    let e = cancelled_at(ResetPlan::Stash, "stash").await;
    assert_eq!(e.kind, ErrorKind::Cancelled);
}

/// A cancel that lands after Git finished a part: what is there is said, never that the
/// part did not happen; after the last part, it is a success.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_after_a_part_finished_says_what_is_there() {
    let (repo, _, result) = cancelled(ResetPlan::Stash, "stash", true).await;
    let e = result.unwrap_err();
    assert_eq!(
        (e.message.as_str(), e.kind),
        (
            "Your changes are in the newest stash; the reset did not happen.",
            ErrorKind::GitFailed
        )
    );
    assert!(repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/stash"]));

    let (_, _, result) = cancelled(keep("kept"), "stash", true).await;
    assert_eq!(
        result.unwrap_err().message,
        "The new branch was created and your changes are in the newest stash; the reset did \
         not happen."
    );

    let (repo, _, result) = cancelled(keep("kept"), "branch", true).await;
    let e = result.unwrap_err();
    assert_eq!(
        (e.message.as_str(), e.kind),
        (
            "The new branch was created; the reset did not happen.",
            ErrorKind::GitFailed
        )
    );
    assert!(repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/heads/kept"]));

    for plan in [keep("kept"), ResetPlan::Stash, ResetPlan::Discard] {
        let (repo, base, result) = cancelled(plan.clone(), "reset", true).await;
        let done = result.expect("the reset finished: a success");
        assert_eq!(rev(&repo, "refs/heads/main"), base, "{plan:?}");
        assert_eq!(done.stashed, plan != ResetPlan::Discard, "{plan:?}");
    }
}

/// A cancel during the reset part that lands after Git rewrote files but before it moved
/// the branch: said as a reset that may not have finished, and filed so that Cmd+Z puts
/// the files back, then takes the stash back, then deletes the new branch: the exact start.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_reset_cancelled_after_it_rewrote_files_is_said_and_undone() {
    for (plan, parts, said) in [
        (
            ResetPlan::Stash,
            2,
            "Your changes are in the newest stash. The reset may not have finished: some \
             files were changed.",
        ),
        (
            keep("kept"),
            3,
            "The new branch was created and your changes are in the newest stash. The reset \
             may not have finished: some files were changed.",
        ),
    ] {
        let (repo, base, tip) = ahead_with_work();
        let start = repo.state();
        // As Git's checkout does before it moves the branch: one file deleted, one rewritten.
        let dir = repo.path().display().to_string();
        let first = format!("rm -f '{dir}/c1.txt'; printf 'half\\n' > '{dir}/c2.txt'; ");
        let (writer, result) = cancelled_with(&repo, &base, plan.clone(), "reset", &first).await;
        let e = result.unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.kind),
            (said, ErrorKind::GitFailed),
            "{plan:?}"
        );
        assert_eq!(rev(&repo, "refs/heads/main"), tip, "{plan:?}");
        undo_times(&writer, parts).await;
        assert_eq!(repo.state(), start, "{plan:?}");
        assert_eq!(read(&repo, "c2.txt"), b"2\n", "{plan:?}");
    }
}

/// When the target is the tip and the reset part never started, a cancel says nothing
/// more than any cancel before a part: here nothing else was done, so it stays silent.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_before_a_reset_to_the_tip_started_stays_silent() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    let tip = repo.commit("first");
    let before = repo.state();
    let (_writer, result) = cancelled_with(&repo, &tip, ResetPlan::Stash, "reset", "").await;
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert_eq!(repo.state(), before);
}

/// The promise still guards the reset after the stash: an ignored file in the way that
/// grows past what undo copies between the check and the reset (here, as the stash runs)
/// refuses the reset rather than lose it; the stash is said, the file is untouched.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn the_promise_refuses_the_reset_when_a_file_in_the_way_outgrew_the_copy() {
    let (repo, base) = ignored_in_the_way();
    let bin = tempfile::tempdir().unwrap();
    let real = memegit_core::platform::locate_git()
        .expect("locate git")
        .path;
    let file = repo.path().join("secret.cfg");
    let writer = writer_scripted(
        &repo,
        &format!(
            "*\" stash \"*) '{}' \"$@\"; code=$?; head -c 4096 /dev/zero >> '{}'; exit $code;;",
            real.display(),
            file.display()
        ),
        bin.path(),
    );
    writer.set_copy_limit(1024);
    let e = go(&writer, &repo, &base, &ResetPlan::Stash)
        .await
        .unwrap_err();
    // The refusal's own kind (`Io`), its words in the detail.
    assert_eq!(
        (e.message.as_str(), e.kind),
        (
            "Your changes are in the newest stash; the reset did not happen.",
            ErrorKind::Io
        )
    );
    assert!(e.detail.is_some_and(|d| d.contains("larger than it keeps")));
    assert_ne!(rev(&repo, "refs/heads/main"), base);
    assert_eq!(read(&repo, "secret.cfg").len(), "precious\n".len() + 4096);
    // The stash can be undone: the changes come back.
    undo_times(&writer, 1).await;
    assert_eq!(read(&repo, "a.txt"), b"edited\n");
}

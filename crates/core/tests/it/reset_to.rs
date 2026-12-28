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
use memegit_core::write::reset_ops::{
    BAD_NAME, NAME_TAKEN, NOT_A_COMMIT, NOT_AN_ID, NOT_ON_BRANCH, ResetPlan,
};
use memegit_core::write::{EnvSource, OpOutcome};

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
    writer
        .reset_to(&base, &keep("main-backup"))
        .await
        .expect("reset");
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
    writer
        .reset_to(&base, &ResetPlan::Stash)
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
    writer
        .reset_to(&base, &ResetPlan::Discard)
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
    writer.reset_to(&base, &keep("kept")).await.expect("reset");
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
    writer
        .reset_to(&base, &ResetPlan::Stash)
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
    let e = writer.reset_to(target, &plan).await.unwrap_err();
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
    for plan in [keep("x"), ResetPlan::Stash, ResetPlan::Discard] {
        refused(
            &repo,
            &base,
            plan,
            "A merge is in progress. Continue or abort it first.",
            ErrorKind::GitFailed,
        )
        .await;
    }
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
        writer.reset_to(&base, &plan).await.expect("reset");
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
fn writer_failing(
    repo: &TestRepo,
    word: &str,
    bin: &std::path::Path,
) -> memegit_core::write::RepoWriter {
    use memegit_core::oplog::OpLog;
    use memegit_core::write::GitRunner;
    use std::sync::Arc;
    let fake = bin.join("git");
    let mut git = memegit_core::platform::locate_git().expect("locate git");
    crate::common::write_executable(
        &fake,
        &format!(
            "#!/bin/sh\ncase \" $* \" in *\" {word} \"*) echo broken >&2; exit 128;; esac\nexec '{}' \"$@\"\n",
            git.path.display()
        ),
    );
    git.path = fake;
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(git, EnvSource::fixed(repo.clean_env()), oplog, None, None);
    memegit_core::write::RepoWriter::new(repo.repo(), Arc::new(runner), 1)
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
        let e = writer.reset_to(&base, &plan).await.unwrap_err();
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

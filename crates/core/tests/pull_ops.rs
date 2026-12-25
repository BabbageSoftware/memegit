//! The pull request panel's writes: fetching a fork's head as `pr/N` or the remote's
//! branches, and the step that records a merge made on GitHub. Every remote is a local
//! folder; nothing here talks to GitHub.

mod common;

use common::{TestRepo, newest};
use memegit_core::steps::{CannotUndo, StepKind, UndoState};
use memegit_core::write::CancelToken;
use memegit_core::write::pull_ops::{PrFetch, not_fetched, pr_branch};
use memegit_core::{CoreError, ErrorKind};

/// A bare remote with `main` and a pull request's head at `refs/pull/7/head` (one commit
/// past `main`), and a clone of it from before that head existed. The remote, the clone,
/// and the head's commit id.
fn with_pull_head() -> (TestRepo, TestRepo, String) {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    let local = TestRepo::clone_from(&remote);
    seed.git(&["switch", "-q", "-c", "theirs"]);
    let head = seed.commit("From a fork");
    seed.git(&["push", "-q", "origin", "theirs:refs/pull/7/head"]);
    (remote, local, head)
}

#[tokio::test(flavor = "current_thread")]
async fn a_forks_head_is_fetched_as_pr_n_from_the_number_only() {
    let (_remote, local, head) = with_pull_head();
    let (writer, oplog) = local.writer();
    writer
        .pr_fetch(
            None,
            "origin",
            PrFetch::Head(7),
            |_| {},
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(pr_branch(7), "pr/7");
    assert_eq!(local.git(&["rev-parse", "refs/heads/pr/7"]), head);
    let step = newest(&writer);
    assert_eq!(
        (step.kind, step.title.as_str()),
        (StepKind::Fetch, "Fetch #7")
    );
    // B156: it made pr/7, so it does not say it changed nothing.
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::FetchedPullRequest));
    let logged = oplog.list().last().unwrap().command.clone();
    assert!(
        logged.ends_with("fetch --progress -- origin refs/pull/7/head:refs/heads/pr/7"),
        "{logged}"
    );

    // Again, with nothing new: still where it was.
    writer
        .pr_fetch(
            None,
            "origin",
            PrFetch::Head(7),
            |_| {},
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(local.git(&["rev-parse", "refs/heads/pr/7"]), head);
}

#[tokio::test(flavor = "current_thread")]
async fn a_head_is_not_fetched_into_a_checked_out_pr_branch() {
    let (_remote, local, _head) = with_pull_head();
    let (writer, oplog) = local.writer();
    let never = CancelToken::new();
    writer
        .pr_fetch(None, "origin", PrFetch::Head(7), |_| {}, &never)
        .await
        .unwrap();
    local.git(&["switch", "-q", "pr/7"]);
    let before = oplog.list().len();
    let err = writer
        .pr_fetch(None, "origin", PrFetch::Head(7), |_| {}, &never)
        .await
        .unwrap_err();
    assert_eq!(
        err.message,
        "pr/7 is checked out. Switch to another branch, then check out #7 again."
    );
    // No fetch ran.
    assert!(
        oplog.list()[before..]
            .iter()
            .all(|e| !e.command.contains("fetch"))
    );

    // Checked out in another worktree: that worktree is named.
    local.git(&["switch", "-q", "main"]);
    let other = local.path().with_file_name("other");
    local.git(&["worktree", "add", "-q", other.to_str().unwrap(), "pr/7"]);
    let err = writer
        .pr_fetch(None, "origin", PrFetch::Head(7), |_| {}, &never)
        .await
        .unwrap_err();
    assert!(
        err.message
            .starts_with("pr/7 is checked out in the worktree at "),
        "{}",
        err.message
    );
}

#[tokio::test(flavor = "current_thread")]
async fn only_a_listed_remote_and_a_number_of_the_shape_are_fetched() {
    let (_remote, local, _head) = with_pull_head();
    let (writer, oplog) = local.writer();
    let never = CancelToken::new();
    for remote in ["upstream", "-origin", "--upload-pack=x", ""] {
        let err = writer
            .pr_fetch(None, remote, PrFetch::Head(7), |_| {}, &never)
            .await
            .unwrap_err();
        assert_eq!(err.message, format!("There is no remote named {remote:?}."));
    }
    for number in [0, 1_000_000_000] {
        let err = writer
            .pr_fetch(None, "origin", PrFetch::Head(number), |_| {}, &never)
            .await
            .unwrap_err();
        assert_eq!(err.message, "This is not a pull request's number.");
    }
    assert!(oplog.list().iter().all(|e| !e.command.contains("fetch")));
    // A number with no head on the remote: Git's failure, nothing made.
    assert!(
        writer
            .pr_fetch(None, "origin", PrFetch::Head(8), |_| {}, &never)
            .await
            .is_err()
    );
    assert!(!local.try_git(&["rev-parse", "--verify", "-q", "refs/heads/pr/8"]));
}

#[tokio::test(flavor = "current_thread")]
async fn the_remotes_branches_are_fetched_as_the_toolbars_fetch_does() {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    let local = TestRepo::clone_from(&remote);
    seed.git(&["push", "-q", "origin", "main:feature/x"]);
    let (writer, oplog) = local.writer();
    writer
        .pr_fetch(None, "origin", PrFetch::Remote, |_| {}, &CancelToken::new())
        .await
        .unwrap();
    assert!(local.try_git(&[
        "rev-parse",
        "--verify",
        "-q",
        "refs/remotes/origin/feature/x"
    ]));
    assert_eq!(newest(&writer).title, "Fetch origin");
    let logged = oplog.list().last().unwrap().command.clone();
    assert!(
        logged.ends_with("fetch --prune --progress -- origin"),
        "{logged}"
    );
}

/// A listed remote whose name is outside the remote-name rule (Git allows `@`): fetched,
/// but its name is kept in no record or title; a name not listed that could hold a secret
/// is not quoted in the refusal.
#[tokio::test(flavor = "current_thread")]
async fn a_remote_name_outside_the_rule_is_not_kept_or_quoted() {
    let (remote, local, _head) = with_pull_head();
    local.git(&["remote", "add", "tok@en", &remote.url()]);
    let (writer, _) = local.writer();
    let never = CancelToken::new();
    writer
        .pr_fetch(None, "tok@en", PrFetch::Remote, |_| {}, &never)
        .await
        .unwrap();
    assert!(local.try_git(&["rev-parse", "--verify", "-q", "refs/remotes/tok@en/main"]));
    assert_eq!(newest(&writer).title, "Fetch a remote");
    let err = writer
        .pr_fetch(None, "ghp_made_up@x", PrFetch::Remote, |_| {}, &never)
        .await
        .unwrap_err();
    assert_eq!(err.message, "There is no remote with that name.");
}

/// A checkout's "not fetched" refusal quotes a remote's name only when it could not hold
/// a secret.
#[test]
fn the_not_fetched_sentence_quotes_only_a_name_that_holds_no_secret() {
    assert_eq!(
        not_fetched("origin", "feature/x"),
        "origin/feature/x is not fetched. Fetch origin, then try again."
    );
    assert_eq!(
        not_fetched("tok@en", "feature/x"),
        "The branch feature/x of this pull request is not fetched. Fetch its remote, then try \
         again."
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_merge_on_github_is_a_step_that_cannot_be_undone_naming_the_number_and_base() {
    let repo = TestRepo::new();
    repo.commit("base");
    let (writer, oplog) = repo.writer();
    writer
        .pr_merge_record(128, Some("main"), Ok(()))
        .await
        .unwrap();
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::PullRequestMerge);
    assert_eq!(step.title, "Merge #128 into main on GitHub");
    assert!(step.ok);
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::OnGithub));
    let entry = oplog.list().last().unwrap().clone();
    assert_eq!(entry.command, "Merge #128 into main on GitHub");
    assert_eq!(entry.exit_code, Some(0));

    // A refusal: recorded, and returned as it was.
    let refusal = CoreError::new(ErrorKind::Io, "GitHub did not allow this merge.");
    let err = writer
        .pr_merge_record(9, None, Err(refusal))
        .await
        .unwrap_err();
    assert_eq!(err.message, "GitHub did not allow this merge.");
    let step = newest(&writer);
    assert_eq!(step.title, "Merge #9 on GitHub");
    assert!(!step.ok);
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));
    let entry = oplog.list().last().unwrap().clone();
    assert_eq!(entry.command, "Merge #9 on GitHub");
    assert_eq!(entry.output, "GitHub did not allow this merge.");
    // Nothing local changed: no Git command ran for either.
    assert!(oplog.list().iter().all(|e| !e.command.starts_with("git ")));
}

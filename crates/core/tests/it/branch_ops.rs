//! The writer's branch methods on real repositories: create, switch (to a local branch, to
//! a remote branch through a local one, detached), rename and delete. Among what they pin:
//! the refusals (an unknown start, an invalid name or one that reads as an option, the
//! checked-out branch, an unmerged branch without force), a hook's failure reaching the
//! error's detail, and a branch that cannot be read said as a read failure.

use crate::common::TestRepo;
use perseus_core::oplog::OpLog;
use perseus_core::{ErrorKind, HeadState};

/// A repository with one commit on `main` and a file `a.txt`.
fn base() -> (TestRepo, String) {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    let first = repo.commit("first");
    (repo, first)
}

fn head(repo: &TestRepo) -> HeadState {
    repo.repo().head().unwrap()
}

fn branch_exists(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&[
        "show-ref",
        "--verify",
        "--quiet",
        &format!("refs/heads/{name}"),
    ])
}

/// Commands in the log other than the name checks.
fn commands_run(oplog: &OpLog) -> Vec<String> {
    oplog
        .list()
        .into_iter()
        .map(|e| e.command)
        .filter(|c| !c.starts_with("git check-ref-format"))
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn branch_create_makes_a_branch_at_start_and_stays() {
    let (repo, first) = base();
    repo.write("a.txt", b"two\n");
    repo.commit("second");
    let (writer, _) = repo.writer();
    writer.branch_create("topic", &first, false).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "refs/heads/topic"]), first);
    assert_eq!(head(&repo), HeadState::Branch("main".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn branch_create_with_checkout_switches_to_it() {
    let (repo, first) = base();
    let (writer, _) = repo.writer();
    writer.branch_create("feat/x", "main", true).await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("feat/x".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), first);
}

#[tokio::test(flavor = "current_thread")]
async fn branch_create_from_an_unknown_start_fails_before_git_runs() {
    let (repo, _) = base();
    let (writer, oplog) = repo.writer();
    for start in ["nope", "main~1", "-x", "--orphan", ""] {
        let err = writer
            .branch_create("topic", start, true)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{start:?}");
    }
    assert!(!branch_exists(&repo, "topic"));
    assert_eq!(commands_run(&oplog), Vec::<String>::new());
}

#[tokio::test(flavor = "current_thread")]
async fn branch_switch_moves_head_to_a_local_branch() {
    let (repo, first) = base();
    repo.git(&["branch", "topic"]);
    repo.write("a.txt", b"two\n");
    repo.commit("second");
    let (writer, _) = repo.writer();
    writer.branch_switch("topic").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("topic".into()));
    assert_eq!(std::fs::read(repo.path().join("a.txt")).unwrap(), b"one\n");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), first);
}

#[tokio::test(flavor = "current_thread")]
async fn branch_switch_to_a_missing_branch_creates_nothing() {
    let (repo, _) = base();
    let (writer, _) = repo.writer();
    let before = repo.git(&["for-each-ref"]);
    let err = writer.branch_switch("missing").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.message.contains("missing"), "{}", err.message);
    assert_eq!(repo.git(&["for-each-ref"]), before);
    assert_eq!(head(&repo), HeadState::Branch("main".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn switch_with_conflicting_local_changes_fails_and_changes_nothing() {
    let (repo, _) = base();
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("a.txt", b"topic\n");
    repo.commit("topic change");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"local edit\n");
    repo.write("new.txt", b"untracked\n");
    let status_before = repo.git(&["status", "--porcelain=v1"]);
    let (writer, _) = repo.writer();

    let err = writer.branch_switch("topic").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.detail.as_deref().unwrap_or("").contains("a.txt"),
        "{err:?}"
    );
    assert_eq!(head(&repo), HeadState::Branch("main".into()));
    assert_eq!(
        std::fs::read(repo.path().join("a.txt")).unwrap(),
        b"local edit\n"
    );
    assert_eq!(repo.git(&["status", "--porcelain=v1"]), status_before);

    // The queue is still usable after the failure.
    writer.branch_create("other", "main", false).await.unwrap();
    assert!(branch_exists(&repo, "other"));
}

/// A repository `origin` with branch `x`, and a clone-like copy that has fetched it.
fn with_remote() -> (TestRepo, TestRepo, String) {
    let upstream = TestRepo::new();
    upstream.write("a.txt", b"one\n");
    upstream.commit("first");
    upstream.git(&["switch", "-q", "-c", "x"]);
    upstream.write("x.txt", b"x\n");
    let x = upstream.commit("on x");
    let local = TestRepo::new();
    local.git(&["remote", "add", "origin", upstream.path().to_str().unwrap()]);
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["switch", "-q", "-c", "main", "--no-track", "origin/main"]);
    (upstream, local, x)
}

/// A branch made from a remote branch with another name has no upstream, so a push never
/// goes to that other branch unasked; switched to or not.
#[tokio::test(flavor = "current_thread")]
async fn branch_create_from_a_remote_branch_with_another_name_has_no_upstream() {
    for checkout in [false, true] {
        let (_upstream, repo, x) = with_remote();
        let (writer, _) = repo.writer();
        writer
            .branch_create("mine", "origin/x", checkout)
            .await
            .unwrap();
        assert_eq!(repo.git(&["rev-parse", "refs/heads/mine"]), x);
        assert!(
            !repo.try_git(&["config", "branch.mine.remote"]),
            "checkout {checkout}"
        );
        assert!(
            !repo.try_git(&["config", "branch.mine.merge"]),
            "checkout {checkout}"
        );
        let expected = if checkout { "mine" } else { "main" };
        assert_eq!(head(&repo), HeadState::Branch(expected.into()));
    }
}

/// A branch made from the remote branch of its own name tracks it, as Git's configuration
/// says (by default it does); the start may be the short or the full name.
#[tokio::test(flavor = "current_thread")]
async fn branch_create_from_the_remote_branch_of_its_own_name_tracks_it() {
    for (checkout, start) in [
        (false, "origin/x"),
        (true, "origin/x"),
        (false, "refs/remotes/origin/x"),
        (true, "refs/remotes/origin/x"),
    ] {
        let (_upstream, repo, x) = with_remote();
        let (writer, _) = repo.writer();
        writer.branch_create("x", start, checkout).await.unwrap();
        assert_eq!(repo.git(&["rev-parse", "refs/heads/x"]), x);
        assert_eq!(repo.git(&["config", "branch.x.remote"]), "origin");
        assert_eq!(repo.git(&["config", "branch.x.merge"]), "refs/heads/x");
    }
}

/// Only a remote branch with the branch's own name is tracked: with `branch.autoSetupMerge`
/// set to `always`, a branch made from a local branch still gets no upstream.
#[tokio::test(flavor = "current_thread")]
async fn branch_create_from_a_local_branch_has_no_upstream_even_when_git_would_track() {
    for checkout in [false, true] {
        let (_upstream, repo, _) = with_remote();
        repo.git(&["config", "branch.autoSetupMerge", "always"]);
        let (writer, _) = repo.writer();
        writer
            .branch_create("topic", "main", checkout)
            .await
            .unwrap();
        assert!(
            !repo.try_git(&["config", "branch.topic.remote"]),
            "checkout {checkout}"
        );
        assert!(
            !repo.try_git(&["config", "branch.topic.merge"]),
            "checkout {checkout}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn switching_to_a_remote_branch_creates_a_tracking_branch() {
    let (_upstream, repo, x) = with_remote();
    let (writer, _) = repo.writer();
    writer.branch_switch("origin/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("x".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), x);
    assert_eq!(repo.git(&["config", "branch.x.remote"]), "origin");
    assert_eq!(repo.git(&["config", "branch.x.merge"]), "refs/heads/x");
}

#[tokio::test(flavor = "current_thread")]
async fn switching_to_a_remote_branch_uses_an_existing_local_branch_as_it_is() {
    let (_upstream, repo, x) = with_remote();
    let main = repo.git(&["rev-parse", "main"]);
    repo.git(&["branch", "--no-track", "x", "main"]);
    let (writer, _) = repo.writer();
    writer.branch_switch("origin/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("x".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), main);
    assert_ne!(main, x);
    assert!(!repo.try_git(&["config", "branch.x.remote"]));
}

/// A local branch literally named `origin/x` is not the remote branch `origin/x`: a switch
/// to the remote branch takes local `x` (made, tracking it), and a switch to the local
/// branch of that name still takes that branch.
#[tokio::test(flavor = "current_thread")]
async fn a_local_branch_named_like_a_remote_branch_is_not_taken_for_it() {
    let (_upstream, repo, x) = with_remote();
    let main = repo.git(&["rev-parse", "main"]);
    repo.git(&["branch", "--no-track", "origin/x", "main"]);
    let (writer, _) = repo.writer();
    writer.remote_branch_switch("origin/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("x".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), x);
    assert_eq!(repo.git(&["config", "branch.x.merge"]), "refs/heads/x");
    // Local `x` exists now: taken as it is.
    writer.branch_switch("main").await.unwrap();
    writer.remote_branch_switch("origin/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("x".into()));

    writer.branch_switch("origin/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("origin/x".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), main);

    // Not a remote branch: refused, even with a local branch of that name.
    repo.git(&["branch", "--no-track", "origin/y", "main"]);
    let err = writer.remote_branch_switch("origin/y").await.unwrap_err();
    assert_eq!(
        err.message,
        r#"There is no remote branch named "origin/y"."#
    );
}

/// The branch command run last, from the log.
fn last_branch_command(oplog: &OpLog) -> String {
    commands_run(oplog)
        .into_iter()
        .rfind(|c| c.starts_with("git branch") || c.starts_with("git switch"))
        .unwrap()
}

/// With a local branch `origin/x` beside the remote branch `origin/x` (at another commit),
/// the short name `origin/x` is ambiguous to Git, which refuses to start a branch from it.
/// Each is passed by its full name, and the new branch starts where the start chosen is.
/// Only the remote branch of the new branch's own name is tracked.
#[tokio::test(flavor = "current_thread")]
async fn branch_create_from_an_ambiguous_short_name_passes_the_full_name() {
    for checkout in [false, true] {
        let (_upstream, repo, x) = with_remote();
        let main = repo.git(&["rev-parse", "main"]);
        repo.git(&["branch", "--no-track", "origin/x", "main"]);
        assert_ne!(main, x);
        let (writer, oplog) = repo.writer();

        writer
            .branch_create("x", "refs/remotes/origin/x", checkout)
            .await
            .unwrap();
        assert_eq!(repo.git(&["rev-parse", "refs/heads/x"]), x);
        assert_eq!(repo.git(&["config", "branch.x.remote"]), "origin");
        assert_eq!(repo.git(&["config", "branch.x.merge"]), "refs/heads/x");
        let expected = if checkout {
            "git switch --create x --end-of-options refs/remotes/origin/x"
        } else {
            "git branch --end-of-options x refs/remotes/origin/x"
        };
        assert_eq!(last_branch_command(&oplog), expected);
        if checkout {
            writer.branch_switch("main").await.unwrap();
        }

        writer
            .branch_create("from-local", "refs/heads/origin/x", checkout)
            .await
            .unwrap();
        assert_eq!(repo.git(&["rev-parse", "refs/heads/from-local"]), main);
        assert!(!repo.try_git(&["config", "branch.from-local.remote"]));
        let expected = if checkout {
            "git switch --create from-local --no-track --end-of-options refs/heads/origin/x"
        } else {
            "git branch --no-track --end-of-options from-local refs/heads/origin/x"
        };
        assert_eq!(last_branch_command(&oplog), expected);
        if checkout {
            writer.branch_switch("main").await.unwrap();
        }

        // The short name is Git's and gix's local branch: that one, by its full name.
        writer
            .branch_create("short", "origin/x", checkout)
            .await
            .unwrap();
        assert_eq!(repo.git(&["rev-parse", "refs/heads/short"]), main);
        assert!(last_branch_command(&oplog).ends_with(" refs/heads/origin/x"));
    }
}

/// A branch from local branch `origin/x` named `x`, with the remote branch `origin/x` also
/// there, is made from the local one, with no upstream: it is not the remote branch of its
/// own name.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_named_x_from_local_origin_x_does_not_track_the_remote_branch() {
    let (_upstream, repo, _) = with_remote();
    let main = repo.git(&["rev-parse", "main"]);
    repo.git(&["branch", "--no-track", "origin/x", "main"]);
    let (writer, _) = repo.writer();
    writer
        .branch_create("x", "refs/heads/origin/x", false)
        .await
        .unwrap();
    assert_eq!(repo.git(&["rev-parse", "refs/heads/x"]), main);
    assert!(!repo.try_git(&["config", "branch.x.remote"]));
}

/// A tag and a branch of one name (at different commits): each start is passed by its full
/// name and the branch starts at its commit; a name only one reference has stays short.
#[tokio::test(flavor = "current_thread")]
async fn a_tag_and_a_branch_of_one_name_are_passed_by_their_full_names() {
    let (repo, first) = base();
    repo.git(&["tag", "dup"]);
    repo.write("a.txt", b"two\n");
    let second = repo.commit("second");
    repo.git(&["branch", "dup"]);
    let (writer, oplog) = repo.writer();

    writer
        .branch_create("from-tag", "refs/tags/dup", false)
        .await
        .unwrap();
    assert_eq!(repo.git(&["rev-parse", "refs/heads/from-tag"]), first);
    assert_eq!(
        last_branch_command(&oplog),
        "git branch --no-track --end-of-options from-tag refs/tags/dup"
    );

    writer
        .branch_create("from-branch", "refs/heads/dup", false)
        .await
        .unwrap();
    assert_eq!(repo.git(&["rev-parse", "refs/heads/from-branch"]), second);
    assert_eq!(
        last_branch_command(&oplog),
        "git branch --no-track --end-of-options from-branch refs/heads/dup"
    );

    writer
        .branch_create("from-main", "refs/heads/main", false)
        .await
        .unwrap();
    assert_eq!(
        last_branch_command(&oplog),
        "git branch --no-track --end-of-options from-main main"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn checkout_detached_detaches_head_at_the_commit() {
    let (repo, first) = base();
    repo.write("a.txt", b"two\n");
    repo.commit("second");
    let (writer, _) = repo.writer();
    writer.checkout_detached(&first).await.unwrap();
    assert_eq!(head(&repo), HeadState::Detached(first.clone()));

    for bad in [&first[..7], "main", "HEAD", "-q"] {
        let err = writer.checkout_detached(bad).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal, "{bad:?}");
    }
    let missing = "0123456789012345678901234567890123456789";
    let err = writer.checkout_detached(missing).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert_eq!(head(&repo), HeadState::Detached(first));
}

#[tokio::test(flavor = "current_thread")]
async fn branch_rename_renames_a_branch_and_refuses_an_existing_name() {
    let (repo, first) = base();
    repo.git(&["branch", "old"]);
    repo.git(&["branch", "taken"]);
    let (writer, _) = repo.writer();
    writer.branch_rename("old", "new").await.unwrap();
    assert!(!branch_exists(&repo, "old"));
    assert_eq!(repo.git(&["rev-parse", "refs/heads/new"]), first);

    let err = writer.branch_rename("new", "taken").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(branch_exists(&repo, "new"));

    // Renaming the checked-out branch moves HEAD with it.
    writer.branch_rename("main", "trunk").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("trunk".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn branch_delete_deletes_a_merged_branch() {
    let (repo, _) = base();
    repo.git(&["branch", "done"]);
    let (writer, _) = repo.writer();
    writer.branch_delete("done", false).await.unwrap();
    assert!(!branch_exists(&repo, "done"));
}

#[tokio::test(flavor = "current_thread")]
async fn delete_unmerged_without_force_is_not_merged() {
    let (repo, _) = base();
    repo.git(&["switch", "-q", "-c", "wip"]);
    repo.write("b.txt", b"b\n");
    repo.commit("unmerged work");
    repo.git(&["switch", "-q", "main"]);
    let (writer, _) = repo.writer();

    let err = writer.branch_delete("wip", false).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::NotMerged);
    assert!(err.message.contains("wip"), "{}", err.message);
    assert!(branch_exists(&repo, "wip"));

    writer.branch_delete("wip", true).await.unwrap();
    assert!(!branch_exists(&repo, "wip"));
}

#[tokio::test(flavor = "current_thread")]
async fn deleting_the_checked_out_branch_is_refused() {
    let (repo, _) = base();
    let (writer, _) = repo.writer();
    for force in [false, true] {
        let err = writer.branch_delete("main", force).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(err.message.contains("checked out"), "{}", err.message);
    }
    assert!(branch_exists(&repo, "main"));
}

#[tokio::test(flavor = "current_thread")]
async fn invalid_branch_name_is_refused_before_git_runs() {
    let (repo, _) = base();
    repo.git(&["branch", "ok"]);
    let (writer, oplog) = repo.writer();
    let refs_before = repo.git(&["for-each-ref"]);
    for name in [
        "a..b",
        "-x",
        "a b",
        "",
        "HEAD",
        "refs/heads/y",
        "@{-1}",
        "x.lock",
    ] {
        let err = writer.branch_create(name, "main", true).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{name:?}");
        assert!(
            err.message.contains("not a valid branch name"),
            "{name:?}: {}",
            err.message
        );
        assert!(writer.branch_rename("ok", name).await.is_err(), "{name:?}");
    }
    for name in ["a..b", "-x", "a b"] {
        assert!(writer.branch_switch(name).await.is_err(), "{name:?}");
        assert!(writer.branch_delete(name, true).await.is_err(), "{name:?}");
    }
    assert_eq!(commands_run(&oplog), Vec::<String>::new());
    assert_eq!(repo.git(&["for-each-ref"]), refs_before);
    assert_eq!(head(&repo), HeadState::Branch("main".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn branch_named_like_an_option_is_never_parsed_as_one() {
    let (repo, first) = base();
    // Git refuses to make these with `git branch`, but a ref can be written directly.
    repo.git(&["update-ref", "refs/heads/--force", "HEAD"]);
    repo.git(&["update-ref", "refs/heads/-D", "HEAD"]);
    repo.git(&["branch", "keep"]);
    repo.write("a.txt", b"local edit\n");
    let refs_before = repo.git(&["for-each-ref"]);
    let (writer, oplog) = repo.writer();

    assert!(writer.branch_switch("--force").await.is_err());
    assert!(writer.branch_delete("-D", false).await.is_err());
    assert!(writer.branch_rename("-D", "keep2").await.is_err());
    assert!(writer.branch_rename("keep", "--force").await.is_err());
    assert!(writer.branch_create("x", "--force", true).await.is_err());
    assert!(writer.branch_create("x", "-D", false).await.is_err());

    assert_eq!(commands_run(&oplog), Vec::<String>::new());
    assert_eq!(repo.git(&["for-each-ref"]), refs_before);
    assert_eq!(head(&repo), HeadState::Branch("main".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), first);
    assert_eq!(
        std::fs::read(repo.path().join("a.txt")).unwrap(),
        b"local edit\n"
    );

    // A branch named like a file is still a branch.
    repo.git(&["branch", "a.txt"]);
    writer.branch_switch("a.txt").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("a.txt".into()));
    assert_eq!(
        std::fs::read(repo.path().join("a.txt")).unwrap(),
        b"local edit\n"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn operations_on_detached_head_work() {
    let (repo, first) = base();
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("f.txt", b"f\n");
    let feature = repo.commit("feature work");
    repo.git(&["switch", "-q", "--detach", &first]);
    let (writer, _) = repo.writer();

    // Merge into a detached HEAD: fast-forwards and stays detached.
    let outcome = writer
        .merge("feature", perseus_core::write::FastForward::WhenPossible)
        .await
        .unwrap();
    assert_eq!(outcome, perseus_core::write::OpOutcome::Done);
    assert_eq!(head(&repo), HeadState::Detached(feature.clone()));

    // Create a branch from the detached HEAD and switch to it.
    writer.branch_create("rescued", "HEAD", true).await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("rescued".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), feature);
}

#[tokio::test(flavor = "current_thread")]
async fn post_checkout_hook_runs_on_switch_and_its_failure_reaches_the_detail() {
    let (repo, _) = base();
    repo.git(&["branch", "topic"]);
    repo.hook(
        "post-checkout",
        "#!/bin/sh\necho ran > .git/post-checkout-ran\necho hook says no >&2\nexit 1\n",
    );
    let (writer, _) = repo.writer();
    let err = writer.branch_switch("topic").await.unwrap_err();
    assert!(repo.path().join(".git/post-checkout-ran").exists());
    assert!(
        err.detail.as_deref().unwrap_or("").contains("hook says no"),
        "{err:?}"
    );
    // As from the command line: the switch happened, the hook's failure is reported.
    assert_eq!(head(&repo), HeadState::Branch("topic".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn switching_to_a_remote_branch_with_slashes_keeps_the_whole_branch_name() {
    let (upstream, repo, _) = with_remote();
    upstream.git(&["switch", "-q", "-c", "feature/x"]);
    upstream.write("fx.txt", b"fx\n");
    let fx = upstream.commit("feature x");
    repo.git(&["fetch", "-q", "origin"]);
    let (writer, _) = repo.writer();
    writer.branch_switch("origin/feature/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("feature/x".into()));
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), fx);
    assert_eq!(repo.git(&["config", "branch.feature/x.remote"]), "origin");
    assert_eq!(
        repo.git(&["config", "branch.feature/x.merge"]),
        "refs/heads/feature/x"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_branch_on_two_remotes_is_never_guessed() {
    let (upstream, repo, _) = with_remote();
    repo.git(&["remote", "add", "fork", upstream.path().to_str().unwrap()]);
    repo.git(&["fetch", "-q", "fork"]);
    let refs_before = repo.git(&["for-each-ref"]);
    let (writer, _) = repo.writer();

    // The bare name matches origin/x and fork/x: refused, nothing created.
    let err = writer.branch_switch("x").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.message.contains("no branch named"), "{}", err.message);
    assert_eq!(repo.git(&["for-each-ref"]), refs_before);
    assert_eq!(head(&repo), HeadState::Branch("main".into()));

    // Naming the remote is not a guess.
    writer.branch_switch("fork/x").await.unwrap();
    assert_eq!(head(&repo), HeadState::Branch("x".into()));
    assert_eq!(repo.git(&["config", "branch.x.remote"]), "fork");
}

#[tokio::test(flavor = "current_thread")]
async fn branch_methods_in_a_repository_without_commits_follow_git() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"new\n");
    let (writer, _) = repo.writer();
    let missing = "1".repeat(40);
    for err in [
        writer.branch_create("x", "main", false).await.unwrap_err(),
        writer.branch_create("x", "HEAD", true).await.unwrap_err(),
        writer.branch_switch("main").await.unwrap_err(),
        writer.checkout_detached(&missing).await.unwrap_err(),
        writer.branch_delete("main", true).await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    }
    assert_eq!(repo.git(&["for-each-ref"]), "");

    // As in Git, the unborn current branch can be renamed.
    writer.branch_rename("main", "trunk").await.unwrap();
    assert_eq!(head(&repo), HeadState::Unborn("trunk".into()));
    assert!(repo.path().join("a.txt").exists());
}

/// A branch whose reference cannot be read is a read failure, never "There is no
/// branch named …".
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_branch_that_cannot_be_read_is_said_as_a_read_failure() {
    use std::os::unix::fs::PermissionsExt;
    let (repo, _) = base();
    repo.git(&["branch", "side"]);
    let file = repo.path().join(".git/refs/heads/side");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
    let (writer, _) = repo.writer();
    let err = writer.branch_switch("side").await.unwrap_err();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(!err.message.contains("There is no branch"), "{err:?}");
    assert_eq!(
        err.message,
        "The branch \"side\" could not be read, so nothing was done. Try again."
    );
    assert_eq!(head(&repo), HeadState::Branch("main".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_new_branch_name_with_a_part_longer_than_250_bytes_is_refused_without_echo() {
    use perseus_core::write::branch_ops::NAME_PART_TOO_LONG;
    let (repo, first) = base();
    let (writer, _) = repo.writer();
    repo.git(&["branch", "old"]);
    // Git accepts such a name, then fails to make its file and says so with the name and
    // the repository's path: refused first, in a fixed sentence, by every write that makes
    // a local branch.
    let long = format!("x/{}", "a".repeat(251));
    let refused = |e: perseus_core::CoreError| {
        assert_eq!(e.kind, ErrorKind::GitFailed);
        assert_eq!(e.message, NAME_PART_TOO_LONG);
        assert!(e.detail.is_none());
    };
    for checkout in [false, true] {
        refused(
            writer
                .branch_create(&long, &first, checkout)
                .await
                .unwrap_err(),
        );
    }
    refused(writer.branch_rename("old", &long).await.unwrap_err());
    let folder = repo.path().with_extension("wt");
    refused(
        writer
            .worktree_add(folder.to_str().unwrap(), &long, Some(&first))
            .await
            .unwrap_err(),
    );
    // A loose ref cannot hold such a part either: a packed one can, as a fetch may leave.
    let packed = repo.path().join(".git/packed-refs");
    let mut refs = std::fs::read_to_string(&packed).unwrap_or_default();
    refs.push_str(&format!("{first} refs/remotes/origin/{long}\n"));
    std::fs::write(&packed, refs).unwrap();
    repo.git(&["remote", "add", "origin", repo.path().to_str().unwrap()]);
    refused(
        writer
            .remote_branch_switch(&format!("origin/{long}"))
            .await
            .unwrap_err(),
    );
    assert!(!repo.git(&["for-each-ref", "refs/heads"]).contains(&long));
    // A part of 250 bytes is made, and the bound is per part: 2 + 249 bytes in all is fine.
    writer
        .branch_create(&"b".repeat(250), &first, false)
        .await
        .unwrap();
    writer
        .branch_create(&format!("f/{}", "c".repeat(249)), &first, false)
        .await
        .unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_long_name_that_makes_no_local_branch_is_not_bounded() {
    let (repo, first) = base();
    let (writer, _) = repo.writer();
    // A remote branch `f/` + 249 bytes (251 in all), as a fetch makes it.
    let name = format!("f/{}", "a".repeat(249));
    repo.git(&["remote", "add", "origin", repo.path().to_str().unwrap()]);
    repo.git(&["update-ref", &format!("refs/remotes/origin/{name}"), &first]);
    writer.set_upstream("main", "origin", &name).await.unwrap();
    writer
        .remote_branch_switch(&format!("origin/{name}"))
        .await
        .unwrap();
    assert_eq!(repo.git(&["symbolic-ref", "--short", "HEAD"]), name);
    // Its local branch now exists: switching to it again is no creation either.
    writer.branch_switch("main").await.unwrap();
    writer
        .remote_branch_switch(&format!("origin/{name}"))
        .await
        .unwrap();
}

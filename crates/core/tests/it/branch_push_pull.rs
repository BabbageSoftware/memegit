//! Push and pull on each branch (design `2026-12-23-branch-push-pull`): a push of a branch
//! that is not checked out, by the same rule as the toolbar's, and a fast-forward-only pull
//! of one, with its step and undo. Against local bare repositories over `file://`.

use crate::common::{TestRepo, newest, undo_newest};
use perseus_core::oplog::OpLog;
use perseus_core::steps::{StepKind, UndoState};
use perseus_core::write::CancelToken;
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops::{ForcedPush, PullMode, PushTarget, PushTo};
use perseus_core::{CoreError, ErrorKind};

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

/// A bare remote whose `main` has one commit.
fn remote_with_commit() -> TestRepo {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    remote
}

fn has_ref(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&["rev-parse", "--verify", "--quiet", name])
}

fn assert_refused(err: &CoreError, words: &str) {
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(err.message, words, "{err:?}");
}

fn assert_refusal_has(err: &CoreError, needle: &str) {
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        err.message.contains(needle),
        "{needle:?} in {:?}",
        err.message
    );
}

fn ran(oplog: &OpLog, needle: &str) -> bool {
    oplog.list().iter().any(|e| e.command.contains(needle))
}

fn last_command(oplog: &OpLog, needle: &str) -> String {
    oplog
        .list()
        .into_iter()
        .rev()
        .map(|e| e.command)
        .find(|c| c.contains(needle))
        .unwrap_or_else(|| panic!("no command with {needle:?}"))
}

/// Creates branch `name` at HEAD with one more commit (a file `<name>.txt`), and switches
/// back to the branch that was checked out; returns the new commit.
fn branch_with_commit(repo: &TestRepo, name: &str) -> String {
    let back = repo.git(&["branch", "--show-current"]);
    repo.git(&["switch", "-q", "-c", name]);
    // Each repository's own text, so two repositories never make the same commit.
    repo.write(
        &format!("{name}.txt"),
        format!("{name} {}\n", repo.path().display()).as_bytes(),
    );
    let tip = repo.commit(name);
    repo.git(&["switch", "-q", &back]);
    tip
}

/// What HEAD, the index and the working tree are: compared before and after a write that
/// must not touch them.
fn here(repo: &TestRepo) -> (String, String, String, String) {
    (
        repo.git(&["symbolic-ref", "HEAD"]),
        repo.git(&["rev-parse", "HEAD"]),
        repo.git(&["ls-files", "--stage"]),
        repo.git(&["status", "--porcelain=v1", "--untracked-files=all"]),
    )
}

/// Leaves a staged change, an unstaged change and an untracked file on the current branch.
fn dirty(repo: &TestRepo) {
    repo.write("a.txt", b"staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", b"unstaged\n");
    repo.write("loose.txt", b"loose\n");
}

// ---- push ----

#[tokio::test(flavor = "current_thread")]
async fn push_of_a_branch_not_checked_out_goes_to_its_own_name_sets_its_upstream_and_touches_nothing_here()
 {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let tip = branch_with_commit(&local, "feat");
    dirty(&local);
    let before = here(&local);
    let (writer, oplog) = local.writer();
    let to = to("origin", "feat", true);
    writer
        .push(
            None,
            Some("feat"),
            Some(&to),
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/feat"]), tip);
    assert_eq!(local.git(&["config", "branch.feat.remote"]), "origin");
    assert_eq!(
        local.git(&["config", "branch.feat.merge"]),
        "refs/heads/feat"
    );
    assert!(
        last_command(&oplog, " push ").ends_with(
            "push --progress --porcelain --no-follow-tags --set-upstream -- origin \
             refs/heads/feat:refs/heads/feat"
        ),
        "{}",
        last_command(&oplog, " push ")
    );
    assert_eq!(
        here(&local),
        before,
        "HEAD, index and working tree untouched"
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Push);
    assert_eq!(step.title, "Push feat");
}

#[tokio::test(flavor = "current_thread")]
async fn push_of_another_branch_goes_to_its_upstream_on_the_active_remote_under_another_name() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["branch", "-q", "mine", "--track", "origin/main"]);
    let tip = branch_with_commit_on(&local, "mine");
    let (writer, _) = local.writer();
    let target = writer
        .push_target(Some("mine"), None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (
            target.source.as_str(),
            target.remote.as_str(),
            target.branch.as_str()
        ),
        ("mine", "origin", "main")
    );
    assert!(!target.sets_upstream);
    writer
        .push(
            None,
            Some("mine"),
            None,
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), tip);
    assert!(!has_ref(&remote, "refs/heads/mine"));
    assert_eq!(
        local.git(&["config", "branch.mine.merge"]),
        "refs/heads/main"
    );
}

/// Adds a commit to existing branch `name` (switching to it and back).
fn branch_with_commit_on(repo: &TestRepo, name: &str) -> String {
    let back = repo.git(&["branch", "--show-current"]);
    repo.git(&["switch", "-q", name]);
    // Each repository's own text, so two repositories never make the same commit.
    repo.write(
        &format!("{name}.txt"),
        format!("{name} {}\n", repo.path().display()).as_bytes(),
    );
    let tip = repo.commit(name);
    repo.git(&["switch", "-q", &back]);
    tip
}

/// Changed on purpose (remotes design): a push follows the branch's upstream, on whichever
/// remote it is; the active remote no longer overrides it.
#[tokio::test(flavor = "current_thread")]
async fn push_of_a_branch_whose_upstream_is_on_another_remote_goes_there_and_keeps_its_upstream() {
    let remote = remote_with_commit();
    let fork = TestRepo::new_bare();
    let local = TestRepo::clone_from(&remote);
    local.git(&["remote", "add", "fork", &fork.url()]);
    branch_with_commit(&local, "side");
    local.git(&["push", "-q", "-u", "fork", "side"]);
    let tip = branch_with_commit_on(&local, "side");
    let (writer, oplog) = local.writer();
    writer
        .push(
            None,
            Some("side"),
            None,
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(fork.git(&["rev-parse", "refs/heads/side"]), tip);
    assert!(!has_ref(&remote, "refs/heads/side"));
    assert_eq!(local.git(&["config", "branch.side.remote"]), "fork");
    assert!(!last_command(&oplog, " push ").contains("--set-upstream"));
}

/// Half an upstream is none: the push goes where it is told, and the key set stays.
#[tokio::test(flavor = "current_thread")]
async fn push_of_a_branch_with_either_upstream_key_set_never_rewrites_it() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let tip = branch_with_commit(&local, "half");
    local.git(&["config", "branch.half.merge", "refs/heads/elsewhere"]);
    let (writer, oplog) = local.writer();
    let never = CancelToken::new();
    let err = writer
        .push(None, Some("half"), None, None, ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, "half has no upstream. Choose where to push it.");
    let to = to("origin", "half", false);
    writer
        .push(None, Some("half"), Some(&to), None, ignore(), &never)
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/half"]), tip);
    assert!(!last_command(&oplog, " push ").contains("--set-upstream"));
    assert_eq!(
        local.git(&["config", "branch.half.merge"]),
        "refs/heads/elsewhere"
    );
    assert!(!local.try_git(&["config", "branch.half.remote"]));
}

/// Where the push dialog says a branch goes.
fn to(remote: &str, name: &str, set_upstream: bool) -> PushTo {
    PushTo {
        remote: remote.into(),
        name: name.into(),
        set_upstream,
    }
}

/// A refused push of a branch that is not checked out is `PushRejected`; the forced push
/// with a lease goes only where it was confirmed, from that branch; a confirmation for
/// another branch, or one made before the branch moved, is refused.
#[tokio::test(flavor = "current_thread")]
async fn a_rejected_push_of_another_branch_can_be_forced_only_where_it_was_confirmed() {
    let remote = remote_with_commit();
    let ours = TestRepo::clone_from(&remote);
    let theirs = TestRepo::clone_from(&remote);
    // Theirs publishes `feat`; ours has its own `feat`, never pulled.
    branch_with_commit(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    ours.git(&["fetch", "-q"]);
    ours.git(&["switch", "-q", "-c", "feat"]);
    ours.write("ours.txt", b"ours\n");
    let mine = ours.commit("ours");
    ours.git(&["switch", "-q", "main"]);
    ours.git(&["branch", "-q", "--set-upstream-to=origin/feat", "feat"]);
    let other = branch_with_commit(&ours, "other");
    let (writer, oplog) = ours.writer();

    let err = writer
        .push(
            None,
            Some("feat"),
            None,
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");
    assert!(err.message.contains("origin/feat"), "{}", err.message);

    let target = writer
        .push_target(Some("feat"), None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(target.source, "feat");
    assert_eq!(target.source_oid, mine);
    let forced = confirmed(&target);

    // Confirmed for `feat`, asked for `other`: refused, nothing pushed.
    let pushes = oplog
        .list()
        .iter()
        .filter(|e| e.command.contains(" push "))
        .count();
    let err = writer
        .push(
            None,
            Some("other"),
            Some(&to("origin", "other", true)),
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "The push changed since you confirmed it. Push again to see what it does now.",
    );
    // `feat` moves after the confirmation: refused too.
    branch_with_commit_on(&ours, "feat");
    let err = writer
        .push(
            None,
            Some("feat"),
            None,
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "The push changed since you confirmed it. Push again to see what it does now.",
    );
    assert_eq!(
        oplog
            .list()
            .iter()
            .filter(|e| e.command.contains(" push "))
            .count(),
        pushes
    );
    assert!(!has_ref(&remote, "refs/heads/other"));

    // Confirmed afresh: the forced push goes to origin/feat only.
    let target = writer
        .push_target(Some("feat"), None, &CancelToken::new())
        .await
        .unwrap();
    writer
        .push(
            None,
            Some("feat"),
            None,
            Some(&confirmed(&target)),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/feat"]),
        ours.git(&["rev-parse", "refs/heads/feat"])
    );
    assert!(last_command(&oplog, " push ").contains("--force-with-lease=refs/heads/feat:"));
    assert!(!has_ref(&remote, "refs/heads/other"));
    let _ = other;
}

fn confirmed(target: &PushTarget) -> ForcedPush {
    ForcedPush {
        lease: target.tracking_oid.clone().expect("a copy to lease on"),
        remote: target.remote.clone(),
        branch: target.branch.clone(),
        source: target.source.clone(),
        source_oid: target.source_oid.clone(),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn push_of_a_branch_is_refused_in_words_before_git_pushes() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    // A branch whose name starts with "-": Git's own commands refuse to make one.
    let head = local.git(&["rev-parse", "HEAD"]);
    local.git(&["update-ref", "refs/heads/-x", &head]);
    let (writer, oplog) = local.writer();
    let never = CancelToken::new();

    let err = writer
        .push(None, Some("-x"), None, None, ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "The branch \"-x\" cannot be used here: its name starts with \"-\".",
    );
    for gone in ["gone", "", "refs/heads/main", "a..b", "x\ny"] {
        let err = writer
            .push(None, Some(gone), None, None, ignore(), &never)
            .await
            .unwrap_err();
        assert_refused(
            &err,
            "There is no such branch now: it may have been renamed or deleted.",
        );
    }
    let err = writer
        .push_target(Some("gone"), None, &never)
        .await
        .unwrap_err();
    assert_refusal_has(&err, "no such branch");
    assert!(!ran(&oplog, " push "), "Git never pushed");
    // A name Git was never given is not kept in a title either.
    assert_eq!(newest(&writer).title, "Push a branch");
}

#[tokio::test(flavor = "current_thread")]
async fn push_of_a_branch_with_no_remote_is_refused() {
    let local = TestRepo::new();
    local.commit("base");
    local.git(&["branch", "feat"]);
    let (writer, oplog) = local.writer();
    let err = writer
        .push(
            None,
            Some("feat"),
            None,
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(&err, "feat has no upstream. Choose where to push it.");
    assert!(!ran(&oplog, " push "));
}

/// The toolbar's Push (no branch named) is the current branch, as before.
#[tokio::test(flavor = "current_thread")]
async fn push_with_no_branch_named_pushes_the_current_branch() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    let tip = local.commit("next");
    branch_with_commit(&local, "feat");
    let (writer, _) = local.writer();
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), tip);
    assert!(!has_ref(&remote, "refs/heads/feat"));
    assert_eq!(newest(&writer).title, "Push main");
}

// ---- pull of a branch that is not checked out ----

/// `ours` with branch `feat` tracking `origin/feat`, both at the same commit; `theirs`
/// can publish more to it.
fn feat_on_both() -> (TestRepo, TestRepo, TestRepo, String) {
    let remote = remote_with_commit();
    let theirs = TestRepo::clone_from(&remote);
    let at = branch_with_commit(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let ours = TestRepo::clone_from(&remote);
    ours.git(&["branch", "-q", "feat", "--track", "origin/feat"]);
    (remote, ours, theirs, at)
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_another_branch_fast_forwards_it_as_a_step_whose_undo_puts_it_back() {
    let (_remote, ours, theirs, was) = feat_on_both();
    let new = branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    dirty(&ours);
    let before = here(&ours);
    let (writer, oplog) = ours.writer();
    writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), new);
    assert_eq!(ours.git(&["rev-parse", "refs/remotes/origin/feat"]), new);
    assert_eq!(
        here(&ours),
        before,
        "HEAD, index and working tree untouched"
    );
    assert!(
        last_command(&oplog, " fetch ")
            .ends_with("fetch --progress --write-fetch-head -- origin refs/heads/feat"),
        "{}",
        last_command(&oplog, " fetch ")
    );
    assert!(
        last_command(&oplog, " update-ref ").ends_with(&format!("refs/heads/feat {new} {was}")),
        "{}",
        last_command(&oplog, " update-ref ")
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::PullBranch);
    assert_eq!(step.title, "Pull feat");
    assert_eq!(step.undo, UndoState::CanBeUndone);

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    let lines: Vec<String> = plan.lines.iter().map(|l| l.text.clone()).collect();
    assert_eq!(
        lines,
        [
            format!(
                "Moves feat back to {}, where it was before the pull.",
                &was[..7]
            ),
            "What the pull fetched stays.".to_string(),
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), was);
    assert_eq!(ours.git(&["rev-parse", "refs/remotes/origin/feat"]), new);
    assert_eq!(here(&ours), before);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_branch_pull_is_refused_once_the_branch_moved_or_is_checked_out() {
    let (_remote, ours, theirs, _was) = feat_on_both();
    let new = branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let (writer, _) = ours.writer();
    writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();

    // Checked out since, here or in another worktree: moving it back would move it under
    // that worktree's files.
    ours.git(&["switch", "-q", "feat"]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("You are on feat now; this step was made on main."),
        "{plan:?}"
    );
    ours.git(&["switch", "-q", "main"]);
    let other = tempfile::tempdir().unwrap();
    let at = other.path().join("wt");
    ours.git(&["worktree", "add", "-q", at.to_str().unwrap(), "feat"]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some(
            "feat is checked out in another worktree now; switch it there to another branch \
             to undo the pull."
        ),
        "{plan:?}"
    );
    ours.git(&["worktree", "remove", at.to_str().unwrap()]);

    // Moved since.
    let moved = branch_with_commit_on(&ours, "feat");
    let plan = writer.undo_plan().await.unwrap();
    let refusal = plan.refusal.expect("refused");
    assert!(
        refusal.contains(&format!(
            "feat has moved since this step (it was {}, it is now {})",
            &new[..7],
            &moved[..7]
        )),
        "{refusal}"
    );
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), moved);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_another_branch_that_diverged_or_is_ahead_moves_nothing_and_says_why() {
    let (_remote, ours, theirs, _) = feat_on_both();
    // Ahead: ours has a commit the remote lacks.
    let ahead = branch_with_commit_on(&ours, "feat");
    let (writer, oplog) = ours.writer();
    let err = writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "feat is already ahead of origin/feat: there is nothing to pull.",
    );
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), ahead);

    // Diverged: the remote has a commit ours lacks as well.
    branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let err = writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "feat cannot be pulled without switching to it: it and origin/feat have each got \
         commits the other lacks. Switch to feat, then pull.",
    );
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), ahead);
    assert!(!ran(&oplog, " update-ref "));
    // What was fetched stays.
    assert_eq!(
        ours.git(&["rev-parse", "refs/remotes/origin/feat"]),
        theirs.git(&["rev-parse", "refs/heads/feat"])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_another_branch_takes_its_upstream_and_refuses_one_with_none() {
    let remote = remote_with_commit();
    let theirs = TestRepo::clone_from(&remote);
    let ours = TestRepo::clone_from(&remote);
    // `mine` tracks origin/main under another name; `solo` has no upstream.
    ours.git(&["branch", "-q", "mine", "--track", "origin/main"]);
    ours.git(&["branch", "-q", "solo"]);
    theirs.write("t.txt", b"t\n");
    let main_tip = theirs.commit("more");
    theirs.git(&["push", "-q", "origin", "main"]);
    theirs.git(&["push", "-q", "origin", "main:solo"]);
    let (writer, oplog) = ours.writer();
    writer
        .pull_branch(
            None,
            "mine",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ours.git(&["rev-parse", "refs/heads/mine"]), main_tip);
    assert!(last_command(&oplog, " fetch ").ends_with("-- origin refs/heads/main"));
    // Changed on purpose (remotes design): no upstream, no pull.
    let fetches = oplog
        .list()
        .iter()
        .filter(|e| e.command.contains(" fetch "))
        .count();
    let err = writer
        .pull_branch(
            None,
            "solo",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(&err, "solo has no upstream. Set one from its menu.");
    assert_eq!(
        oplog
            .list()
            .iter()
            .filter(|e| e.command.contains(" fetch "))
            .count(),
        fetches
    );
    assert!(!ours.try_git(&["config", "branch.solo.remote"]));
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_is_refused_in_words_before_git_runs() {
    let (_remote, ours, _theirs, _) = feat_on_both();
    let head = ours.git(&["rev-parse", "HEAD"]);
    ours.git(&["update-ref", "refs/heads/-x", &head]);
    let (writer, oplog) = ours.writer();
    let never = CancelToken::new();

    let err = writer
        .pull_branch(None, "-x", PullMode::FfOnly, ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "The branch \"-x\" cannot be used here: its name starts with \"-\".",
    );
    for gone in ["gone", "", "a..b"] {
        let err = writer
            .pull_branch(None, gone, PullMode::FfOnly, ignore(), &never)
            .await
            .unwrap_err();
        assert_refused(
            &err,
            "There is no such branch now: it may have been renamed or deleted.",
        );
    }
    assert!(!ran(&oplog, " fetch "), "Git never fetched");
    assert_eq!(newest(&writer).title, "Pull a branch");
}

/// The current branch (named by its entry, or by a window that had not seen the switch to
/// it): the ordinary Pull, in the mode given (the upstream's remote fetched, then the
/// merge), never a move under the working tree.
#[tokio::test(flavor = "current_thread")]
async fn pull_of_the_current_branch_is_the_ordinary_pull() {
    let (_remote, ours, theirs, _) = feat_on_both();
    theirs.write("t.txt", b"t\n");
    let tip = theirs.commit("t");
    theirs.git(&["push", "-q", "origin", "main"]);
    let (writer, oplog) = ours.writer();
    let outcome = writer
        .pull_branch(
            None,
            "main",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, perseus_core::write::OpOutcome::Done);
    assert_eq!(ours.git(&["rev-parse", "HEAD"]), tip);
    assert!(ours.path().join("t.txt").exists());
    assert!(ran(&oplog, " fetch --prune --progress -- origin"));
    assert!(ran(&oplog, " merge --ff-only --no-edit --end-of-options "));
    assert!(!ran(&oplog, " update-ref "));
    let step = newest(&writer);
    assert_eq!(
        (step.kind, step.title.as_str()),
        (StepKind::Pull, "Pull main")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_with_no_remote_is_refused() {
    let local = TestRepo::new();
    local.commit("base");
    local.git(&["branch", "feat"]);
    let (writer, oplog) = local.writer();
    let err = writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(&err, "feat has no upstream. Set one from its menu.");
    assert!(!ran(&oplog, " fetch "));
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_checked_out_in_another_worktree_is_refused() {
    let (_remote, ours, theirs, _) = feat_on_both();
    branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let was = ours.git(&["rev-parse", "refs/heads/feat"]);
    let other = tempfile::tempdir().unwrap();
    let at = other.path().join("wt");
    ours.git(&["worktree", "add", "-q", at.to_str().unwrap(), "feat"]);
    let (writer, _) = ours.writer();
    let err = writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "feat is checked out in another worktree, so it is not moved from here. Pull it there.",
    );
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), was);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_on_a_detached_head_still_pulls_that_branch() {
    let (_remote, ours, theirs, _) = feat_on_both();
    let new = branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    ours.git(&["switch", "-q", "--detach"]);
    let (writer, _) = ours.writer();
    writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), new);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_already_up_to_date_succeeds_and_moves_nothing() {
    let (_remote, ours, _theirs, at) = feat_on_both();
    let (writer, oplog) = ours.writer();
    writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), at);
    assert!(!ran(&oplog, " update-ref "));
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_a_bare_main_repository_names_in_its_head_is_not_checked_out() {
    // A bare main repository has no worktree of its own: its HEAD naming `feat` checks
    // nothing out, so a linked worktree's tab may pull `feat`.
    let (_remote, ours, theirs, _) = feat_on_both();
    let new = branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let other = tempfile::tempdir().unwrap();
    let at = perseus_core::platform::canonical(other.path())
        .unwrap()
        .join("wt");
    ours.git(&["switch", "-q", "--detach"]);
    ours.git(&["worktree", "add", "-q", "--detach", at.to_str().unwrap()]);
    ours.git(&["config", "core.bare", "true"]);
    ours.git(&["symbolic-ref", "HEAD", "refs/heads/feat"]);
    let runner = perseus_core::write::GitRunner::new(
        perseus_core::platform::locate_git().unwrap(),
        perseus_core::write::EnvSource::fixed(ours.clean_env()),
        std::sync::Arc::new(OpLog::new(|_| {})),
        None,
        None,
    );
    let linked = perseus_core::write::RepoWriter::new(
        perseus_core::Repo::open_isolated(&at).unwrap(),
        std::sync::Arc::new(runner),
        2,
    );
    linked
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(ours.git(&["rev-parse", "refs/heads/feat"]), new);
    // Its worktree list has no main worktree either.
    let gix = gix::open(&at).unwrap();
    let listed = perseus_core::read::worktrees::list(&gix);
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].is_main);
}

// ---- symbolic branches, an unborn branch, a choice made in the turn, one handle ----

const SYMBOLIC: &str = "The branch \"alias\" is a link to another branch (a symbolic reference), so it is not pushed or pulled from here.";

/// `refs/heads/alias` is a symbolic reference to the checked-out `main`: a pull or push of
/// it is refused in words, and `main` never moves under the working tree.
#[tokio::test(flavor = "current_thread")]
async fn a_symbolic_branch_is_refused_and_the_branch_it_names_never_moves() {
    let (_remote, ours, theirs, _) = feat_on_both();
    theirs.write("t.txt", b"t\n");
    theirs.commit("t");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/main"]);
    ours.git(&["config", "branch.alias.remote", "origin"]);
    ours.git(&["config", "branch.alias.merge", "refs/heads/main"]);
    let before = here(&ours);
    let (writer, oplog) = ours.writer();
    let never = CancelToken::new();
    let err = writer
        .pull_branch(None, "alias", PullMode::FfOnly, ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, SYMBOLIC);
    let err = writer
        .push(None, Some("alias"), None, None, ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, SYMBOLIC);
    let err = writer
        .push_target(Some("alias"), None, &never)
        .await
        .unwrap_err();
    assert_refused(&err, SYMBOLIC);
    assert_eq!(here(&ours), before, "main did not move");
    assert!(!ran(&oplog, " fetch "));
    assert!(!ran(&oplog, " push "));
    assert!(!ran(&oplog, " update-ref "));
}

/// HEAD on `alias`, a symbolic reference to `main`: the toolbar's Push of the current
/// branch is refused as a push of `alias` by name is.
#[tokio::test(flavor = "current_thread")]
async fn the_current_branch_when_symbolic_is_refused_as_a_named_one() {
    let (_remote, ours, _theirs, _) = feat_on_both();
    ours.git(&["symbolic-ref", "refs/heads/alias", "refs/heads/main"]);
    ours.git(&["symbolic-ref", "HEAD", "refs/heads/alias"]);
    let (writer, oplog) = ours.writer();
    let never = CancelToken::new();
    let err = writer
        .push(None, None, None, None, ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, SYMBOLIC);
    let err = writer.push_target(None, None, &never).await.unwrap_err();
    assert_refused(&err, SYMBOLIC);
    assert!(!ran(&oplog, " push "));
}

/// The pull's move and its undo never follow a symbolic reference: both run `update-ref
/// --no-deref`, and the undo is refused once the branch has become a link.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_pull_and_its_undo_never_follow_a_symbolic_reference() {
    let (_remote, ours, theirs, _) = feat_on_both();
    let new = branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let (writer, oplog) = ours.writer();
    writer
        .pull_branch(
            None,
            "feat",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert!(
        last_command(&oplog, " update-ref ").contains(" update-ref --no-deref -m "),
        "{}",
        last_command(&oplog, " update-ref ")
    );
    // `feat` becomes a link to `main`, which is at the commit the pull left `feat` at.
    ours.git(&["reset", "-q", "--hard", &new]);
    ours.git(&["symbolic-ref", "refs/heads/feat", "refs/heads/main"]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("feat is now a link to another branch (a symbolic reference); it is not moved back."),
        "{plan:?}"
    );
    assert_eq!(ours.git(&["rev-parse", "refs/heads/main"]), new);
}

#[tokio::test(flavor = "current_thread")]
async fn push_of_the_unborn_current_branch_named_is_refused() {
    let remote = TestRepo::new_bare();
    let local = TestRepo::new();
    local.git(&["remote", "add", "origin", &remote.url()]);
    let (writer, oplog) = local.writer();
    let err = writer
        .push(
            None,
            Some("main"),
            None,
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "The branch \"main\" has no commits yet, so there is nothing to push.",
    );
    assert!(!ran(&oplog, " push "));
}

/// The choice "is NAME the checked-out branch" is made inside the write turn: a switch
/// while the pull waits for its turn never makes it pull another branch.
#[tokio::test(flavor = "current_thread")]
async fn a_switch_while_the_pull_waits_its_turn_never_pulls_another_branch() {
    let (_remote, ours, theirs, at) = feat_on_both();
    theirs.write("t.txt", b"t\n");
    theirs.commit("t");
    theirs.git(&["push", "-q", "origin", "main"]);
    branch_with_commit_on(&theirs, "feat");
    theirs.git(&["push", "-q", "origin", "feat"]);
    let main_was = ours.git(&["rev-parse", "main"]);
    let (writer, oplog) = ours.writer();
    let wait = std::time::Duration::from_millis(100);
    let never = CancelToken::new();

    // Asked for main while main is checked out; then feat is checked out before its turn.
    let held = writer.turn().await.unwrap();
    let pull = writer.pull_branch(None, "main", PullMode::FfOnly, ignore(), &never);
    tokio::pin!(pull);
    assert!(
        tokio::time::timeout(wait, &mut pull).await.is_err(),
        "waits for its turn"
    );
    ours.git(&["switch", "-q", "feat"]);
    drop(held);
    let err = pull.await.unwrap_err();
    assert_refused(
        &err,
        "main is no longer the current branch, so it was not pulled. Pull again.",
    );
    assert_eq!(ours.git(&["rev-parse", "feat"]), at, "feat was not pulled");
    assert_eq!(ours.git(&["rev-parse", "main"]), main_was);
    assert!(!ran(&oplog, " pull "));

    // Asked for main while feat is checked out; then main is checked out before its turn.
    let held = writer.turn().await.unwrap();
    let pull = writer.pull_branch(None, "main", PullMode::FfOnly, ignore(), &never);
    tokio::pin!(pull);
    assert!(
        tokio::time::timeout(wait, &mut pull).await.is_err(),
        "waits for its turn"
    );
    ours.git(&["switch", "-q", "main"]);
    drop(held);
    let err = pull.await.unwrap_err();
    assert_refused(
        &err,
        "main became the current branch while the pull waited its turn. Pull again.",
    );
    assert_eq!(ours.git(&["rev-parse", "main"]), main_was);
    assert!(!ran(&oplog, " update-ref "));
}

/// A push's choice of branch and destination reads the repository through one
/// handle, in the confirmation's read and in the push itself.
#[tokio::test]
async fn a_push_and_its_target_each_open_one_handle() {
    use perseus_core::write::history_ops::check_opens;
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.write("b.txt", b"b\n");
    local.commit("b");
    let (writer, _) = local.writer();
    let git_dir = local.path().join(".git");
    let before = check_opens(&git_dir);
    let target = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "main")
    );
    assert_eq!(check_opens(&git_dir) - before, 1, "the target's read");
    let before = check_opens(&git_dir);
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(check_opens(&git_dir) - before, 1, "the push's read");
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/main"]),
        local.git(&["rev-parse", "HEAD"])
    );
}

//! The writer's history methods on real repositories: merge (fast-forward or not), rebase,
//! cherry-pick (one commit or a run), revert and reset. Among what they pin: conflicts,
//! hooks that stop an operation, the refusals (an unknown name, an id that is not a full
//! commit id, an operation already in progress), and a write queue still usable after a
//! method fails.

use crate::common::TestRepo;
use perseus_core::read::status::OpKind;
use perseus_core::write::{FastForward, OpOutcome, ResetMode};
use perseus_core::{ErrorKind, HeadState};

fn read(repo: &TestRepo, rel: &str) -> String {
    std::fs::read_to_string(repo.path().join(rel)).unwrap()
}

fn head_oid(repo: &TestRepo) -> String {
    repo.git(&["rev-parse", "HEAD"])
}

/// `main` with `a.txt` = "base", then branch `other` changing `a.txt` to "other", and
/// `main` changing it to "main": merging either way conflicts.
fn diverged_with_conflict() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", b"other\n");
    repo.commit("other change");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"main\n");
    repo.commit("main change");
    repo
}

#[tokio::test(flavor = "current_thread")]
async fn merge_fast_forwards_when_possible() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("b.txt", b"b\n");
    let feature = repo.commit("feature");
    repo.git(&["switch", "-q", "main"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .merge("feature", FastForward::WhenPossible)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert_eq!(head_oid(&repo), feature);
    assert_eq!(
        repo.repo().head().unwrap(),
        HeadState::Branch("main".into())
    );
}

/// `main` at `base`, and branch `feature` one commit ahead of it: a merge of `feature`
/// could fast-forward. Returns `base` and `feature`'s commit.
fn branch_ahead() -> (TestRepo, String, String) {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("b.txt", b"b\n");
    let feature = repo.commit("feature");
    repo.git(&["switch", "-q", "main"]);
    (repo, base, feature)
}

#[tokio::test(flavor = "current_thread")]
async fn merge_never_fast_forwarding_makes_a_merge_commit_of_a_branch_ahead() {
    // `merge.ff = only` in the repository's configuration does not change it either.
    for config in [None, Some("only")] {
        let (repo, base, feature) = branch_ahead();
        if let Some(value) = config {
            repo.git(&["config", "merge.ff", value]);
        }
        let (writer, _) = repo.writer();
        assert_eq!(
            writer.merge("feature", FastForward::Never).await.unwrap(),
            OpOutcome::Done,
            "{config:?}"
        );
        assert_eq!(
            repo.git(&["rev-parse", "HEAD^1", "HEAD^2"]),
            format!("{base}\n{feature}"),
            "{config:?}"
        );
        assert_eq!(
            repo.git(&["log", "-1", "--format=%s"]),
            "Merge branch 'feature'",
            "{config:?}"
        );
        assert_eq!(
            repo.repo().head().unwrap(),
            HeadState::Branch("main".into())
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn merge_fast_forwarding_when_possible_ignores_merge_ff_false() {
    let (repo, _, feature) = branch_ahead();
    repo.git(&["config", "merge.ff", "false"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .merge("feature", FastForward::WhenPossible)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert_eq!(head_oid(&repo), feature);
}

#[tokio::test(flavor = "current_thread")]
async fn merge_of_something_already_merged_or_conflicting_is_the_same_either_way() {
    for ff in [FastForward::Never, FastForward::WhenPossible] {
        let repo = TestRepo::new();
        repo.write("a.txt", b"base\n");
        repo.commit("base");
        repo.git(&["branch", "old"]);
        repo.write("a.txt", b"newer\n");
        let main = repo.commit("newer");
        let (writer, _) = repo.writer();
        assert_eq!(writer.merge("old", ff).await.unwrap(), OpOutcome::Done);
        assert_eq!(head_oid(&repo), main, "{ff:?}");
        assert_eq!(repo.git(&["rev-list", "--count", "HEAD"]), "2", "{ff:?}");

        let repo = diverged_with_conflict();
        let (writer, _) = repo.writer();
        assert_eq!(
            writer.merge("other", ff).await.unwrap(),
            OpOutcome::Conflicts,
            "{ff:?}"
        );
        let status = crate::common::status(&repo.repo()).unwrap();
        assert_eq!(status.in_progress, Some(OpKind::Merge), "{ff:?}");
        assert_eq!(status.conflicted, vec!["a.txt".to_string()], "{ff:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn merge_of_diverged_histories_makes_a_merge_commit() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("b.txt", b"b\n");
    let feature = repo.commit("feature");
    repo.git(&["switch", "-q", "main"]);
    repo.write("c.txt", b"c\n");
    let main = repo.commit("main");
    repo.hook("post-merge", "#!/bin/sh\necho ran > .git/post-merge-ran\n");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("feature", FastForward::Never).await.unwrap(),
        OpOutcome::Done
    );
    assert_eq!(
        repo.git(&["rev-parse", "HEAD^1", "HEAD^2"]),
        format!("{main}\n{feature}")
    );
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]),
        "Merge branch 'feature'"
    );
    assert!(repo.path().join(".git/post-merge-ran").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn merge_of_something_already_merged_is_done_and_changes_nothing() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["branch", "old"]);
    repo.write("a.txt", b"newer\n");
    let main = repo.commit("newer");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("old", FastForward::Never).await.unwrap(),
        OpOutcome::Done
    );
    assert_eq!(head_oid(&repo), main);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[tokio::test(flavor = "current_thread")]
async fn merge_with_conflict_returns_conflicts() {
    let repo = diverged_with_conflict();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Conflicts
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::Merge));
    assert_eq!(status.conflicted, vec!["a.txt".to_string()]);
}

#[tokio::test(flavor = "current_thread")]
async fn operations_refuse_to_start_while_another_is_in_progress() {
    let repo = diverged_with_conflict();
    let other = repo.git(&["rev-parse", "other"]);
    let base = repo.git(&["rev-parse", "main~1"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Conflicts
    );
    let merge_head = read(&repo, ".git/MERGE_HEAD");
    let worktree = read(&repo, "a.txt");
    let head = head_oid(&repo);

    let errors = [
        writer.merge("other", FastForward::Never).await.unwrap_err(),
        writer.rebase("other").await.unwrap_err(),
        writer.cherry_pick(&other).await.unwrap_err(),
        writer.revert(&base).await.unwrap_err(),
    ];
    for err in errors {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(
            err.message.contains("merge is in progress"),
            "{}",
            err.message
        );
    }
    assert_eq!(read(&repo, ".git/MERGE_HEAD"), merge_head);
    assert_eq!(read(&repo, "a.txt"), worktree);
    assert_eq!(head_oid(&repo), head);

    // A hard reset is how the person gets out; the queue is still usable.
    writer.reset(&head, ResetMode::Hard).await.unwrap();
    assert_eq!(
        crate::common::status(&repo.repo()).unwrap().in_progress,
        None
    );
}

#[tokio::test(flavor = "current_thread")]
async fn merge_of_an_unknown_name_fails_before_git_runs() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    let (writer, oplog) = repo.writer();
    for rev in ["nope", "--abort", "-s", "HEAD~1", ""] {
        let err = writer.merge(rev, FastForward::Never).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{rev:?}");
        assert!(
            err.message.contains("no branch, tag or commit"),
            "{}",
            err.message
        );
    }
    assert!(oplog.list().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn rebase_replays_the_branch_onto_another() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("t.txt", b"t\n");
    repo.commit("topic work");
    repo.git(&["switch", "-q", "main"]);
    repo.write("m.txt", b"m\n");
    let main = repo.commit("main work");
    repo.git(&["switch", "-q", "topic"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("main").await.unwrap(), OpOutcome::Done);
    assert_eq!(repo.git(&["rev-parse", "HEAD~1"]), main);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "topic work");
    assert_eq!(
        repo.repo().head().unwrap(),
        HeadState::Branch("topic".into())
    );
}

#[tokio::test(flavor = "current_thread")]
async fn rebase_with_conflict_returns_conflicts() {
    let repo = diverged_with_conflict();
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::Rebase));
    assert_eq!(status.conflicted, vec!["a.txt".to_string()]);
}

/// As Git without `--rebase-merges`: a merge commit on the rebased branch is not kept;
/// the commits it brought in are replayed one by one.
#[tokio::test(flavor = "current_thread")]
async fn rebase_of_a_branch_with_a_merge_commit_makes_it_linear() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "topic"]);
    repo.write("t.txt", b"t\n");
    repo.commit("topic work");
    repo.git(&["switch", "-q", "-c", "side", "main"]);
    repo.write("s.txt", b"s\n");
    repo.commit("side work");
    repo.git(&["switch", "-q", "topic"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "side"]);
    repo.git(&["switch", "-q", "main"]);
    repo.write("m.txt", b"m\n");
    let main = repo.commit("main work");
    repo.git(&["switch", "-q", "topic"]);
    let (writer, _) = repo.writer();

    assert_eq!(writer.rebase("main").await.unwrap(), OpOutcome::Done);
    assert_eq!(repo.git(&["rev-list", "--merges", "main..HEAD"]), "");
    assert_eq!(repo.git(&["rev-list", "--count", "main..HEAD"]), "2");
    assert_eq!(repo.git(&["merge-base", "main", "HEAD"]), main);
    for file in ["t.txt", "s.txt", "m.txt"] {
        assert!(repo.path().join(file).exists(), "{file}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn failing_pre_rebase_hook_stops_the_rebase_and_reaches_the_detail() {
    let repo = diverged_with_conflict();
    repo.hook("pre-rebase", "#!/bin/sh\necho not today >&2\nexit 1\n");
    let head = head_oid(&repo);
    let (writer, _) = repo.writer();
    let err = writer.rebase("other").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.detail.as_deref().unwrap_or("").contains("not today"),
        "{err:?}"
    );
    assert_eq!(head_oid(&repo), head);
    assert_eq!(
        crate::common::status(&repo.repo()).unwrap().in_progress,
        None
    );
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_applies_a_commit() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("b.txt", b"b\n");
    let pick = repo.commit("add b");
    repo.git(&["switch", "-q", "main"]);
    let main = head_oid(&repo);
    let (writer, _) = repo.writer();
    assert_eq!(writer.cherry_pick(&pick).await.unwrap(), OpOutcome::Done);
    assert_eq!(repo.git(&["rev-parse", "HEAD~1"]), main);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "add b");
    assert_eq!(read(&repo, "b.txt"), "b\n");
}

#[tokio::test(flavor = "current_thread")]
async fn revert_undoes_a_commit() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.write("a.txt", b"changed\n");
    let change = repo.commit("change");
    let (writer, _) = repo.writer();
    assert_eq!(writer.revert(&change).await.unwrap(), OpOutcome::Done);
    assert_eq!(read(&repo, "a.txt"), "base\n");
    assert_eq!(repo.git(&["rev-parse", "HEAD~1"]), change);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Revert \"change\"");
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_and_revert_with_conflict_return_conflicts() {
    let repo = diverged_with_conflict();
    let other = repo.git(&["rev-parse", "other"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.cherry_pick(&other).await.unwrap(),
        OpOutcome::Conflicts
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::CherryPick));
    assert_eq!(status.conflicted, vec!["a.txt".to_string()]);
    repo.git(&["cherry-pick", "--abort"]);

    // Reverting "main change" conflicts with the later change to the same line.
    repo.write("a.txt", b"main again\n");
    repo.commit("main again");
    let change = repo.git(&["rev-parse", "main~1"]);
    assert_eq!(writer.revert(&change).await.unwrap(), OpOutcome::Conflicts);
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::Revert));
    assert_eq!(status.conflicted, vec!["a.txt".to_string()]);
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_and_revert_of_a_merge_commit_are_refused() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "side"]);
    repo.write("s.txt", b"s\n");
    repo.commit("side");
    repo.git(&["switch", "-q", "main"]);
    repo.write("m.txt", b"m\n");
    repo.commit("main");
    repo.git(&["merge", "-q", "--no-edit", "side"]);
    let merge = head_oid(&repo);
    repo.git(&["switch", "-q", "-c", "elsewhere", "main~1"]);
    let before = head_oid(&repo);
    let (writer, oplog) = repo.writer();

    for err in [
        writer.cherry_pick(&merge).await.unwrap_err(),
        writer.revert(&merge).await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(err.message.contains("merge commit"), "{}", err.message);
    }
    assert!(oplog.list().is_empty());
    assert_eq!(head_oid(&repo), before);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_revert_and_reset_take_only_full_commit_ids() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    let (writer, oplog) = repo.writer();
    for bad in [&base[..12], "main", "HEAD", "--hard", ""] {
        assert_eq!(
            writer.cherry_pick(bad).await.unwrap_err().kind,
            ErrorKind::Internal
        );
        assert_eq!(
            writer.revert(bad).await.unwrap_err().kind,
            ErrorKind::Internal
        );
        let err = writer.reset(bad, ResetMode::Hard).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
    }
    assert!(oplog.list().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn reset_hard_discards_and_soft_keeps_index() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    repo.write("a.txt", b"second\n");
    let second = repo.commit("second");
    let (writer, _) = repo.writer();

    writer.reset(&base, ResetMode::Soft).await.unwrap();
    assert_eq!(head_oid(&repo), base);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");
    assert_eq!(read(&repo, "a.txt"), "second\n");

    writer.reset(&second, ResetMode::Hard).await.unwrap();
    repo.write("a.txt", b"uncommitted\n");
    repo.git(&["add", "a.txt"]);
    writer.reset(&base, ResetMode::Hard).await.unwrap();
    assert_eq!(head_oid(&repo), base);
    assert_eq!(read(&repo, "a.txt"), "base\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[tokio::test(flavor = "current_thread")]
async fn reset_mixed_unstages_and_keeps_the_working_tree() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    repo.write("a.txt", b"second\n");
    repo.commit("second");
    // A file named like the target commit cannot turn the commit into a path.
    repo.write(&base, b"decoy\n");
    let (writer, _) = repo.writer();
    writer.reset(&base, ResetMode::Mixed).await.unwrap();
    assert_eq!(head_oid(&repo), base);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    assert_eq!(repo.git(&["diff", "--name-only"]), "a.txt");
    assert_eq!(read(&repo, "a.txt"), "second\n");
}

#[tokio::test(flavor = "current_thread")]
async fn failing_pre_merge_commit_hook_is_an_error_and_the_merge_stays_in_progress() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "feature"]);
    repo.write("b.txt", b"b\n");
    repo.commit("feature");
    repo.git(&["switch", "-q", "main"]);
    repo.write("c.txt", b"c\n");
    let main = repo.commit("main");
    repo.hook(
        "pre-merge-commit",
        "#!/bin/sh\necho merge hook refuses >&2\nexit 1\n",
    );
    let (writer, _) = repo.writer();
    let err = writer
        .merge("feature", FastForward::Never)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("merge is still in progress"),
        "{}",
        err.message
    );
    assert!(
        err.detail
            .as_deref()
            .unwrap_or("")
            .contains("merge hook refuses"),
        "{err:?}"
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::Merge));
    assert!(status.conflicted.is_empty());
    assert_eq!(head_oid(&repo), main);
}

#[tokio::test(flavor = "current_thread")]
async fn empty_cherry_pick_is_an_error_and_stays_in_progress() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("b.txt", b"b\n");
    let pick = repo.commit("add b");
    repo.git(&["switch", "-q", "main"]);
    repo.write("b.txt", b"b\n");
    let main = repo.commit("add b too");
    let (writer, _) = repo.writer();
    let err = writer.cherry_pick(&pick).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("cherry-pick is still in progress"),
        "{}",
        err.message
    );
    assert!(
        err.detail.as_deref().unwrap_or("").contains("empty"),
        "{err:?}"
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::CherryPick));
    assert_eq!(head_oid(&repo), main);
}

#[tokio::test(flavor = "current_thread")]
async fn two_merges_issued_together_stop_once_and_refuse_once() {
    let repo = diverged_with_conflict();
    let (writer, _) = repo.writer();
    let (a, b) = tokio::join!(
        writer.merge("other", FastForward::Never),
        writer.merge("other", FastForward::Never)
    );
    let results = [a, b];
    let conflicts = results
        .iter()
        .filter(|r| matches!(r, Ok(OpOutcome::Conflicts)))
        .count();
    assert_eq!(conflicts, 1, "{results:?}");
    let err = results.into_iter().find_map(Result::err).unwrap();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("merge is in progress"),
        "{}",
        err.message
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_queue_is_usable_after_a_method_fails_while_holding_its_turn() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["branch", "old"]);
    let (writer, _) = repo.writer();
    assert!(writer.merge("nope", FastForward::Never).await.is_err());
    assert!(writer.branch_create("a..b", "main", false).await.is_err());
    assert_eq!(
        writer.merge("old", FastForward::Never).await.unwrap(),
        OpOutcome::Done
    );
    writer.branch_create("fine", "main", false).await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn history_methods_in_a_repository_without_commits_fail_clearly() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"new\n");
    let (writer, oplog) = repo.writer();
    let missing = "1".repeat(40);
    for err in [
        writer.merge("main", FastForward::Never).await.unwrap_err(),
        writer.merge("HEAD", FastForward::Never).await.unwrap_err(),
        writer.rebase("main").await.unwrap_err(),
        writer.cherry_pick(&missing).await.unwrap_err(),
        writer.revert(&missing).await.unwrap_err(),
        writer.reset(&missing, ResetMode::Hard).await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(
            err.message.contains("no branch, tag or commit") || err.message.contains("no commit"),
            "{}",
            err.message
        );
    }
    assert!(oplog.list().is_empty());
    assert_eq!(
        repo.repo().head().unwrap(),
        HeadState::Unborn("main".into())
    );
    assert!(repo.path().join("a.txt").exists());
}

/// `main` with `a.txt` = "base", then `topic` with `t1`, `t2` and `t3`, each adding its own
/// file (`f1.txt`, `f2.txt`, `f3.txt`). When `main_f2` is given, `main` then adds `f2.txt`
/// with it: `b"t2\n"` holds `t2`'s change already, anything else conflicts with it. `main`
/// checked out; the ids are returned newest first, as the graph shows them.
fn topic_of_three(main_f2: Option<&[u8]>) -> (TestRepo, [String; 3]) {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "topic"]);
    let mut ids = Vec::new();
    for n in 1..=3 {
        repo.write(&format!("f{n}.txt"), format!("t{n}\n").as_bytes());
        ids.push(repo.commit(&format!("t{n}")));
    }
    repo.git(&["switch", "-q", "main"]);
    if let Some(content) = main_f2 {
        repo.write("f2.txt", content);
        repo.commit("main f2");
    }
    let [t1, t2, t3] = ids.try_into().unwrap();
    (repo, [t3, t2, t1])
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_run_applies_the_commits_oldest_first() {
    let (repo, run) = topic_of_three(None);
    let main = head_oid(&repo);
    let (writer, _) = repo.writer();
    assert_eq!(writer.cherry_pick_run(&run).await.unwrap(), OpOutcome::Done);
    assert_eq!(repo.git(&["log", "--format=%s", "-3"]), "t3\nt2\nt1");
    assert_eq!(repo.git(&["rev-parse", "HEAD~3"]), main);
    assert_eq!(read(&repo, "f3.txt"), "t3\n");
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, None);
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_run_takes_two_to_200_full_ids_of_commits_once_each() {
    let (repo, [_, t2, t1]) = topic_of_three(None);
    repo.git(&["switch", "-q", "-c", "side", "topic~1"]);
    repo.write("s.txt", b"s\n");
    repo.commit("side");
    repo.git(&["merge", "-q", "--no-edit", "topic"]);
    let merge = head_oid(&repo);
    repo.git(&["switch", "-q", "main"]);
    let before = head_oid(&repo);
    let (writer, _) = repo.writer();

    let many: Vec<String> = (1..=201).map(|n| format!("{n:040x}")).collect();
    let no_commit = format!("{:040x}", 7);
    let cases: Vec<Vec<String>> = vec![
        vec![t1.clone()],
        many,
        vec![t2.clone(), t2.clone()],
        vec![t2[..12].to_string(), t1.clone()],
        vec!["--abort".into(), t1.clone()],
        vec![merge.clone(), t1.clone()],
        vec![no_commit, t1.clone()],
    ];
    for ids in &cases {
        let err = writer.cherry_pick_run(ids).await.unwrap_err();
        assert_eq!(head_oid(&repo), before, "{ids:?}: {err:?}");
        let status = crate::common::status(&repo.repo()).unwrap();
        assert_eq!(status.in_progress, None, "{ids:?}: {err:?}");
    }
    let over = writer.cherry_pick_run(&cases[1]).await.unwrap_err();
    assert_eq!(over.message, "A selection holds at most 200 commits.");
    let of_merge = writer.cherry_pick_run(&cases[5]).await.unwrap_err();
    let of_one = writer.cherry_pick(&merge).await.unwrap_err();
    assert_eq!(of_merge.kind, ErrorKind::GitFailed);
    assert_eq!(of_merge.message, of_one.message);
}

#[tokio::test(flavor = "current_thread")]
async fn cherry_pick_run_that_conflicts_stops_and_continue_finishes_the_rest() {
    let (repo, run) = topic_of_three(Some(b"main\n"));
    let main = head_oid(&repo);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.cherry_pick_run(&run).await.unwrap(),
        OpOutcome::Conflicts
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::CherryPick));
    assert_eq!(status.conflicted, vec!["f2.txt".to_string()]);

    repo.write("f2.txt", b"resolved\n");
    writer.conflict_mark_resolved("f2.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(repo.git(&["log", "--format=%s", "-3"]), "t3\nt2\nt1");
    assert_eq!(repo.git(&["rev-parse", "HEAD~3"]), main);
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, None);
}

#[tokio::test(flavor = "current_thread")]
async fn a_commit_already_on_the_branch_stops_the_run_and_skip_goes_on() {
    let (repo, run) = topic_of_three(Some(b"t2\n"));
    let main = head_oid(&repo);
    let (writer, _) = repo.writer();
    let err = writer.cherry_pick_run(&run).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message
            .ends_with("The cherry-pick is still in progress: continue or abort it."),
        "{}",
        err.message
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::CherryPick));

    assert_eq!(writer.op_skip(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        repo.git(&["log", "--format=%s", &format!("{main}..main")]),
        "t3\nt1"
    );
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, None);
}

/// A run's commits are checked through one repository handle, not one per commit;
/// an unstage takes HEAD from its step's record, read moments before in the same turn.
#[tokio::test(flavor = "current_thread")]
async fn a_run_opens_one_handle_for_its_checks_and_an_unstage_none() {
    use perseus_core::write::history_ops::check_opens;
    let (repo, run) = topic_of_three(None);
    let (writer, _) = repo.writer();
    let git_dir = repo.path().join(".git");
    let before = check_opens(&git_dir);
    assert_eq!(writer.cherry_pick_run(&run).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        check_opens(&git_dir) - before,
        1,
        "one handle for three commits"
    );

    repo.write("u.txt", b"u\n");
    repo.git(&["add", "u.txt"]);
    let before = check_opens(&git_dir);
    writer.unstage(&["u.txt".to_string()]).await.unwrap();
    assert_eq!(check_opens(&git_dir) - before, 0, "HEAD from the record");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
}

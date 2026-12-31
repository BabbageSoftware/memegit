//! Every write variant's preview template against the command the core really runs: each
//! operation runs on a real repository and its logged command must be an instance of the
//! template. A new public write method without a template fails here too.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Weak};

use crate::common::{TestRepo, undo_newest};
use perseus_core::ErrorKind;
use perseus_core::oplog::OpLog;
use perseus_core::read::diff::{self, DiffBody, FileDiff, LineKind, WorktreeSide};
use perseus_core::read::rebase_list::{RebaseFrom, rebase_list};
use perseus_core::read::status::OpKind;
use perseus_core::write::flow_ops::FlowSettings;
use perseus_core::write::patch::LineSelection;
use perseus_core::write::preview::{NO_PREVIEW, OPERATIONS, PreviewKey, matches};
use perseus_core::write::progress::Progress;
use perseus_core::write::pull_ops::PrFetch;
use perseus_core::write::rebase_interactive::{RebaseAction, RebaseLine, RebasePlan};
use perseus_core::write::remote_ops::{self, PullMode, PushTo};
use perseus_core::write::runner::split_display;
use perseus_core::write::{CancelToken, ConflictSide, FastForward, OpOutcome, ResetMode};

/// Every key the tests below assert.
const TESTED: &[PreviewKey] = &[
    // remote_operations_run_their_templates
    PreviewKey::Fetch,
    PreviewKey::Push,
    PreviewKey::PushSetUpstream,
    PreviewKey::PushForce,
    PreviewKey::PushForceSetUpstream,
    PreviewKey::Clone,
    // check_out_cloned_runs_its_template
    PreviewKey::CloneCheckout,
    // upstream_operations_run_their_templates
    PreviewKey::MergeFastForwardOnly,
    PreviewKey::UpstreamSet,
    PreviewKey::UpstreamConfig,
    PreviewKey::UpstreamUnset,
    PreviewKey::UndoConfigUnset,
    PreviewKey::DeleteRemoteBranch,
    // branch_operations_run_their_templates
    PreviewKey::BranchCreate,
    PreviewKey::BranchCreateSwitch,
    PreviewKey::BranchCreateNoTrack,
    PreviewKey::BranchCreateSwitchNoTrack,
    PreviewKey::SwitchLocal,
    PreviewKey::SwitchTrack,
    PreviewKey::CheckoutDetached,
    PreviewKey::BranchRename,
    PreviewKey::BranchDelete,
    PreviewKey::BranchDeleteForce,
    // history_operations_run_their_templates
    PreviewKey::Merge,
    PreviewKey::MergeFastForward,
    PreviewKey::Rebase,
    PreviewKey::RebaseInteractive,
    PreviewKey::RebaseInteractiveRoot,
    PreviewKey::CherryPick,
    PreviewKey::CherryPickRun,
    PreviewKey::Revert,
    PreviewKey::ResetSoft,
    PreviewKey::ResetMixed,
    PreviewKey::ResetHard,
    // stash_operations_run_their_templates
    PreviewKey::StashSave,
    PreviewKey::StashSaveMessage,
    PreviewKey::StashApply,
    PreviewKey::StashPop,
    PreviewKey::StashDrop,
    // commit_and_amend_run_their_templates
    PreviewKey::Commit,
    PreviewKey::CommitAmend,
    // index_operations_run_their_templates
    PreviewKey::Stage,
    PreviewKey::Unstage,
    PreviewKey::UnstageUnborn,
    PreviewKey::StageLines,
    PreviewKey::UnstageLines,
    PreviewKey::DiscardTracked,
    PreviewKey::DiscardFiles,
    PreviewKey::DiscardFolders,
    // finishing_operations_run_their_templates_for_each_kind
    PreviewKey::MergeContinue,
    PreviewKey::RebaseContinue,
    // the_amend_continue_runs_first_at_a_refused_stop_has_its_template
    PreviewKey::RebaseContinueAmend,
    PreviewKey::CherryPickContinue,
    PreviewKey::RevertContinue,
    PreviewKey::RebaseSkip,
    PreviewKey::CherryPickSkip,
    PreviewKey::RevertSkip,
    PreviewKey::MergeAbort,
    PreviewKey::RebaseAbort,
    PreviewKey::CherryPickAbort,
    PreviewKey::RevertAbort,
    // conflict_resolution_runs_its_templates
    PreviewKey::TakeOurs,
    PreviewKey::TakeTheirs,
    PreviewKey::TakeDeletion,
    PreviewKey::MarkResolved,
    // merge_tool.rs, with its fake tools: a_tool_that_resolves_…, a_backup_is_kept_…
    PreviewKey::MergeTool,
    PreviewKey::MergeToolNoBackup,
    // undo_operations_run_their_templates
    PreviewKey::UndoMoveBranch,
    PreviewKey::UndoMoveDetached,
    PreviewKey::UndoDeleteFirstCommit,
    PreviewKey::UndoResetKeep,
    PreviewKey::UndoSwitch,
    PreviewKey::UndoSwitchDetach,
    PreviewKey::UndoConfigAdd,
    PreviewKey::UndoStashPop,
    PreviewKey::UndoStashStore,
    PreviewKey::UndoRemoteRemove,
    // remote_add_runs_its_template
    PreviewKey::RemoteAdd,
    // active_remote_operations_run_their_templates
    PreviewKey::RemoteSetActive,
    PreviewKey::UndoActiveRemoteUnset,
    // worktree_operations_run_their_templates
    PreviewKey::WorktreeAdd,
    PreviewKey::WorktreeAddCreate,
    PreviewKey::WorktreeRemove,
    PreviewKey::WorktreeRemoveForce,
    PreviewKey::UndoWorktreeAddDetach,
    // pull_branch_runs_its_templates
    PreviewKey::PullBranchFetch,
    PreviewKey::PullBranchMove,
    // remote_management_runs_its_templates
    PreviewKey::RemoteRename,
    PreviewKey::RemoteSetAddress,
    PreviewKey::RemoteRemove,
    PreviewKey::UndoRemoteConfigAdd,
    PreviewKey::UndoRefsCreate,
    PreviewKey::UndoSymbolicRef,
    // flow_operations_run_their_templates
    PreviewKey::FlowConfig,
    // tag_operations_run_their_templates
    PreviewKey::TagCreate,
    PreviewKey::PushTag,
    PreviewKey::UndoTagDelete,
    // pull_request_fetches_run_their_templates
    PreviewKey::PrFetchHead,
];

thread_local! {
    /// Per operation log (by address), the newest `seq` an earlier `assert_logged` saw. The
    /// `Weak` keeps the address from being reused by a later log while it is held.
    static ASSERTED: RefCell<HashMap<usize, (Weak<OpLog>, u64)>> = RefCell::new(HashMap::new());
}

/// Panics, listing the commands it looked at, unless some entry of `oplog` logged since
/// the previous `assert_logged` on it is an instance of `key`'s template. Stricter than
/// `matches`: only `<paths>` and `<commits>` may stand for more than one argument, so one
/// placeholder cannot swallow the extra words of another variant (`--track`).
fn assert_logged(oplog: &Arc<OpLog>, key: PreviewKey) {
    let address = Arc::as_ptr(oplog) as usize;
    let after = ASSERTED.with(|a| a.borrow().get(&address).map_or(0, |(_, seq)| *seq));
    let entries = oplog.list();
    let commands: Vec<String> = entries
        .iter()
        .filter(|e| e.seq > after)
        .map(|e| e.command.clone())
        .collect();
    let newest = entries.iter().map(|e| e.seq).max().unwrap_or(after);
    ASSERTED.with(|a| {
        a.borrow_mut()
            .insert(address, (Arc::downgrade(oplog), newest))
    });
    assert!(
        commands.iter().any(|c| strictly_matches(key.template(), c)),
        "{key:?}: no command logged since the previous step matches {:?}. Logged since:\n{}",
        key.template(),
        commands.join("\n")
    );
}

/// `matches`, and every placeholder but `<paths>` and `<commits>` stands for exactly one
/// argument.
fn strictly_matches(template: &str, command: &str) -> bool {
    let Some(args) = split_display(command) else {
        return false;
    };
    matches(template, command)
        && (template.contains("<paths>")
            || template.contains("<commits>")
            || template.split(' ').count() == args.len() + 1)
}

#[tokio::test(flavor = "current_thread")]
async fn assert_logged_looks_only_at_entries_since_the_previous_step() {
    // A switch that creates a tracking branch is not an instance of BranchCreateSwitch,
    // though `matches` lets `<name>` take `b --track`.
    let track = "git switch --create b --track --end-of-options origin/b";
    assert!(matches(PreviewKey::BranchCreateSwitch.template(), track));
    assert!(!strictly_matches(
        PreviewKey::BranchCreateSwitch.template(),
        track
    ));
    assert!(strictly_matches(PreviewKey::SwitchTrack.template(), track));
    assert!(strictly_matches(
        PreviewKey::DiscardFiles.template(),
        "git clean -f -q -x -- a.txt 'b c.txt'"
    ));

    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, oplog) = repo.writer();
    writer.commit("first", false).await.unwrap();
    assert_logged(&oplog, PreviewKey::Commit);
    writer.commit("first, reworded", true).await.unwrap();
    // The plain commit is still in the log, but it was asserted already.
    let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        assert_logged(&oplog, PreviewKey::Commit)
    }));
    assert!(again.is_err(), "the plain commit was asserted already");
}

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// A bare remote whose `main` has one commit adding `a.txt` = "base".
fn remote_with_commit() -> TestRepo {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    remote
}

#[tokio::test(flavor = "current_thread")]
async fn remote_operations_run_their_templates() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let theirs = TestRepo::clone_from(&remote);
    // A remote branch the clone below will not have locally.
    theirs.git(&["switch", "-q", "-c", "solo"]);
    theirs.write("solo.txt", b"theirs\n");
    theirs.commit("theirs solo");
    theirs.git(&["push", "-q", "origin", "solo"]);
    theirs.git(&["switch", "-q", "main"]);

    let ours = TestRepo::clone_from(&remote);
    let (writer, oplog) = ours.writer();
    writer.fetch_all(None, ignore(), &never).await.unwrap();
    assert_logged(&oplog, PreviewKey::Fetch);
    assert_eq!(
        writer
            .pull(None, PullMode::FfIfPossible, ignore(), &never)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    // The upstream's remote fetched, then the merge onto its branch.
    assert_logged(&oplog, PreviewKey::Fetch);

    // `main` has an upstream.
    ours.write("b.txt", b"b\n");
    ours.commit("b");
    writer
        .push(None, None, None, None, ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::Push);

    // A new branch has none: where it goes is given.
    ours.git(&["switch", "-q", "-c", "feature"]);
    let to = PushTo {
        remote: "origin".into(),
        name: "feature".into(),
        set_upstream: true,
    };
    writer
        .push(None, None, Some(&to), None, ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PushSetUpstream);

    // Rejected, then forced with the remote-tracking id as the lease.
    ours.git(&["switch", "-q", "main"]);
    theirs.git(&["pull", "-q", "--no-rebase"]);
    theirs.write("c.txt", b"c\n");
    theirs.commit("c");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.write("d.txt", b"d\n");
    ours.commit("d");
    let err = writer
        .push(None, None, None, None, ignore(), &never)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");
    writer.fetch_all(None, ignore(), &never).await.unwrap();
    let lease = ours.git(&["rev-parse", "refs/remotes/origin/main"]);
    let forced = |lease: String, branch: &str| remote_ops::ForcedPush {
        lease,
        remote: "origin".into(),
        branch: branch.into(),
        source: branch.into(),
        source_oid: ours.git(&["rev-parse", "HEAD"]),
    };
    writer
        .push(
            None,
            None,
            None,
            Some(&forced(lease, "main")),
            ignore(),
            &never,
        )
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PushForce);

    // A local `solo` with no upstream replaces the remote's `solo`.
    ours.git(&["switch", "-q", "-c", "solo", "main"]);
    let lease = ours.git(&["rev-parse", "refs/remotes/origin/solo"]);
    let to = PushTo {
        remote: "origin".into(),
        name: "solo".into(),
        set_upstream: true,
    };
    writer
        .push(
            None,
            None,
            Some(&to),
            Some(&forced(lease, "solo")),
            ignore(),
            &never,
        )
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PushForceSetUpstream);

    let (runner, clone_log) = remote.runner();
    let dir = tempfile::tempdir().unwrap();
    let dest = perseus_core::platform::canonical(dir.path())
        .unwrap()
        .join("copy");
    remote_ops::clone(&runner, &remote.url(), &dest, ignore(), &never)
        .await
        .unwrap();
    assert_logged(&clone_log, PreviewKey::Clone);
}

#[tokio::test(flavor = "current_thread")]
async fn check_out_cloned_runs_its_template() {
    let remote = remote_with_commit();
    let dir = tempfile::tempdir().unwrap();
    let dest = perseus_core::platform::canonical(dir.path())
        .unwrap()
        .join("copy");
    let status = std::process::Command::new("git")
        .args(["clone", "-q", "--no-checkout", "--", &remote.url()])
        .arg(&dest)
        .env_clear()
        .envs(remote.clean_env())
        .status()
        .unwrap();
    assert!(status.success());
    let (runner, log) = remote.runner();
    let context = perseus_core::prompt::PromptContext {
        op_id: None,
        operation: perseus_core::prompt::PromptOperation::Clone,
        asker: perseus_core::prompt::PromptAsker::Clone {
            folder: "copy".into(),
            address: remote.url(),
        },
    };
    perseus_core::write::net::check_out_cloned(&runner, &dest, context, &CancelToken::new())
        .await
        .unwrap();
    assert_logged(&log, PreviewKey::CloneCheckout);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_branch_runs_its_templates() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let theirs = TestRepo::clone_from(&remote);
    let ours = TestRepo::clone_from(&remote);
    ours.git(&["branch", "-q", "other"]);
    ours.git(&["config", "branch.other.remote", "origin"]);
    ours.git(&["config", "branch.other.merge", "refs/heads/other"]);
    theirs.write("t.txt", b"t\n");
    theirs.commit("t");
    theirs.git(&["push", "-q", "origin", "main:other"]);
    let (writer, oplog) = ours.writer();
    // A fast-forward: the fetch, then the move.
    writer
        .pull_branch(None, "other", PullMode::FfOnly, ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PullBranchMove);
    // Already there: the fetch alone.
    writer
        .pull_branch(None, "other", PullMode::FfOnly, ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PullBranchFetch);
}

#[tokio::test(flavor = "current_thread")]
async fn active_remote_operations_run_their_templates() {
    let remote = remote_with_commit();
    let ours = TestRepo::clone_from(&remote);
    let (writer, oplog) = ours.writer();
    writer.remote_set_active("origin").await.unwrap();
    assert_logged(&oplog, PreviewKey::RemoteSetActive);
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoActiveRemoteUnset);
    // The undo of a second choice writes the first back.
    ours.git(&["remote", "add", "fork", &remote.url()]);
    writer.remote_set_active("origin").await.unwrap();
    writer.remote_set_active("fork").await.unwrap();
    assert_logged(&oplog, PreviewKey::RemoteSetActive);
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::RemoteSetActive);
}

#[tokio::test(flavor = "current_thread")]
async fn upstream_operations_run_their_templates() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    remote.git(&["branch", "gone", "main"]);
    let ours = TestRepo::clone_from(&remote);
    let (writer, oplog) = ours.writer();

    // Fast-forward only.
    assert_eq!(
        writer
            .pull(None, PullMode::FfOnly, ignore(), &never)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert_logged(&oplog, PreviewKey::MergeFastForwardOnly);
    // A rebase onto the upstream.
    assert_eq!(
        writer
            .pull(None, PullMode::Rebase, ignore(), &never)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert_logged(&oplog, PreviewKey::Rebase);

    ours.git(&["branch", "feat", "main"]);
    // A remote branch this repository has.
    writer.set_upstream("feat", "origin", "main").await.unwrap();
    assert_logged(&oplog, PreviewKey::UpstreamSet);
    // Undo: the settings the step left go, the earlier ones (none) come back.
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoConfigUnset);
    // One it does not have yet: the two settings.
    writer
        .set_upstream("feat", "origin", "later")
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::UpstreamConfig);
    writer.unset_upstream("feat").await.unwrap();
    assert_logged(&oplog, PreviewKey::UpstreamUnset);
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoRemoteConfigAdd);

    let seen = ours.git(&["rev-parse", "refs/remotes/origin/gone"]);
    writer
        .delete_remote_branch(None, "origin", "gone", &seen, |_| {}, &CancelToken::new())
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::DeleteRemoteBranch);
}

#[tokio::test(flavor = "current_thread")]
async fn branch_operations_run_their_templates() {
    let remote = remote_with_commit();
    let seed = TestRepo::clone_from(&remote);
    seed.git(&["push", "-q", "origin", "main:x"]);
    let repo = TestRepo::clone_from(&remote);
    let (writer, oplog) = repo.writer();

    writer.branch_create("b1", "main", false).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchCreateNoTrack);
    writer.branch_create("b2", "main", true).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchCreateSwitchNoTrack);
    // From the remote branch of its own name: Git's configuration decides the tracking.
    writer.branch_create("x", "origin/x", false).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchCreate);
    writer.branch_delete("x", true).await.unwrap();
    writer.branch_create("x", "origin/x", true).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchCreateSwitch);
    writer.branch_switch("main").await.unwrap();
    writer.branch_delete("x", true).await.unwrap();
    assert_logged(&oplog, PreviewKey::SwitchLocal);
    writer.branch_switch("origin/x").await.unwrap();
    assert_logged(&oplog, PreviewKey::SwitchTrack);
    let head = repo.git(&["rev-parse", "HEAD"]);
    writer.checkout_detached(&head).await.unwrap();
    assert_logged(&oplog, PreviewKey::CheckoutDetached);
    writer.branch_switch("main").await.unwrap();
    writer.branch_rename("b1", "b1-renamed").await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchRename);
    writer.branch_delete("b1-renamed", false).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchDelete);
    writer.branch_delete("b2", true).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchDeleteForce);
}

#[tokio::test(flavor = "current_thread")]
async fn history_operations_run_their_templates() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    let base = repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("o.txt", b"other\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    repo.write("m.txt", b"main\n");
    repo.commit("main");
    let (writer, oplog) = repo.writer();

    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Done
    );
    assert_logged(&oplog, PreviewKey::Merge);
    assert_eq!(
        writer
            .merge("other", FastForward::WhenPossible)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert_logged(&oplog, PreviewKey::MergeFastForward);

    repo.git(&["switch", "-q", "-c", "topic", &base]);
    repo.write("t.txt", b"topic\n");
    repo.commit("topic");
    assert_eq!(writer.rebase("main").await.unwrap(), OpOutcome::Done);
    assert_logged(&oplog, PreviewKey::Rebase);

    // From the tip (onto its parent), and from the root commit of a history of its own.
    let linear = TestRepo::new();
    linear.write("l.txt", b"l\n");
    let root = linear.commit("root");
    linear.write("l.txt", b"l2\n");
    linear.commit("second");
    let (linear_writer, linear_log) = linear.writer();
    for (repo, writer, oplog, from) in [
        (
            &repo,
            &writer,
            &oplog,
            RebaseFrom::Commit(repo.git(&["rev-parse", "HEAD"])),
        ),
        (
            &linear,
            &linear_writer,
            &linear_log,
            RebaseFrom::Commit(root),
        ),
    ] {
        let list = rebase_list(&repo.repo(), &from).unwrap();
        let plan = RebasePlan {
            from: from.clone(),
            branch: list.branch.clone(),
            tip: list.tip.clone(),
            base: list.base.clone(),
            lines: list
                .commits
                .iter()
                .map(|c| RebaseLine {
                    id: c.id.clone(),
                    action: RebaseAction::Pick,
                    message: None,
                })
                .collect(),
        };
        assert_eq!(
            writer.rebase_interactive(&plan).await.unwrap(),
            OpOutcome::Done
        );
        let key = match list.base {
            Some(_) => PreviewKey::RebaseInteractive,
            None => PreviewKey::RebaseInteractiveRoot,
        };
        assert_logged(oplog, key);
    }

    repo.git(&["switch", "-q", "main"]);
    let topic = repo.git(&["rev-parse", "topic"]);
    assert_eq!(writer.cherry_pick(&topic).await.unwrap(), OpOutcome::Done);
    assert_logged(&oplog, PreviewKey::CherryPick);
    let picked = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(writer.revert(&picked).await.unwrap(), OpOutcome::Done);
    assert_logged(&oplog, PreviewKey::Revert);

    let back = repo.git(&["rev-parse", "HEAD~1"]);
    writer.reset(&back, ResetMode::Soft).await.unwrap();
    assert_logged(&oplog, PreviewKey::ResetSoft);
    writer.reset(&back, ResetMode::Mixed).await.unwrap();
    assert_logged(&oplog, PreviewKey::ResetMixed);
    writer.reset(&back, ResetMode::Hard).await.unwrap();
    assert_logged(&oplog, PreviewKey::ResetHard);

    repo.git(&["switch", "-q", "-c", "run", &base]);
    repo.write("r1.txt", b"r1\n");
    let r1 = repo.commit("r1");
    repo.write("r2.txt", b"r2\n");
    let r2 = repo.commit("r2");
    repo.git(&["switch", "-q", "main"]);
    assert_eq!(
        writer.cherry_pick_run(&[r2, r1]).await.unwrap(),
        OpOutcome::Done
    );
    assert_logged(&oplog, PreviewKey::CherryPickRun);
}

#[tokio::test(flavor = "current_thread")]
async fn stash_operations_run_their_templates() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    let (writer, oplog) = repo.writer();

    repo.write("a.txt", b"a changed\n");
    writer.stash_save(None).await.unwrap();
    assert_logged(&oplog, PreviewKey::StashSave);
    repo.write("b.txt", b"b changed\n");
    writer.stash_save(Some("two words")).await.unwrap();
    assert_logged(&oplog, PreviewKey::StashSaveMessage);

    let newest = repo.git(&["rev-parse", "stash@{0}"]);
    assert_eq!(
        writer.stash_apply(0, &newest).await.unwrap(),
        OpOutcome::Done
    );
    assert_logged(&oplog, PreviewKey::StashApply);
    let oldest = repo.git(&["rev-parse", "stash@{1}"]);
    assert_eq!(writer.stash_pop(1, &oldest).await.unwrap(), OpOutcome::Done);
    assert_logged(&oplog, PreviewKey::StashPop);
    writer.stash_drop(0, &newest).await.unwrap();
    assert_logged(&oplog, PreviewKey::StashDrop);
}

#[tokio::test(flavor = "current_thread")]
async fn commit_and_amend_run_their_templates() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, oplog) = repo.writer();
    writer.commit("first", false).await.unwrap();
    assert_logged(&oplog, PreviewKey::Commit);
    writer.commit("first, reworded", true).await.unwrap();
    assert_logged(&oplog, PreviewKey::CommitAmend);
}

/// Every added and removed line of the first hunk of `diff`.
fn first_hunk(diff: &FileDiff) -> LineSelection {
    let DiffBody::Text(hunks) = &diff.body else {
        panic!("not text");
    };
    let lines = hunks[0]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind != LineKind::Context)
        .map(|(i, _)| i as u32)
        .collect();
    LineSelection { hunk: 0, lines }
}

#[tokio::test(flavor = "current_thread")]
async fn index_operations_run_their_templates() {
    let unborn = TestRepo::new();
    unborn.write("new.txt", b"new\n");
    let (writer, oplog) = unborn.writer();
    writer.stage(&paths(&["new.txt"])).await.unwrap();
    writer.unstage(&paths(&["new.txt"])).await.unwrap();
    assert_logged(&oplog, PreviewKey::UnstageUnborn);

    let repo = TestRepo::new();
    repo.write("f.txt", b"one\ntwo\n");
    repo.commit("base");
    repo.write("f.txt", b"one\ntwo\nthree\n");
    let (writer, oplog) = repo.writer();

    writer.stage(&paths(&["f.txt"])).await.unwrap();
    assert_logged(&oplog, PreviewKey::Stage);
    writer.unstage(&paths(&["f.txt"])).await.unwrap();
    assert_logged(&oplog, PreviewKey::Unstage);

    let d = diff::worktree_file(&repo.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    writer
        .stage_lines("f.txt", &d.stamp, &[first_hunk(&d)])
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::StageLines);
    let s = diff::worktree_file(&repo.repo(), "f.txt", WorktreeSide::Staged).unwrap();
    writer
        .unstage_lines("f.txt", &s.stamp, &[first_hunk(&s)])
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::UnstageLines);

    writer.discard(&paths(&["f.txt"])).await.unwrap();
    assert_logged(&oplog, PreviewKey::DiscardTracked);
    repo.write("u.txt", b"untracked\n");
    writer.discard(&paths(&["u.txt"])).await.unwrap();
    assert_logged(&oplog, PreviewKey::DiscardFiles);
    repo.write("dir/inside.txt", b"untracked\n");
    writer.discard(&paths(&["dir/"])).await.unwrap();
    assert_logged(&oplog, PreviewKey::DiscardFolders);
}

/// A repository stopped part way through `kind` with `a.txt` conflicted; a cherry-pick,
/// revert or rebase has one more commit to go after the stopped one.
async fn stopped(kind: OpKind) -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    match kind {
        OpKind::Revert => {
            repo.write("a.txt", b"one\n");
            repo.commit("one");
            repo.write("a.txt", b"two\n");
            repo.commit("two");
        }
        _ => {
            repo.git(&["switch", "-q", "-c", "other"]);
            repo.write("a.txt", b"other\n");
            repo.commit("other change");
            repo.git(&["switch", "-q", "main"]);
            repo.write("a.txt", b"main\n");
            repo.commit("main change");
        }
    }
    let (writer, _) = repo.writer();
    let outcome = match kind {
        OpKind::Merge => writer.merge("other", FastForward::Never).await,
        OpKind::Rebase => writer.rebase("other").await,
        OpKind::CherryPick => writer.cherry_pick(&repo.git(&["rev-parse", "other"])).await,
        OpKind::Revert => writer.revert(&repo.git(&["rev-parse", "HEAD~1"])).await,
    };
    assert_eq!(outcome.unwrap(), OpOutcome::Conflicts, "{kind:?}");
    repo
}

#[tokio::test(flavor = "current_thread")]
async fn finishing_operations_run_their_templates_for_each_kind() {
    let kinds = [
        (
            OpKind::Merge,
            PreviewKey::MergeContinue,
            None,
            PreviewKey::MergeAbort,
        ),
        (
            OpKind::Rebase,
            PreviewKey::RebaseContinue,
            Some(PreviewKey::RebaseSkip),
            PreviewKey::RebaseAbort,
        ),
        (
            OpKind::CherryPick,
            PreviewKey::CherryPickContinue,
            Some(PreviewKey::CherryPickSkip),
            PreviewKey::CherryPickAbort,
        ),
        (
            OpKind::Revert,
            PreviewKey::RevertContinue,
            Some(PreviewKey::RevertSkip),
            PreviewKey::RevertAbort,
        ),
    ];
    for (kind, continue_key, skip_key, abort_key) in kinds {
        let repo = stopped(kind).await;
        let (writer, oplog) = repo.writer();
        repo.write("a.txt", b"resolved\n");
        repo.git(&["add", "a.txt"]);
        assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
        assert_logged(&oplog, continue_key);

        if let Some(skip_key) = skip_key {
            let repo = stopped(kind).await;
            let (writer, oplog) = repo.writer();
            assert_eq!(writer.op_skip(false).await.unwrap(), OpOutcome::Done);
            assert_logged(&oplog, skip_key);
        }

        let repo = stopped(kind).await;
        let (writer, oplog) = repo.writer();
        writer.op_abort().await.unwrap();
        assert_logged(&oplog, abort_key);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn conflict_resolution_runs_its_templates() {
    let repo = TestRepo::new();
    for f in ["a.txt", "b.txt", "c.txt"] {
        repo.write(f, b"base\n");
    }
    repo.write("gone.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for f in ["a.txt", "b.txt", "c.txt"] {
        repo.write(f, b"theirs\n");
    }
    repo.git(&["rm", "-q", "gone.txt"]);
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    for f in ["a.txt", "b.txt", "c.txt", "gone.txt"] {
        repo.write(f, b"ours\n");
    }
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "other"]));
    let (writer, oplog) = repo.writer();

    writer
        .conflict_take("a.txt", ConflictSide::Ours)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::TakeOurs);
    writer
        .conflict_take("b.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::TakeTheirs);
    writer
        .conflict_take("gone.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::TakeDeletion);
    repo.write("c.txt", b"by hand\n");
    writer.conflict_mark_resolved("c.txt").await.unwrap();
    assert_logged(&oplog, PreviewKey::MarkResolved);
}

#[test]
fn undo_operations_run_their_templates() {
    // On a thread of its own: in a debug build on Windows the steps below need more than a
    // test thread's 2 MiB of stack.
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(undo_operations())
        })
        .unwrap()
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

/// The body of [`undo_operations_run_their_templates`].
async fn undo_operations() {
    // The first commit, undone: the branch is unborn again.
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, oplog) = repo.writer();
    writer.commit("first", false).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoDeleteFirstCommit);

    // A commit on a branch, and one on a detached HEAD.
    writer.commit("first", false).await.unwrap();
    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    writer.commit("second", false).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoMoveBranch);
    let head = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "-q", "--detach", &head]);
    repo.write("c.txt", b"c\n");
    repo.git(&["add", "c.txt"]);
    writer.commit("detached", false).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoMoveDetached);

    // A check out made while HEAD was already detached.
    repo.git(&["commit", "-q", "-m", "third"]);
    let first = repo.git(&["rev-parse", "HEAD~1"]);
    writer.checkout_detached(&first).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoSwitchDetach);

    // A merge, and a switch.
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("o.txt", b"o\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    assert_eq!(
        writer
            .merge("other", FastForward::WhenPossible)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoResetKeep);
    writer.branch_switch("other").await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoSwitch);

    // A create, a rename, and a delete of a branch with a setting.
    writer.branch_create("made", "main", false).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchDeleteForce);
    writer.branch_rename("other", "renamed").await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchRename);
    repo.git(&["config", "branch.other.description", "kept"]);
    writer.branch_delete("other", true).await.unwrap();
    undo_newest(&writer).await.unwrap();
    // One undo runs both: the second key is looked for among every entry.
    assert!(
        oplog
            .list()
            .iter()
            .any(|e| strictly_matches(PreviewKey::UndoConfigAdd.template(), &e.command)),
        "UndoConfigAdd: no command matches {:?}",
        PreviewKey::UndoConfigAdd.template()
    );
    assert_logged(&oplog, PreviewKey::BranchCreate);

    // A stash save, and a drop.
    repo.write("a.txt", b"changed\n");
    writer.stash_save(None).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoStashPop);
    repo.git(&["stash", "push", "-q"]);
    let entry = repo.git(&["rev-parse", "stash@{0}"]);
    writer.stash_drop(0, &entry).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoStashStore);

    // An added remote.
    writer
        .remote_add("origin", "https://github.com/o/r.git")
        .await
        .unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoRemoteRemove);
}

#[tokio::test(flavor = "current_thread")]
async fn remote_add_runs_its_template() {
    let repo = TestRepo::new();
    let (writer, oplog) = repo.writer();
    writer
        .remote_add("origin", "git@github.com:o/r.git")
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::RemoteAdd);
}

#[tokio::test(flavor = "current_thread")]
async fn worktree_operations_run_their_templates() {
    use perseus_core::write::worktree_ops;
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    repo.git(&["branch", "existing"]);
    let (writer, oplog) = repo.writer();
    let beside = |name: &str| {
        let path = repo.path().parent().unwrap().join(name);
        path.to_str().unwrap().to_string()
    };
    let status = perseus_core::read::status::GitStatus {
        git: perseus_core::platform::locate_git().unwrap(),
        env: perseus_core::write::EnvSource::fixed(repo.clean_env()),
    };
    let look = |path: &str| worktree_ops::look(&repo.repo(), &status, path).unwrap();

    let existing = writer
        .worktree_add(&beside("existing"), "existing", None)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::WorktreeAdd);
    let fresh = writer
        .worktree_add(&beside("fresh"), "fresh", Some("main"))
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::WorktreeAddCreate);
    writer
        .worktree_remove(&existing, true, &look(&existing))
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::WorktreeRemove);
    std::fs::write(std::path::Path::new(&fresh).join("new.txt"), b"new\n").unwrap();
    writer
        .worktree_remove(&fresh, false, &look(&fresh))
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::WorktreeRemoveForce);

    let detached = beside("detached");
    repo.git(&["worktree", "add", "-q", "--detach", &detached]);
    writer
        .worktree_remove(&detached, true, &look(&detached))
        .await
        .unwrap();
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoWorktreeAddDetach);
}

#[tokio::test(flavor = "current_thread")]
async fn remote_management_runs_its_templates() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    let commit = repo.commit("first");
    repo.git(&["remote", "add", "origin", "https://github.com/o/r.git"]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &commit]);
    repo.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    let (writer, oplog) = repo.writer();
    writer.remote_rename("origin", "up").await.unwrap();
    assert_logged(&oplog, PreviewKey::RemoteRename);
    writer
        .remote_set_address("up", "git@github.com:o/r.git")
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::RemoteSetAddress);
    let look = perseus_core::write::remote_manage::look(&repo.repo(), "up").unwrap();
    writer.remote_remove("up", &look).await.unwrap();
    assert_logged(&oplog, PreviewKey::RemoteRemove);
    undo_newest(&writer).await.unwrap();
    // One undo runs all three: each key is looked for among every entry.
    for key in [
        PreviewKey::UndoRemoteConfigAdd,
        PreviewKey::UndoRefsCreate,
        PreviewKey::UndoSymbolicRef,
    ] {
        assert!(
            oplog
                .list()
                .iter()
                .any(|e| strictly_matches(key.template(), &e.command)),
            "{key:?}: no command matches {:?}",
            key.template()
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn flow_operations_run_their_templates() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    repo.git(&["branch", "develop"]);
    let (writer, oplog) = repo.writer();
    writer
        .flow_setup(&FlowSettings {
            production: "main".into(),
            development: "develop".into(),
            feature: "feature/".into(),
            release: "release/".into(),
            hotfix: "hotfix/".into(),
            version_tag: String::new(),
        })
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::FlowConfig);
    // A feature merged into develop, deleted as a finish ends.
    repo.git(&["switch", "-q", "-c", "feature/login"]);
    repo.commit("login");
    repo.git(&["switch", "-q", "develop"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/login"]);
    writer.flow_delete("feature/login").await.unwrap();
    assert_logged(&oplog, PreviewKey::BranchDeleteForce);
    // A release merged into main as a finish merges it: a merge commit.
    repo.git(&["switch", "-q", "-c", "release/1.0", "main"]);
    repo.commit("release");
    repo.git(&["switch", "-q", "main"]);
    writer
        .flow_merge("refs/heads/release/1.0", "main")
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::Merge);
}

#[tokio::test(flavor = "current_thread")]
async fn tag_operations_run_their_templates() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let ours = TestRepo::clone_from(&remote);
    ours.git(&["config", "tag.gpgSign", "false"]);
    let (writer, oplog) = ours.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::TagCreate);
    writer
        .push_tag(None, "1.4.0", ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PushTag);
    writer
        .tag_create("1.5.0", "refs/heads/main", "Release 1.5.0")
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::TagCreate);
    undo_newest(&writer).await.unwrap();
    assert_logged(&oplog, PreviewKey::UndoTagDelete);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_request_fetches_run_their_templates() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let seed = TestRepo::clone_from(&remote);
    seed.git(&["push", "-q", "origin", "main:refs/pull/7/head"]);
    let ours = TestRepo::clone_from(&remote);
    let (writer, oplog) = ours.writer();
    writer
        .pr_fetch(None, "origin", PrFetch::Remote, ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::Fetch);
    writer
        .pr_fetch(None, "origin", PrFetch::Head(7), ignore(), &never)
        .await
        .unwrap();
    assert_logged(&oplog, PreviewKey::PrFetchHead);
}

#[test]
fn every_key_has_a_test() {
    let tested: HashSet<PreviewKey> = TESTED.iter().copied().collect();
    let all: HashSet<PreviewKey> = PreviewKey::ALL.into_iter().collect();
    let untested: Vec<_> = all.difference(&tested).collect();
    assert!(untested.is_empty(), "keys with no test: {untested:?}");
    assert_eq!(
        tested.len(),
        TESTED.len(),
        "a key is listed twice in TESTED"
    );
}

#[test]
fn every_public_write_method_is_listed() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/write");
    let mut found = BTreeSet::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || ["queue.rs", "runner.rs", "env.rs"].contains(&name.as_str()) {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (at, marker) in source.match_indices("pub async fn ") {
            let rest = &source[at + marker.len()..];
            let ident: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            found.insert(ident);
        }
    }
    let listed: BTreeSet<String> = OPERATIONS
        .iter()
        .map(|(name, _)| name.to_string())
        .chain(NO_PREVIEW.iter().map(|name| name.to_string()))
        .collect();
    if let Some(name) = found.difference(&listed).next() {
        panic!("{name} runs Git but has no preview template: add it to preview::OPERATIONS");
    }
    assert_eq!(
        found, listed,
        "OPERATIONS or NO_PREVIEW names a method that is gone"
    );
}

/// Continue at a stop where a hook refused the typed message first commits that
/// message again; that amend has a template of its own, so a preview can list it.
#[tokio::test(flavor = "current_thread")]
async fn the_amend_continue_runs_first_at_a_refused_stop_has_its_template() {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.commit("base");
    repo.write("one.txt", b"one\n");
    let one = repo.commit("one");
    repo.write("two.txt", b"two\n");
    repo.commit("two");
    crate::common::write_executable(
        &repo.path().join(".git/hooks/commit-msg"),
        "#!/bin/sh\ntest -e \"$(git rev-parse --git-dir)/accept\" || exit 1\n",
    );
    let from = RebaseFrom::Commit(one.clone());
    let list = rebase_list(&repo.repo(), &from).unwrap();
    let plan = RebasePlan {
        from: from.clone(),
        branch: list.branch.clone(),
        tip: list.tip.clone(),
        base: list.base.clone(),
        lines: list
            .commits
            .iter()
            .map(|c| RebaseLine {
                id: c.id.clone(),
                action: RebaseAction::Reword,
                message: Some("typed\n".into()),
            })
            .collect(),
    };
    let (writer, oplog) = repo.writer();
    assert!(writer.rebase_interactive(&plan).await.is_err());
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    assert_logged(&oplog, PreviewKey::RebaseInteractive);
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_logged(&oplog, PreviewKey::RebaseContinueAmend);
}

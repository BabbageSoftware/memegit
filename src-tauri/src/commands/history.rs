//! Branches, merge, rebase, cherry-pick, revert, reset and stash, and finishing an
//! operation that stopped: continue, skip, abort and resolving conflicts. Each write runs
//! through the repository's write queue, then tells the interface what may have
//! changed, whether it succeeded or not. When a command's own leading `state.writer`
//! refuses (the tab is no longer open, or no usable Git was found, say), the interface is
//! told nothing; `merge`, which gets its writer later, and a write refused later, a refused
//! `op_id` included, still tell it.
//!
//! `op_id`, when given, names the write as an operation (a UUID the interface makes, as
//! for fetch): `op_cancel` then stops it, ending it as `Cancelled`. Without one the write
//! cannot be cancelled.

use perseus_core::read::forecast::ResetLook;
use perseus_core::resolve::{AutoAccept, AutoResolveRun, AutoResolved, PutBack};
use perseus_core::watch::ChangeScope;
use perseus_core::write::rebase_interactive::RebasePlan;
use perseus_core::write::reset_ops::{ResetDone, ResetPlan};
use perseus_core::write::{ConflictSide, FastForward, MergeToolOutcome, OpOutcome, ResetMode};
use perseus_core::{CoreError, ErrorKind};
use tauri::{AppHandle, State};

use crate::events::repo_changed;
use crate::state::{AppState, RepoId};

/// Branches and HEAD only.
const REFS: &[ChangeScope] = &[ChangeScope::Refs];
/// The index and the working tree: a conflict resolved.
const FILES: &[ChangeScope] = &[ChangeScope::Worktree, ChangeScope::Index];
/// Everything: HEAD moved or files changed.
pub(crate) const ALL: &[ChangeScope] =
    &[ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs];

/// Creates branch `name` at `start` (branch, remote branch, tag or full commit id),
/// switching to it when `checkout`.
#[tauri::command]
pub async fn branch_create(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    start: String,
    checkout: bool,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.branch_create(&name, &start, checkout),
        )
        .await;
    let scopes = if checkout { ALL } else { REFS };
    repo_changed(&app, id, scopes.to_vec());
    result
}

/// Switches to a local branch, or to the local branch for a remote one (creating it,
/// tracking the remote branch, when there is none).
#[tauri::command]
pub async fn branch_switch(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.branch_switch(&name))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Detaches HEAD at the full commit id `oid`.
#[tauri::command]
pub async fn checkout_detached(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.checkout_detached(&oid))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Renames local branch `old` to `new`; on the priority list, `new` takes `old`'s place.
#[tauri::command]
pub async fn branch_rename(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    old: String,
    new: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.branch_rename(&old, &new))
        .await;
    if result.is_ok() {
        // Before `repo_changed`, so this tab's graph is rebuilt with the list as renamed.
        super::priority::follow_rename(&app, &state, id, &old, &new);
    }
    repo_changed(&app, id, REFS.to_vec());
    result
}

/// Deletes local branch `name`; `NotMerged` when it is unmerged and `force` is false.
#[tauri::command]
pub async fn branch_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    force: bool,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.branch_delete(&name, force))
        .await;
    repo_changed(&app, id, REFS.to_vec());
    result
}

/// Merges `rev` (branch, remote branch, tag or full commit id) into HEAD, fast-forwarding
/// or not as the settings say.
#[tauri::command]
pub async fn merge(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    rev: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let fast_forward = state.fast_forward();
    merge_with(&app, &state, id, &rev, fast_forward, op_id.as_deref()).await
}

/// The body of the merge commands: merges `rev` into HEAD in repository `id`, fast-forwarding
/// as `fast_forward` says, as operation `op_id` when given, then tells the interface what
/// may have changed, whether it succeeded or not. Conflicts are an outcome, not an error.
pub(crate) async fn merge_with(
    app: &AppHandle,
    state: &AppState,
    id: RepoId,
    rev: &str,
    fast_forward: FastForward,
    op_id: Option<&str>,
) -> Result<OpOutcome, CoreError> {
    let result = merge_in(state, id, rev, fast_forward, op_id).await;
    repo_changed(app, id, ALL.to_vec());
    result
}

/// [`merge_with`] without telling the interface: the write itself.
pub(crate) async fn merge_in(
    state: &AppState,
    id: RepoId,
    rev: &str,
    fast_forward: FastForward,
    op_id: Option<&str>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    state
        .run_as_op(op_id, writer.merge(rev, fast_forward))
        .await
}

/// Rebases the current branch onto `onto` (branch, remote branch, tag or full commit id).
#[tauri::command]
pub async fn rebase(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    onto: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.rebase(&onto))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Rebases the current branch's commits as the interactive rebase dialog's `plan` says.
#[tauri::command]
pub async fn rebase_interactive(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    plan: RebasePlan,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.rebase_interactive(&plan))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Applies the commit `oid` (full id, not a merge) on top of HEAD.
#[tauri::command]
pub async fn cherry_pick(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.cherry_pick(&oid))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Applies the run `oids` (full ids, newest first, none a merge) on top of HEAD, oldest
/// first, as one step.
#[tauri::command]
pub async fn cherry_pick_run(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    oids: Vec<String>,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.cherry_pick_run(&oids))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Commits the inverse of commit `oid` (full id, not a merge).
#[tauri::command]
pub async fn revert(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state.run_as_op(op_id.as_deref(), writer.revert(&oid)).await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Moves HEAD's branch to commit `oid`. `Hard` discards changes: confirm first.
#[tauri::command]
pub async fn reset(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
    mode: ResetMode,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.reset(&oid, mode))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// What the reset dialog says for a reset of the current branch to commit `oid` (a full
/// id; refused otherwise, or when it names no commit, without repeating it): where HEAD
/// is, the commit's summary, the commits that would leave the branch (counted up to a
/// bound), the files with uncommitted changes, and what keeps the work from being saved
/// (a stopped operation, an intent-to-add entry, ignored files in the way). A read: no
/// write turn, no Git but the status read's.
#[tauri::command]
pub async fn reset_look(
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
) -> Result<ResetLook, CoreError> {
    reset_look_in(&state, id, oid).await
}

/// The body of `reset_look`.
async fn reset_look_in(state: &AppState, id: RepoId, oid: String) -> Result<ResetLook, CoreError> {
    let repo = state.repo(id)?;
    let git = state.runner()?.git_status();
    super::off_thread("A repository read stopped unexpectedly.", move || {
        perseus_core::read::forecast::reset_look(&repo, &git, &oid)
    })
    .await
}

/// Resets HEAD's branch hard to commit `oid` after doing with the work it would lose what
/// `plan` says: kept on a new branch with the changes stashed, stashed, or discarded.
/// One write turn, each part its own step. `branch` and `at` are the branch and its commit
/// as the question showed them: the core refuses when HEAD is not on that branch at that
/// commit. The commit, the tip and the branch names are checked by the core, which refuses
/// in sentences that repeat none of them. Returns what was done: the new branch's name and
/// whether a stash was made, read from what the parts left.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn reset_to(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
    plan: ResetPlan,
    branch: String,
    at: String,
    op_id: Option<String>,
) -> Result<ResetDone, CoreError> {
    let result = reset_to_in(&state, id, &oid, &plan, (&branch, &at), op_id.as_deref()).await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// [`reset_to`] without telling the interface: the write itself. `seen`: the branch and its
/// commit as the question showed them.
async fn reset_to_in(
    state: &AppState,
    id: RepoId,
    oid: &str,
    plan: &ResetPlan,
    (branch, at): (&str, &str),
    op_id: Option<&str>,
) -> Result<ResetDone, CoreError> {
    let writer = state.writer(id)?;
    state
        .run_as_op(op_id, writer.reset_to(oid, plan, branch, at))
        .await
}

/// Stashes all changes, untracked files included, with an optional message.
#[tauri::command]
pub async fn stash_save(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    message: Option<String>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.stash_save(message.as_deref()))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Applies stash entry `index`, whose commit is `oid` as listed, and keeps it.
#[tauri::command]
pub async fn stash_apply(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    index: u32,
    oid: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.stash_apply(index, &oid))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Applies stash entry `index` (commit `oid` as listed) and drops it, unless the
/// apply conflicts.
#[tauri::command]
pub async fn stash_pop(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    index: u32,
    oid: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.stash_pop(index, &oid))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Deletes stash entry `index` (commit `oid` as listed) without applying it: confirm
/// first.
#[tauri::command]
pub async fn stash_drop(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    index: u32,
    oid: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.stash_drop(index, &oid))
        .await;
    repo_changed(&app, id, REFS.to_vec());
    result
}

/// Continues the merge, rebase, cherry-pick or revert in progress. `drop_squashed`: the
/// person agreed that the commits squashed into the stopped commit go with it.
#[tauri::command]
pub async fn op_continue(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    drop_squashed: bool,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.op_continue(drop_squashed))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Skips the commit the rebase, cherry-pick or revert in progress stopped at.
/// `drop_squashed` as for [`op_continue`].
#[tauri::command]
pub async fn op_skip(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    drop_squashed: bool,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.op_skip(drop_squashed))
        .await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Aborts the operation in progress with Git's own abort.
#[tauri::command]
pub async fn op_abort(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state.run_as_op(op_id.as_deref(), writer.op_abort()).await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Resolves the conflicted `path` (repo-relative) by taking one side whole.
#[tauri::command]
pub async fn conflict_take(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    side: ConflictSide,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.conflict_take(&path, side))
        .await;
    repo_changed(&app, id, FILES.to_vec());
    result
}

/// Resolves the conflicted `path` (repo-relative) with its working-tree content.
#[tauri::command]
pub async fn conflict_mark_resolved(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.conflict_mark_resolved(&path))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}

/// Resolves automatically what it can of the conflicted files of the stopped operation:
/// `paths` (each acted on only when it is, byte for byte, a conflicted path the core lists
/// now), or every conflicted file. Resolved files are written and stay conflicted until
/// accepted with [`conflict_auto_accept`].
#[tauri::command]
pub async fn conflict_auto_resolve(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    paths: Option<Vec<String>>,
    op_id: Option<String>,
) -> Result<AutoResolveRun, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        // Boxed: inline, its tens of KB would sit in the command's future, which a release
        // build copies on the main thread's stack (see `RepoWriter::run_step`).
        .run_as_op(op_id.as_deref(), Box::pin(writer.auto_resolve(paths)))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Worktree]);
    result
}

/// Accepts files resolved automatically: each of `paths` is marked resolved only when the
/// core finds it still conflicted, recorded for this conflict and holding exactly what was
/// written; the others are refused and nothing is staged for them.
#[tauri::command]
pub async fn conflict_auto_accept(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    paths: Vec<String>,
    op_id: Option<String>,
) -> Result<AutoAccept, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.auto_accept(paths))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}

/// The files resolved automatically and not yet accepted, for the conflict view when it
/// is shown. Reads only, so it tells the interface nothing changed.
#[tauri::command]
pub async fn conflict_auto_resolved(
    state: State<'_, AppState>,
    id: RepoId,
) -> Result<Vec<AutoResolved>, CoreError> {
    let repo = state.repo(id)?;
    tauri::async_runtime::spawn_blocking(move || perseus_core::resolve::ops::auto_resolved(&repo))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Reading the files resolved automatically stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

/// Puts the conflict of `path` (repo-relative) back: its bytes from before it was
/// resolved automatically. `Changed`, with nothing changed, when the file changed since
/// and `even_if_changed` is false.
#[tauri::command]
pub async fn conflict_auto_put_back(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    even_if_changed: bool,
    op_id: Option<String>,
) -> Result<PutBack, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.auto_put_back(&path, even_if_changed),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Worktree]);
    result
}

/// The text of the working-tree file `path` (repo-relative), exactly as on disk, for
/// the conflict editor. Reads only, so it tells the interface nothing changed.
#[tauri::command]
pub async fn file_read(
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
) -> Result<String, CoreError> {
    let repo = state.repo(id)?;
    tauri::async_runtime::spawn_blocking(move || perseus_core::read::file_text(&repo, &path))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Reading the file stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

/// The conflicted file `path` (repo-relative) as each side has it, read from the index
/// for the conflict editor's side-by-side view. Read only when `path` is byte for byte a
/// path the index lists as conflicted now. Reads only, so it tells the interface nothing
/// changed.
#[tauri::command]
pub async fn conflict_sides(
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
) -> Result<perseus_core::read::ConflictSides, CoreError> {
    let repo = state.repo(id)?;
    tauri::async_runtime::spawn_blocking(move || perseus_core::read::conflict_sides(&repo, &path))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Reading the two sides stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

/// Saves `contents` as the existing working-tree file `path` (repo-relative).
/// `expected`: the text `file_read` returned; when given and the file on disk is no
/// longer exactly that, nothing is written and the save fails as `FileChanged`.
#[tauri::command]
pub async fn file_write(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    contents: String,
    expected: Option<String>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let write = writer.file_write(&path, &contents, expected.as_deref());
    let result = state.run_as_op(op_id.as_deref(), write).await;
    repo_changed(&app, id, vec![ChangeScope::Worktree]);
    result
}

/// The merge tool the person's Git settings name (`merge.tool`), read in-process now, for
/// the conflict editor's `Open in TOOL`; `None` when none is set or its name is not in the
/// strict shape. Reads only, so it tells the interface nothing changed.
#[tauri::command]
pub async fn merge_tool_name(
    state: State<'_, AppState>,
    id: RepoId,
) -> Result<Option<String>, CoreError> {
    let repo = state.repo(id)?;
    tauri::async_runtime::spawn_blocking(move || perseus_core::read::merge_tool(&repo))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Reading the Git settings stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })
}

/// Opens the conflicted file `path` (repo-relative) in the merge tool the Git settings
/// name, and waits until it closes; the repository takes no other write meanwhile.
/// `tool`: the name the button shows, only compared with the settings' (refused when
/// they name another). `op_cancel` (`Stop`) ends the tool.
#[tauri::command]
pub async fn conflict_merge_tool(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    tool: String,
    op_id: Option<String>,
) -> Result<MergeToolOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.conflict_merge_tool(&path, &tool))
        .await;
    repo_changed(&app, id, FILES.to_vec());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs `git args` in `dir` with the clean environment and a fixed identity; returns
    /// what it printed.
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = crate::test_git::git(dir)
            .args(args)
            .envs(crate::test_git::IDENTITY)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn block_on<T>(f: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    /// `main` two commits ahead of `base`, with an uncommitted change; the state with the
    /// repository open, its id, and `base`.
    fn opened() -> (
        tempfile::TempDir,
        std::path::PathBuf,
        AppState,
        RepoId,
        String,
    ) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "base"]);
        let base = git(&dir, &["rev-parse", "HEAD"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "two"]);
        std::fs::write(dir.join("work.txt"), "work\n").unwrap();
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let env = crate::test_git::git_env_with(
            &dir,
            std::path::Path::new("/dev/null"),
            &crate::test_git::IDENTITY,
        );
        state.start_writes(perseus_core::write::EnvSource::fixed(env), |_| {});
        let id = state.open(&dir).unwrap().id;
        (root, dir, state, id, base)
    }

    #[test]
    fn reset_to_validates_what_it_is_sent_and_echoes_nothing() {
        let (_root, dir, state, id, base) = opened();
        let tip = git(&dir, &["rev-parse", "HEAD"]);
        let seen = ("main", tip.as_str());
        let sent = ["--hard\u{202e}", "main", "HEAD~1", &base[..7]];
        for oid in sent {
            let e = block_on(reset_to_in(
                &state,
                id,
                oid,
                &ResetPlan::Discard,
                seen,
                None,
            ))
            .unwrap_err();
            assert_eq!(e.kind, ErrorKind::Internal);
            assert!(!e.message.contains(oid), "not echoed: {}", e.message);
            // Sent as the tip seen: refused the same way.
            let e = block_on(reset_to_in(
                &state,
                id,
                &base,
                &ResetPlan::Discard,
                ("main", oid),
                None,
            ))
            .unwrap_err();
            assert_eq!(e.kind, ErrorKind::Internal);
            assert!(!e.message.contains(oid), "not echoed: {}", e.message);
            let e = block_on(reset_look_in(&state, id, oid.to_string())).unwrap_err();
            assert!(!e.message.contains(oid), "not echoed: {}", e.message);
        }
        let missing = "1".repeat(40);
        let e = block_on(reset_to_in(
            &state,
            id,
            &missing,
            &ResetPlan::Stash,
            seen,
            None,
        ))
        .unwrap_err();
        assert!(!e.message.contains(&missing), "not echoed: {}", e.message);
        let long = "a".repeat(300);
        for name in ["-f\u{202e}", "bad..name", "main", long.as_str()] {
            let plan = ResetPlan::Keep { name: name.into() };
            let e = block_on(reset_to_in(&state, id, &base, &plan, seen, None)).unwrap_err();
            assert_eq!(e.kind, ErrorKind::GitFailed);
            assert!(!e.message.contains(name), "not echoed: {}", e.message);
            assert!(e.detail.is_none());
        }
        assert_eq!(git(&dir, &["rev-parse", "HEAD"]), tip, "nothing moved");
        assert_eq!(git(&dir, &["status", "--porcelain"]), "?? work.txt");
    }

    #[test]
    fn reset_to_keeps_the_work_and_the_look_says_what_leaves() {
        let (_root, dir, state, id, base) = opened();
        let tip = git(&dir, &["rev-parse", "HEAD"]);
        let look = block_on(reset_look_in(&state, id, base.clone())).unwrap();
        assert_eq!(
            (look.branch.as_deref(), look.leaves, look.changed),
            (Some("main"), 2, 1)
        );
        let plan = ResetPlan::Keep {
            name: "main-backup".into(),
        };
        // Another branch than the one the question named: refused, nothing changed.
        let e = block_on(reset_to_in(&state, id, &base, &plan, ("other", &tip), None)).unwrap_err();
        assert_eq!(e.message, perseus_core::write::reset_ops::NOT_THAT_BRANCH);
        let done = block_on(reset_to_in(&state, id, &base, &plan, ("main", &tip), None)).unwrap();
        // What was done, for the notice: not the look's count.
        assert_eq!(
            done,
            ResetDone {
                kept: Some("main-backup".into()),
                stashed: true
            }
        );
        assert_eq!(git(&dir, &["rev-parse", "main-backup"]), tip);
        assert_eq!(git(&dir, &["rev-parse", "main"]), base);
        assert_eq!(
            git(&dir, &["stash", "list", "--format=%s"]),
            format!("On main: Before resetting main to {}", &base[..7])
        );
    }
}

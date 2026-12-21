//! Branches, merge, rebase, cherry-pick, revert, reset and stash. Each command runs
//! through the repository's write queue, then tells the interface what may have
//! changed, whether it succeeded or not.

use memegit_core::CoreError;
use memegit_core::watch::ChangeScope;
use memegit_core::write::{OpOutcome, ResetMode};
use tauri::{AppHandle, State};

use crate::events::repo_changed;
use crate::state::{AppState, RepoId};

/// Branches and HEAD only.
const REFS: &[ChangeScope] = &[ChangeScope::Refs];
/// Everything: HEAD moved or files changed.
const ALL: &[ChangeScope] = &[ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs];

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
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.branch_create(&name, &start, checkout).await;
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
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.branch_switch(&name).await;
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
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.checkout_detached(&oid).await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Renames local branch `old` to `new`.
#[tauri::command]
pub async fn branch_rename(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    old: String,
    new: String,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.branch_rename(&old, &new).await;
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
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.branch_delete(&name, force).await;
    repo_changed(&app, id, REFS.to_vec());
    result
}

/// Merges `rev` (branch, remote branch, tag or full commit id) into HEAD.
#[tauri::command]
pub async fn merge(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    rev: String,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = writer.merge(&rev).await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Rebases the current branch onto `onto` (branch, remote branch, tag or full commit id).
#[tauri::command]
pub async fn rebase(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    onto: String,
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = writer.rebase(&onto).await;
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
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = writer.cherry_pick(&oid).await;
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
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = writer.revert(&oid).await;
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
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.reset(&oid, mode).await;
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Stashes all changes, untracked files included, with an optional message.
#[tauri::command]
pub async fn stash_save(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    message: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.stash_save(message.as_deref()).await;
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
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = writer.stash_apply(index, &oid).await;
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
) -> Result<OpOutcome, CoreError> {
    let writer = state.writer(id)?;
    let result = writer.stash_pop(index, &oid).await;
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
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = writer.stash_drop(index, &oid).await;
    repo_changed(&app, id, REFS.to_vec());
    result
}

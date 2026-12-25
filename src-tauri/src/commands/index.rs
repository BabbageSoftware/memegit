//! Staging, unstaging, discarding and committing. Paths are repo-relative. Each command
//! reports the views it may have changed as soon as it returns, whether it succeeded or
//! failed, so the interface refetches real state and never predicts it, with one
//! exception: when a whole-file stage or unstage succeeds, the interface moves the rows
//! between its lists at once, and the status read that follows corrects them.
//!
//! `op_id`, when given, names the write as an operation (a UUID the interface makes, as
//! for fetch): `op_cancel` then stops it, ending it as `Cancelled`. Without one the write
//! cannot be cancelled.
//!
//! Each command takes the repository's write turn and files a step. Whether undo can take
//! the step back is the core's to say: among the cases it cannot are a write made while an
//! operation is in progress, in a sparse checkout or with a split index
//! (`steps::engine::no_undo_here`), and a discard whose copies would not fit the step
//! store's limits. A `stage`, `unstage` or `discard` with no paths returns at once and
//! files no step, and `commit` refuses an empty or whitespace-only message before Git
//! runs. The paths are the interface's; the core checks each by its text
//! (`Repo::check_relative` and the checks of each write) before Git sees it.

use memegit_core::CoreError;
use memegit_core::watch::ChangeScope;
use memegit_core::write::patch::LineSelection;
use tauri::{AppHandle, State};

use crate::events::repo_changed;
use crate::state::{AppState, RepoId};

/// Stages `paths` as they are in the working tree, deletions and new files included; a
/// path ending in `/` (an untracked folder) stages the files inside it.
#[tauri::command]
pub async fn stage(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    paths: Vec<String>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.stage(&paths))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}

/// Returns `paths` in the index to their state in HEAD.
#[tauri::command]
pub async fn unstage(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    paths: Vec<String>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.unstage(&paths))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}

/// Stages the chosen lines of `path`'s unstaged diff. `stamp` is that diff's `stamp`:
/// if the file has changed since, nothing is staged.
#[tauri::command]
pub async fn stage_lines(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    stamp: String,
    selection: Vec<LineSelection>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.stage_lines(&path, &stamp, &selection),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}

/// Unstages the chosen lines of `path`'s staged diff; `stamp` as for `stage_lines`.
#[tauri::command]
pub async fn unstage_lines(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    stamp: String,
    selection: Vec<LineSelection>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.unstage_lines(&path, &stamp, &selection),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}

/// Throws away the working-tree changes of `paths`: tracked files return to their staged
/// content, named untracked files and folders are deleted. The interface confirms first.
#[tauri::command]
pub async fn discard(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    paths: Vec<String>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.discard(&paths))
        .await;
    // Restoring files also rewrites their entries' file times in the index.
    repo_changed(&app, id, vec![ChangeScope::Worktree, ChangeScope::Index]);
    result
}

/// Commits the index with `message` (or rewrites the last commit with `amend`) and returns
/// the new commit's id.
#[tauri::command]
pub async fn commit(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    message: String,
    amend: bool,
    op_id: Option<String>,
) -> Result<String, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.commit(&message, amend))
        .await;
    // Hooks may change files as well as the index and HEAD.
    repo_changed(
        &app,
        id,
        vec![ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs],
    );
    result
}

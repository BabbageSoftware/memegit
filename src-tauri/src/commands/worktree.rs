//! Worktrees: the look the removal dialog takes, adding and removing one, opening one in a
//! tab, and the folder picker of `New worktree…`.
//!
//! A worktree path from the interface is acted on only when it is, byte for byte, one the
//! worktree list gives now: the core checks it for the look and the removal, and
//! `worktree_open` checks it here.

use std::path::Path;

use perseus_core::read::worktrees;
use perseus_core::watch::ChangeScope;
use perseus_core::write::worktree_ops::{self, WorktreeLook};
use perseus_core::{CoreError, ErrorKind};
use tauri::{AppHandle, State};

use crate::events::repo_changed;
use crate::state::{AppState, RepoId, RepoInfo};

/// What removing the linked worktree at `path` would lose, looked at now: its uncommitted
/// files and the commits only its branch has. Takes no write turn. The core refuses a
/// `path` that is not, byte for byte, a linked worktree listed now (the main one is not).
#[tauri::command]
pub async fn worktree_look(
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
) -> Result<WorktreeLook, CoreError> {
    let repo = state.repo(id)?;
    let git = state.runner()?.git_status();
    super::off_thread("A repository read stopped unexpectedly.", move || {
        worktree_ops::look(&repo, &git, &path)
    })
    .await
}

/// Adds a linked worktree at `folder` with `branch` checked out (made at `start` when
/// given), as a step; its path, to open in a tab. The core refuses a folder that is not a
/// full path, is inside the repository, or exists and is not empty. Reports the
/// references as changed, whether it succeeded or not, unless `state.writer` refuses first
/// (the tab is no longer open, or no usable Git was found, say): then nothing is reported.
#[tauri::command]
pub async fn worktree_add(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    folder: String,
    branch: String,
    start: Option<String>,
    op_id: Option<String>,
) -> Result<String, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.worktree_add(&folder, &branch, start.as_deref()),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Removes the linked worktree at `path`, and its branch when `delete_branch`, as one
/// step; refused when the worktree changed since `confirmed` was looked at. The core acts
/// on `path` only when it is, byte for byte, a linked worktree listed now, and deletes
/// only the branch `confirmed` named. Reports the references as changed, whether it
/// succeeded or not, unless `state.writer` refuses first (the tab is no longer open, or no
/// usable Git was found, say): then nothing is reported.
#[tauri::command]
pub async fn worktree_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    delete_branch: bool,
    confirmed: WorktreeLook,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.worktree_remove(&path, delete_branch, &confirmed),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Opens the worktree at `path` of tab `id`'s repository in a tab (the tab it is already
/// open in, if any). Only a path the worktree list gives, byte for byte; any other is
/// refused with `That worktree is no longer listed.` Takes no write turn.
#[tauri::command]
pub async fn worktree_open(
    app: AppHandle,
    id: RepoId,
    path: String,
) -> Result<RepoInfo, CoreError> {
    super::repo::off_main(app, move |state| {
        let gix = state.repo(id)?.gix_for_read()?;
        let listed = worktrees::list(&gix).into_iter().any(|w| w.path == path);
        if !listed {
            return Err(CoreError::new(
                ErrorKind::GitFailed,
                worktree_ops::NOT_LISTED,
            ));
        }
        state.open(Path::new(&path))
    })
    .await
}

/// Asks for a new worktree's folder with the native dialog. `None` when cancelled; a path that is
/// not valid UTF-8 is refused. `worktree_add` checks the folder (`worktree_ops::check_folder`).
#[tauri::command]
pub async fn worktree_pick_folder(app: AppHandle) -> Result<Option<String>, CoreError> {
    let Some(path) = super::repo::pick_folder(app, "Choose the New Worktree's Folder").await?
    else {
        return Ok(None);
    };
    path.to_str().map(|p| Some(p.to_owned())).ok_or_else(|| {
        CoreError::new(
            ErrorKind::Io,
            "The chosen folder's path cannot be used: it is not valid UTF-8.",
        )
    })
}

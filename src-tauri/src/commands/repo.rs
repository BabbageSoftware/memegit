//! Opening, creating, closing and switching repositories, and restoring the session.

use std::path::PathBuf;

use memegit_core::{CoreError, ErrorKind};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

use crate::state::{AppState, RepoId, RepoInfo, SessionState};

/// Succeeds when a Git at least 2.35 was found at launch.
#[tauri::command]
pub fn startup_check(state: State<'_, AppState>) -> Result<(), CoreError> {
    state.git().map(|_| ())
}

/// Asks for a folder with the native dialog and opens the repository in it.
/// `None` when the dialog is cancelled.
#[tauri::command]
pub async fn repo_open_dialog(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<RepoInfo>, CoreError> {
    match pick_folder(app, "Open Repository").await? {
        Some(path) => state.open(&path).map(Some),
        None => Ok(None),
    }
}

/// Opens the `index`th entry of the recent list (`u32`: the bindings refuse `usize`).
#[tauri::command]
pub fn repo_open_recent(state: State<'_, AppState>, index: u32) -> Result<RepoInfo, CoreError> {
    state.open_recent(index)
}

/// Asks for a folder with the native dialog, runs `git init` there, and opens it.
/// `None` when the dialog is cancelled.
#[tauri::command]
pub async fn repo_init_dialog(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<RepoInfo>, CoreError> {
    match pick_folder(app, "Create Repository in Folder").await? {
        Some(path) => state.init(&path).map(Some),
        None => Ok(None),
    }
}

/// Closes a tab.
#[tauri::command]
pub fn repo_close(state: State<'_, AppState>, id: RepoId) -> Result<(), CoreError> {
    state.close(id)
}

/// The tabs to show at launch; saved tabs that no longer open are listed in `dropped`.
#[tauri::command]
pub fn session_restore(state: State<'_, AppState>) -> Result<SessionState, CoreError> {
    state.restore()
}

/// Records which tab is active, so it is active again next launch.
#[tauri::command]
pub fn tab_activate(state: State<'_, AppState>, id: RepoId) -> Result<(), CoreError> {
    state.activate(id)
}

/// Shows the native folder picker off the async runtime's worker threads.
pub(crate) async fn pick_folder(app: AppHandle, title: &str) -> Result<Option<PathBuf>, CoreError> {
    let dialog = app
        .dialog()
        .file()
        .set_title(title)
        .set_can_create_directories(true);
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder())
        .await
        .map_err(|e| internal("The folder dialog failed.", e))?;
    picked
        .map(|p| {
            p.into_path()
                .map_err(|e| internal("The chosen folder is not a local path.", e))
        })
        .transpose()
}

fn internal(message: &str, e: impl std::fmt::Display) -> CoreError {
    CoreError {
        kind: ErrorKind::Internal,
        message: message.into(),
        detail: Some(e.to_string()),
        log_entry: None,
    }
}

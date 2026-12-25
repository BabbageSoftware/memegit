//! Opening, creating, closing and switching repositories, and restoring the session.

use std::path::{Path, PathBuf};

use memegit_core::prompt::{PromptAsker, PromptContext, PromptOperation};
use memegit_core::write::runner::Prompts;
use memegit_core::write::{CancelToken, GitCmd};
use memegit_core::{CoreError, ErrorKind};
use tauri::{AppHandle, Manager, State};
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
pub async fn repo_open_dialog(app: AppHandle) -> Result<Option<RepoInfo>, CoreError> {
    match pick_folder(app.clone(), "Open Repository").await? {
        // Opening reads the repository: off the async runtime's threads.
        Some(path) => off_main(app, move |state| state.open(&path).map(Some)).await,
        None => Ok(None),
    }
}

/// Opens the `index`th entry of the recent list (`u32`: the bindings refuse `usize`).
#[tauri::command]
pub async fn repo_open_recent(app: AppHandle, index: u32) -> Result<RepoInfo, CoreError> {
    off_main(app, move |state| state.open_recent(index)).await
}

/// Asks for a folder with the native dialog, runs `git init` there, and opens it.
/// `None` when the dialog is cancelled.
#[tauri::command]
pub async fn repo_init_dialog(app: AppHandle) -> Result<Option<RepoInfo>, CoreError> {
    match pick_folder(app.clone(), "Create Repository in Folder").await? {
        // `git init` and the open: off the async runtime's threads.
        Some(path) => off_main(app, move |state| state.init(&path).map(Some)).await,
        None => Ok(None),
    }
}

/// Runs `git init` in the existing folder `folder` and opens it in a tab: the first step
/// of creating a repository `On GitHub`. Git runs through the shared runner (the app's
/// environment for Git, logged, prompts refused), so it reads the configuration every
/// other write reads. Refused when writes have not started.
pub(crate) async fn init_folder(
    state: &AppState,
    folder: &Path,
    cancel: &CancelToken,
) -> Result<RepoInfo, CoreError> {
    let runner = state.runner()?;
    let mut cmd = GitCmd::new(["init", "--quiet"]);
    cmd.prompts = Prompts::Refuse;
    let context = PromptContext {
        op_id: None,
        operation: PromptOperation::OtherGitCommand,
        asker: PromptAsker::Clone {
            folder: folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            address: String::new(),
        },
    };
    runner.run(folder, cmd, context, cancel).await?;
    state.open(folder)
}

/// Closes a tab.
#[tauri::command]
pub async fn repo_close(app: AppHandle, id: RepoId) -> Result<(), CoreError> {
    off_main(app, move |state| state.close(id)).await
}

/// The open tabs; the first answer of a run reopens the saved ones and says what became
/// of those that did not open (`dropped`, `notices`). Answers may arrive out of order:
/// apply one only if its `seq` is above the last applied. A tab found gone is told with
/// `RepoGone`, as a watcher tells it.
#[tauri::command]
pub async fn session_restore(app: AppHandle) -> Result<SessionState, CoreError> {
    let handle = app.clone();
    off_main(app, move |state| {
        state.restore_telling(|id| {
            if let Err(e) = tauri_specta::Event::emit(&crate::events::RepoGone { id }, &handle) {
                eprintln!("memegit: could not send RepoGone: {e}");
            }
        })
    })
    .await
}

/// Records which tab is active, so it is active again next launch.
#[tauri::command]
pub async fn tab_activate(app: AppHandle, id: RepoId) -> Result<(), CoreError> {
    off_main(app, move |state| state.activate(id)).await
}

/// Runs `f` on the state on a blocking thread, never on the main (interface) thread:
/// session commands read repositories and save the settings.
pub(crate) async fn off_main<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&AppState) -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tauri::async_runtime::spawn_blocking(move || f(&app.state::<AppState>()))
        .await
        .map_err(|e| internal("The command stopped unexpectedly.", e))?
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

//! Talking to remotes: clone, fetch, pull and push, cancelling them, and answering the
//! credential prompts Git and SSH raise.
//!
//! Each operation is named by an `op_id` the interface makes (a UUID); its progress
//! arrives as `OpProgress` events with that id, and `op_cancel` stops it, ending it as
//! `Cancelled`.

use std::path::{Path, PathBuf};

use memegit_core::watch::ChangeScope;
use memegit_core::write::OpOutcome;
use memegit_core::write::remote_ops::{self, clone_folder_name};
use memegit_core::{CoreError, ErrorKind};
use tauri::{AppHandle, State};

use crate::events::{op_progress, repo_changed};
use crate::state::{AppState, RepoId, RepoInfo};

/// A credential prompt's id, from `PromptRequested`. A plain TypeScript `number`:
/// never near 2^32.
#[derive(serde::Deserialize, specta::Type, Clone, Copy, Debug)]
pub struct PromptId(#[specta(type = u32)] pub u64);

/// Answers the credential prompt shown; `null` cancels it, which fails its Git
/// command as `PromptRefused`. Ignored when that prompt is no longer pending.
#[tauri::command]
pub fn prompt_answer(state: State<'_, AppState>, prompt_id: PromptId, answer: Option<String>) {
    state.prompt_answer(prompt_id.0, answer);
}

/// Clones `url` into a new folder inside `dest`, the folder chosen with
/// `pick_directory`, and opens it in a tab. The new folder is named from the URL as Git
/// names it (`https://host/team/app.git` → `app`); it must not exist yet or must be
/// empty. On failure or cancellation, nothing this call created is left behind.
#[tauri::command]
pub async fn clone(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    dest: String,
    op_id: String,
) -> Result<RepoInfo, CoreError> {
    let op = state.op_begin(&op_id)?;
    let runner = state.runner()?;
    let target = clone_target(&url, Path::new(&dest))?;
    let repo = remote_ops::clone(
        &runner,
        &url,
        &target,
        op_progress(&app, &op_id),
        op.cancel_token(),
    )
    .await?;
    state.open(repo.workdir())
}

/// `git fetch --all --prune` in repository `id`.
#[tauri::command]
pub async fn fetch(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    op_id: String,
) -> Result<(), CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .fetch(op_progress(&app, &op_id), op.cancel_token())
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// `git pull` in repository `id`; the person's Git configuration chooses merge or rebase.
#[tauri::command]
pub async fn pull(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    op_id: String,
) -> Result<OpOutcome, CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .pull(op_progress(&app, &op_id), op.cancel_token())
        .await;
    repo_changed(
        &app,
        id,
        vec![ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs],
    );
    result
}

/// Pushes the current branch of repository `id`, setting its upstream when it has none.
/// `force_with_lease` replaces the remote branch only if it has not moved since it was
/// last fetched; the interface confirms first.
#[tauri::command]
pub async fn push(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    force_with_lease: bool,
    op_id: String,
) -> Result<(), CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .push(
            force_with_lease,
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Cancels running operation `op_id`, which then fails as `Cancelled`. Does nothing
/// when no such operation is running.
#[tauri::command]
pub fn op_cancel(state: State<'_, AppState>, op_id: String) {
    state.op_cancel(&op_id);
}

/// Asks for the folder to clone into with the native dialog. `None` when cancelled.
#[tauri::command]
pub async fn pick_directory(app: AppHandle) -> Result<Option<String>, CoreError> {
    let picked = super::repo::pick_folder(app, "Choose Where to Clone").await?;
    picked
        .map(|path| {
            path.into_os_string().into_string().map_err(|_| {
                CoreError::new(
                    ErrorKind::Io,
                    "The chosen folder's path cannot be used: it is not valid UTF-8.",
                )
            })
        })
        .transpose()
}

/// The folder a clone of `url` goes into: `parent` (a full path to an existing folder)
/// joined with the name [`clone_folder_name`] gives.
fn clone_target(url: &str, parent: &Path) -> Result<PathBuf, CoreError> {
    let name = clone_folder_name(url)?;
    if !parent.is_absolute() || !parent.is_dir() {
        return Err(CoreError::new(
            ErrorKind::Io,
            format!("The folder {} does not exist.", parent.display()),
        ));
    }
    Ok(parent.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_target_joins_the_name_from_the_url_to_the_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        assert_eq!(
            clone_target("https://example.com/team/app.git", &parent).unwrap(),
            parent.join("app")
        );
        assert!(clone_target("https://example.com/team/..", &parent).is_err());
        assert!(clone_target("--upload-pack=x", &parent).is_err());
        assert!(clone_target("https://example.com/app", Path::new("relative")).is_err());
        assert!(clone_target("https://example.com/app", &parent.join("missing")).is_err());
    }
}

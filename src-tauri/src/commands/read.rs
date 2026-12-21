//! Reading references and commits. Each read runs on a blocking thread with its own
//! `Repo` handle, so the session lock is held only to look the repository up.

use memegit_core::read::commits::{self, CommitDetails};
use memegit_core::read::diff::{self, FileDiff, WorktreeSide};
use memegit_core::read::refs::{self, Refs};
use memegit_core::{CoreError, ErrorKind, Repo};
use tauri::State;

use crate::state::{AppState, RepoId};

/// HEAD, branches with their upstream counts, remote branches, tags and stashes.
#[tauri::command]
pub async fn refs_list(state: State<'_, AppState>, id: RepoId) -> Result<Refs, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, |repo| refs::list(&repo)).await
}

/// One commit's message, people, parents and changed files. `oid` is a full 40-character id.
#[tauri::command]
pub async fn commit_details(
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
) -> Result<CommitDetails, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, move |repo| commits::details(&repo, &oid)).await
}

/// One file's diff in commit `oid` against its first parent. `path` is repo-relative.
#[tauri::command]
pub async fn diff_commit_file(
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
    path: String,
) -> Result<FileDiff, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, move |repo| diff::commit_file(&repo, &oid, &path)).await
}

/// One file's staged (HEAD to index) or unstaged (index to working tree) diff.
#[tauri::command]
pub async fn diff_worktree_file(
    state: State<'_, AppState>,
    id: RepoId,
    path: String,
    side: WorktreeSide,
) -> Result<FileDiff, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, move |repo| diff::worktree_file(&repo, &path, side)).await
}

/// Runs a read off the async runtime's worker threads.
async fn blocking<T: Send + 'static>(
    repo: Repo,
    read: impl FnOnce(Repo) -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tauri::async_runtime::spawn_blocking(move || read(repo))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "A repository read stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
        })?
}

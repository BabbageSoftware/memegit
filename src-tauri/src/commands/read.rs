//! Reading references and commits. Each read runs on a blocking thread with its own
//! `Repo` handle, so the session lock is held only to look the repository up.

use memegit_core::graph::GraphRow;
use memegit_core::read::commits::{self, CommitDetails};
use memegit_core::read::refs::{self, Refs};
use memegit_core::{CoreError, ErrorKind, Repo};
use serde::Serialize;
use tauri::State;

use crate::state::{AppState, RepoId};

/// How much of a repository's commit graph is known, and which graph that is.
#[derive(Serialize, specta::Type, Clone, Copy, Debug)]
pub struct GraphLength {
    /// The graph's number; see the `GraphProgress` event.
    pub generation: u32,
    /// Rows `0..known` can be read.
    pub known: u32,
    /// `known` will not grow.
    pub complete: bool,
}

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

/// Graph rows `start..end`, clamped to the rows known.
#[tauri::command]
pub async fn graph_rows(
    state: State<'_, AppState>,
    id: RepoId,
    start: u32,
    end: u32,
) -> Result<Vec<GraphRow>, CoreError> {
    let graph = state.graph(id)?;
    off_runtime(move || Ok(graph.store.rows(start, end))).await
}

/// How many graph rows are known, whether the walk is complete, and the graph's generation.
#[tauri::command]
pub async fn graph_len(state: State<'_, AppState>, id: RepoId) -> Result<GraphLength, CoreError> {
    let graph = state.graph(id)?;
    let len = graph.store.len();
    Ok(GraphLength {
        generation: graph.generation,
        known: len.known,
        complete: len.complete,
    })
}

/// Rows, ascending, whose message or author contains `query` (ignoring case), or whose
/// id starts with it (4 or more hexadecimal digits).
#[tauri::command]
pub async fn graph_search(
    state: State<'_, AppState>,
    id: RepoId,
    query: String,
) -> Result<Vec<u32>, CoreError> {
    let graph = state.graph(id)?;
    off_runtime(move || Ok(graph.store.search(&query))).await
}

/// Runs a read off the async runtime's worker threads.
async fn blocking<T: Send + 'static>(
    repo: Repo,
    read: impl FnOnce(Repo) -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    off_runtime(move || read(repo)).await
}

/// Runs `read` on a blocking thread.
async fn off_runtime<T: Send + 'static>(
    read: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tauri::async_runtime::spawn_blocking(read)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "A repository read stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
        })?
}

//! Reading references, commits and status. Each read runs on a blocking thread with its
//! own `Repo` handle, so the session lock is held only to look the repository up.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use memegit_core::graph::GraphRow;
use memegit_core::read::commits::{self, CommitDetails};
use memegit_core::read::diff::{self, FileDiff, WorktreeSide};
use memegit_core::read::refs::{self, Refs};
use memegit_core::read::status::{self, Status};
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

/// Staged, unstaged and conflicted files, and the operation in progress.
#[tauri::command]
pub async fn status(
    state: State<'_, AppState>,
    runs: State<'_, StatusRuns>,
    id: RepoId,
) -> Result<Status, CoreError> {
    let repo = state.repo(id)?;
    let runs = runs.inner().clone();
    blocking(repo, move |repo| runs.run(id, || status::status(&repo))).await
}

/// Status is asked for after every change event, so calls for one repository overlap.
/// At most one runs at a time; calls that arrive meanwhile wait and share the single run
/// that starts when it ends, so every caller gets a status read after its call was made
/// and no repository ever has more than one run waiting.
pub type StatusRuns = SharedRuns<Status>;

/// Runs of a read per repository: one running, and at most one queued behind it that
/// every caller arriving meanwhile shares. Cheap to clone; clones share the runs.
pub struct SharedRuns<T> {
    queued: Arc<Mutex<Runs<T>>>,
}

/// A repository is present while a run for it is in progress, with the run queued
/// behind it, if any.
type Runs<T> = HashMap<RepoId, Option<Arc<Queued<T>>>>;

impl<T> Clone for SharedRuns<T> {
    fn clone(&self) -> Self {
        Self {
            queued: self.queued.clone(),
        }
    }
}

impl<T> Default for SharedRuns<T> {
    fn default() -> Self {
        Self {
            queued: Arc::default(),
        }
    }
}

/// A run waiting for the one before it to end.
struct Queued<T> {
    state: Mutex<QueuedState<T>>,
    changed: Condvar,
}

enum QueuedState<T> {
    Waiting,
    /// The run before ended: the caller that queued this run starts it.
    Start,
    Done(Result<T, CoreError>),
}

impl<T: Clone> SharedRuns<T> {
    /// Runs `read` for repository `id` now if nothing runs for it, otherwise joins the run
    /// queued behind the current one. Blocks; call it on a blocking thread.
    pub fn run(
        &self,
        id: RepoId,
        read: impl FnOnce() -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let joined = {
            let mut queued = lock(&self.queued);
            match queued.get_mut(&id) {
                None => {
                    queued.insert(id, None);
                    None
                }
                Some(next) => {
                    let starts_it = next.is_none();
                    let run = next.get_or_insert_with(|| {
                        Arc::new(Queued {
                            state: Mutex::new(QueuedState::Waiting),
                            changed: Condvar::new(),
                        })
                    });
                    Some((run.clone(), starts_it))
                }
            }
        };
        match joined {
            None => {
                let result = guarded(read);
                self.finish(id);
                result
            }
            Some((run, false)) => {
                let mut state = lock(&run.state);
                loop {
                    if let QueuedState::Done(result) = &*state {
                        return result.clone();
                    }
                    state = run.changed.wait(state).unwrap_or_else(|e| e.into_inner());
                }
            }
            Some((run, true)) => {
                let mut state = lock(&run.state);
                while matches!(*state, QueuedState::Waiting) {
                    state = run.changed.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                drop(state);
                let result = guarded(read);
                self.finish(id);
                *lock(&run.state) = QueuedState::Done(result.clone());
                run.changed.notify_all();
                result
            }
        }
    }

    /// The run for `id` ended: start the queued one, if any.
    fn finish(&self, id: RepoId) {
        let mut queued = lock(&self.queued);
        match queued.get_mut(&id).and_then(Option::take) {
            Some(next) => {
                *lock(&next.state) = QueuedState::Start;
                next.changed.notify_all();
            }
            None => {
                queued.remove(&id);
            }
        }
    }
}

/// Runs `read`, turning a panic into an error so the runs queued behind it still end.
fn guarded<T>(read: impl FnOnce() -> Result<T, CoreError>) -> Result<T, CoreError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read)).unwrap_or_else(|_| {
        Err(CoreError::new(
            ErrorKind::Internal,
            "A repository read stopped unexpectedly.",
        ))
    })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// How many callers wait on the run queued for `id` (0 if none is queued).
    fn waiting(runs: &SharedRuns<u32>, id: RepoId) -> usize {
        lock(&runs.queued)
            .get(&id)
            .and_then(|next| next.as_ref())
            .map_or(0, |run| Arc::strong_count(run) - 1)
    }

    #[test]
    fn calls_during_a_run_share_one_run_after_it() {
        let runs = SharedRuns::<u32>::default();
        let id = RepoId(1);
        let reads = Arc::new(AtomicU32::new(0));
        let (release, released) = mpsc::channel::<()>();
        let first = {
            let (runs, reads) = (runs.clone(), reads.clone());
            std::thread::spawn(move || {
                runs.run(id, || {
                    released.recv().unwrap();
                    Ok(reads.fetch_add(1, Ordering::SeqCst) + 1)
                })
            })
        };
        while lock(&runs.queued).get(&id).is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let later: Vec<_> = (0..3)
            .map(|_| {
                let (runs, reads) = (runs.clone(), reads.clone());
                std::thread::spawn(move || {
                    runs.run(id, || Ok(reads.fetch_add(1, Ordering::SeqCst) + 1))
                })
            })
            .collect();
        while waiting(&runs, id) < 3 {
            std::thread::sleep(Duration::from_millis(1));
        }
        release.send(()).unwrap();

        assert_eq!(first.join().unwrap().unwrap(), 1);
        for caller in later {
            assert_eq!(
                caller.join().unwrap().unwrap(),
                2,
                "they share the second run"
            );
        }
        assert_eq!(reads.load(Ordering::SeqCst), 2);
        assert!(lock(&runs.queued).is_empty(), "nothing is left behind");
    }

    #[test]
    fn a_panicking_read_is_an_error_and_the_next_call_runs() {
        let runs = SharedRuns::<u32>::default();
        let id = RepoId(1);
        let result = runs.run(id, || panic!("boom"));
        assert_eq!(result.unwrap_err().kind, ErrorKind::Internal);
        assert_eq!(runs.run(id, || Ok(7)).unwrap(), 7);
    }
}

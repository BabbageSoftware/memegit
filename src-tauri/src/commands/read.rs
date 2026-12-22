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

use crate::state::{AppState, Graph, RepoId};

/// How much of a repository's commit graph is known, and which graph that is.
#[derive(Serialize, specta::Type, Clone, Copy, Debug)]
pub struct GraphLength {
    /// The graph's number; see the `GraphProgress` event.
    pub generation: u32,
    /// Rows `0..known` can be read.
    pub known: u32,
    /// `known` will not grow.
    pub complete: bool,
    /// The walk stopped at the commit limit with older history left: the rows are the
    /// newest `known` commits. Only meaningful once `complete`.
    pub truncated: bool,
}

/// Rows of one generation of a repository's commit graph.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct GraphPage {
    /// The generation of the graph that answered; rows of an older one are stale.
    pub generation: u32,
    pub rows: Vec<GraphRow>,
}

/// Where a commit is in one generation of a repository's commit graph.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphIndex {
    /// The generation of the graph that answered.
    pub generation: u32,
    /// The commit's row; `None` when it is not among the rows known yet.
    pub index: Option<u32>,
    /// The walk reached the commit and stopped at the commit limit before loading it (a
    /// parent of a loaded commit, or a commit a reference points at). `false` for any
    /// other commit.
    pub past_limit: bool,
}

/// The rows of one generation of a repository's commit graph that match a search.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct GraphMatches {
    /// The generation of the graph that answered; rows of an older one are stale.
    pub generation: u32,
    /// Whether the walk was complete before the search: if not, rows it adds later
    /// were not searched.
    pub complete: bool,
    /// The graph stopped at the commit limit with older history left: only its newest
    /// `searched` commits were searched.
    pub truncated: bool,
    /// Rows searched.
    pub searched: u32,
    /// Matching rows, ascending.
    pub rows: Vec<u32>,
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

/// Graph rows `start..end`, clamped to the rows known, with the generation they belong to.
#[tauri::command]
pub async fn graph_rows(
    state: State<'_, AppState>,
    id: RepoId,
    start: u32,
    end: u32,
) -> Result<GraphPage, CoreError> {
    graph_rows_in(&state, id, start, end).await
}

async fn graph_rows_in(
    state: &AppState,
    id: RepoId,
    start: u32,
    end: u32,
) -> Result<GraphPage, CoreError> {
    let graph = live_graph(state, id)?;
    off_runtime(move || Ok(page(&graph, start, end))).await
}

/// The row of commit `oid` (a full 40-character id) in the current graph, if it is known yet.
#[tauri::command]
pub async fn graph_index_of(
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
) -> Result<GraphIndex, CoreError> {
    graph_index_of_in(&state, id, oid).await
}

async fn graph_index_of_in(
    state: &AppState,
    id: RepoId,
    oid: String,
) -> Result<GraphIndex, CoreError> {
    let graph = live_graph(state, id)?;
    off_runtime(move || Ok(index_of(&graph, &oid))).await
}

/// Whether repository `id`'s folder has disappeared. A tab whose folder is gone shows
/// only that, whenever it is shown: the `RepoGone` event comes once.
#[tauri::command]
pub fn repo_gone(state: State<'_, AppState>, id: RepoId) -> Result<bool, CoreError> {
    repo_gone_in(&state, id)
}

fn repo_gone_in(state: &AppState, id: RepoId) -> Result<bool, CoreError> {
    state.is_gone(id)
}

/// Repository `id`'s graph, unless its tab is closed or its folder is gone: then the
/// error every other command for it gives. Takes `session` and `gone`, then `graphs`,
/// one at a time; the store is read after every lock is released.
fn live_graph(state: &AppState, id: RepoId) -> Result<Arc<Graph>, CoreError> {
    state.repo(id)?;
    state.graph(id)
}

fn page(graph: &Graph, start: u32, end: u32) -> GraphPage {
    GraphPage {
        generation: graph.generation,
        rows: graph.store.rows(start, end),
    }
}

fn matches(graph: &Graph, query: &str) -> GraphMatches {
    // Read before searching: a walk complete then has every row in the search.
    let len = graph.store.len();
    GraphMatches {
        generation: graph.generation,
        complete: len.complete,
        truncated: len.complete && len.truncated,
        searched: len.known,
        rows: graph.store.search(query),
    }
}

fn index_of(graph: &Graph, oid: &str) -> GraphIndex {
    GraphIndex {
        generation: graph.generation,
        index: graph.store.index_of(oid),
        past_limit: graph.store.past_limit(oid),
    }
}

/// How many graph rows are known, whether the walk is complete, and the graph's generation.
#[tauri::command]
pub async fn graph_len(state: State<'_, AppState>, id: RepoId) -> Result<GraphLength, CoreError> {
    graph_len_in(&state, id)
}

fn graph_len_in(state: &AppState, id: RepoId) -> Result<GraphLength, CoreError> {
    let graph = live_graph(state, id)?;
    let len = graph.store.len();
    Ok(GraphLength {
        generation: graph.generation,
        known: len.known,
        complete: len.complete,
        truncated: len.truncated,
    })
}

/// Rows, ascending, whose message or author contains `query` (ignoring case), or whose
/// id starts with it (4 or more hexadecimal digits), with the generation they belong to.
#[tauri::command]
pub async fn graph_search(
    state: State<'_, AppState>,
    id: RepoId,
    query: String,
) -> Result<GraphMatches, CoreError> {
    graph_search_in(&state, id, query).await
}

async fn graph_search_in(
    state: &AppState,
    id: RepoId,
    query: String,
) -> Result<GraphMatches, CoreError> {
    let graph = live_graph(state, id)?;
    off_runtime(move || Ok(matches(&graph, &query))).await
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

/// Staged, unstaged and conflicted files, and the operation in progress. A repository
/// that configures a filter driver (Git LFS, say) is read with `git status`, with the
/// environment `git` children get.
#[tauri::command]
pub async fn status(
    state: State<'_, AppState>,
    runs: State<'_, StatusRuns>,
    id: RepoId,
) -> Result<Status, CoreError> {
    let repo = state.repo(id)?;
    let git = state.runner()?.git_status();
    let runs = runs.inner().clone();
    blocking(repo, move |repo| {
        runs.run(id, || status::status(&repo, &git))
    })
    .await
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
            log_entry: None,
        })?
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    /// A complete graph, generation `generation`, of a new repository with `messages`
    /// committed in order; returns it and the commit ids, newest first.
    fn graph_of(generation: u32, messages: &[&str]) -> (tempfile::TempDir, Graph, Vec<String>) {
        graph_limited(generation, messages, 1000)
    }

    /// [`graph_of`], holding at most `limit` commits.
    fn graph_limited(
        generation: u32,
        messages: &[&str],
        limit: u32,
    ) -> (tempfile::TempDir, Graph, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .current_dir(dir.path())
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["init", "-q", "-b", "main"]);
        for m in messages {
            git(&["commit", "-q", "--allow-empty", "-m", m]);
        }
        let oids: Vec<String> = git(&["rev-list", "HEAD"]).lines().map(Into::into).collect();
        let repo = Repo::open(dir.path()).unwrap();
        let store = memegit_core::graph::GraphStore::start(
            &repo,
            memegit_core::graph::GraphOptions::all(limit),
            |_| {},
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !store.len().complete {
            assert!(
                std::time::Instant::now() < deadline,
                "graph did not complete"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        let graph = Graph {
            generation,
            store,
            exact: false,
            limit,
        };
        (dir, graph, oids)
    }

    /// An app state with one open repository, `a`, whose folder is reported gone.
    fn gone_repo() -> (tempfile::TempDir, AppState, RepoId) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("a");
        std::fs::create_dir_all(&path).unwrap();
        let out = std::process::Command::new("git")
            .args(["-c", "commit.gpgsign=false", "init", "-q"])
            .current_dir(&path)
            .output()
            .unwrap();
        assert!(out.status.success());
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        let id = state.open(&path).unwrap().id;
        state.mark_gone(id);
        (dir, state, id)
    }

    fn is_missing(e: CoreError) {
        assert_eq!(e.kind, ErrorKind::NotARepo);
        assert!(e.message.contains("is missing"), "{}", e.message);
    }

    #[test]
    fn every_graph_command_on_a_gone_repository_gives_the_missing_folder_error() {
        let (_dir, state, id) = gone_repo();
        is_missing(graph_len_in(&state, id).unwrap_err());
        is_missing(tauri::async_runtime::block_on(graph_rows_in(&state, id, 0, 10)).unwrap_err());
        is_missing(
            tauri::async_runtime::block_on(graph_search_in(&state, id, "x".into())).unwrap_err(),
        );
        is_missing(
            tauri::async_runtime::block_on(graph_index_of_in(&state, id, "0".repeat(40)))
                .unwrap_err(),
        );
        // The same error the repository's other commands give.
        is_missing(state.repo(id).unwrap_err());
    }

    #[test]
    fn repo_gone_tells_whether_the_folder_is_gone() {
        let (_dir, state, id) = gone_repo();
        assert!(repo_gone_in(&state, id).unwrap());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(&path)
                .status()
                .unwrap()
                .success()
        );
        let other = state.open(&path).unwrap().id;
        assert!(!repo_gone_in(&state, other).unwrap());
        state.close(other).unwrap();
        assert_eq!(
            repo_gone_in(&state, other).unwrap_err().kind,
            ErrorKind::NotARepo
        );
    }

    #[test]
    fn graph_rows_carry_the_generation_that_answered() {
        let (_dir, graph, oids) = graph_of(7, &["one", "two", "three"]);
        let p = page(&graph, 1, 10);
        assert_eq!(p.generation, 7);
        let got: Vec<_> = p.rows.iter().map(|r| r.oid.as_str()).collect();
        assert_eq!(got, [oids[1].as_str(), oids[2].as_str()]);
    }

    #[test]
    fn graph_index_of_finds_a_commit_or_says_it_is_not_known() {
        let (_dir, graph, oids) = graph_of(3, &["one", "two", "three"]);
        assert_eq!(
            index_of(&graph, &oids[2]),
            GraphIndex {
                generation: 3,
                index: Some(2),
                past_limit: false,
            }
        );
        assert_eq!(index_of(&graph, &"0".repeat(40)).index, None);
        assert_eq!(index_of(&graph, "not an id").index, None);
        assert_eq!(index_of(&graph, &oids[0][..8]).index, None, "full ids only");
    }

    #[test]
    fn graph_index_of_says_when_a_commit_was_reached_past_the_limit() {
        // Newest first: oids[0] "three", oids[1] "two", oids[2] "one". Two loaded.
        let (_dir, graph, oids) = graph_limited(1, &["one", "two", "three"], 2);
        let past = index_of(&graph, &oids[2]);
        assert_eq!(
            (past.index, past.past_limit),
            (None, true),
            "the last row's parent"
        );
        let loaded = index_of(&graph, &oids[0]);
        assert_eq!((loaded.index, loaded.past_limit), (Some(0), false));
        assert!(
            !index_of(&graph, &"0".repeat(40)).past_limit,
            "never reached"
        );
    }

    #[test]
    fn graph_search_answers_with_the_generation_and_whether_the_walk_was_complete() {
        let (_dir, graph, _oids) = graph_of(5, &["fix one", "add two", "Fix three"]);
        assert_eq!(
            matches(&graph, "fix"),
            GraphMatches {
                generation: 5,
                complete: true,
                truncated: false,
                searched: 3,
                rows: vec![0, 2]
            }
        );
        assert!(matches(&graph, "").rows.is_empty());
    }

    #[test]
    fn a_search_of_a_graph_cut_at_its_limit_says_so() {
        let (_dir, graph, _oids) = graph_limited(1, &["fix one", "add two", "Fix three"], 2);
        assert_eq!(
            matches(&graph, "fix"),
            GraphMatches {
                generation: 1,
                complete: true,
                truncated: true,
                searched: 2,
                rows: vec![0]
            }
        );
    }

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

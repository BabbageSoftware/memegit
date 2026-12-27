//! Reading references, commits, diffs, status and the commit graph. A repository read
//! runs on a blocking thread with its own `Repo` handle, so the session lock is held only
//! to look the repository up. A graph read takes the tab's graph and reads its store after
//! every lock of the state is released; `graph_len` answers on the calling thread.
//!
//! None of these takes a write turn or files a step. The one file change they make
//! themselves is `status` removing the app's leftover interactive-rebase folder when no
//! operation is in progress. Ids and paths from the interface are checked by the core's
//! reads.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use memegit_core::graph::{
    self, GraphRow, GraphScope, HistoryPosition, HistoryQuery, RunCommit, RunTo,
};
use memegit_core::read::commits::{self, CommitDetails};
use memegit_core::read::diff::{self, FileDiff, WorktreeSide};
use memegit_core::read::forecast::{Forecast, ForecastKind};
use memegit_core::read::rebase_list::{self, RebaseFrom, RebaseList, RebaseStart};
use memegit_core::read::refs::{self, Refs};
use memegit_core::read::status::{self, Status};
use memegit_core::write::CancelToken;
use memegit_core::{CoreError, ErrorKind, Repo};
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::off_thread;
use crate::settings::GRAPH_COMMIT_LIMITS;
use crate::state::{AppState, Graph, RepoId};

/// A read whose thread stops before it answers.
const READ_STOPPED: &str = "A repository read stopped unexpectedly.";

/// How much of a repository's commit graph is known, and which graph that is.
#[derive(Serialize, specta::Type, Clone, Debug)]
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
    /// The scope the graph was built in.
    pub scope: GraphScope,
    /// The commit limit the graph was built with.
    pub limit: u32,
    /// `limit` is the tab's limit raised for this session, above the settings' limit. Left
    /// out when false.
    #[specta(optional)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub raised: bool,
    /// `user.email` when the graph started; `None` when Git has none.
    pub email: Option<String>,
}

/// The most rows one `graph_rows` answer holds: laying out rows holds the graph's read
/// lock, and costs more the more lines are alive. Five of the interface's pages.
pub const MAX_PAGE_ROWS: u32 = 1_000;

/// The most matches one `graph_search` answer holds.
pub const MAX_MATCHES: usize = 10_000;

/// Rows of one generation of a repository's commit graph.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct GraphPage {
    /// The generation of the graph that answered; rows of an older one are stale.
    pub generation: u32,
    /// The rows from the `start` asked for, in order.
    pub rows: Vec<GraphRow>,
    /// More rows were asked for than one answer holds ([`MAX_PAGE_ROWS`]): `rows` are the
    /// first of them, and the rest are to be asked for from `start + rows.length`. Left
    /// out when false.
    #[specta(optional)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capped: bool,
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
    /// The commit has no row because of the graph's scope; see `GraphStore::outside_scope`.
    pub outside_scope: bool,
    /// The graph that answered is complete but is being replaced by the exact walk (see
    /// `GraphStore::needs_exact`): a commit it has no row for may be in the next one.
    pub needs_exact: bool,
    /// The graph's walk had ended when this was read: a commit with no row is not in this
    /// graph. While it has not, a commit not walked yet has no row.
    pub complete: bool,
}

/// The commits a run takes in one generation of a repository's commit graph.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct GraphRun {
    /// The generation of the graph that answered; rows of an older one are stale.
    pub generation: u32,
    /// Newest first; see `memegit_core::graph::Run`.
    pub commits: Vec<RunCommit>,
    /// Whether it stopped at `MAX_RUN` commits (a target past `REACH` rows does not set it).
    pub capped: bool,
    /// Whether the graph's walk had ended when this was read. While it has not, commits not
    /// yet walked have no row, so an answer of fewer than two commits is not final.
    pub complete: bool,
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
    /// The search stopped at the most matches one answer holds ([`MAX_MATCHES`]): only
    /// the first `searched` rows were searched, and later ones may match too. Left out
    /// when false.
    #[specta(optional)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub capped: bool,
    /// The scope of the graph searched: its rows are the commits searched.
    pub scope: GraphScope,
    /// The commit limit the graph searched was built with: the N a cut history names.
    pub limit: u32,
}

/// One commit a search of the whole history found, with its row in the graph that answered.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct HistoryHit {
    /// The full id, in hexadecimal.
    pub oid: String,
    /// The message's first paragraph on one line, decoded lossily.
    pub summary: String,
    /// The author's name, decoded lossily.
    pub author: String,
    /// Author time, seconds since the Unix epoch.
    // `i32` only selects the TypeScript type `number`, as for `GraphRow::time`.
    #[specta(type = i32)]
    pub time: i64,
    /// The commit's row in the graph that answered; `None` when the graph has not loaded it.
    pub row: Option<u32>,
}

/// One page of a search of the whole history of a graph's scope.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct GraphHistory {
    /// The generation of the graph whose scope was searched and whose rows `row` names.
    pub generation: u32,
    /// The scope searched: the graph's.
    pub scope: GraphScope,
    /// The graph's commit limit: a match with no row is older than its newest `limit`.
    pub limit: u32,
    /// The matches after the `skip` asked for, newest first, at most [`graph::HISTORY_PAGE`].
    pub matches: Vec<HistoryHit>,
    /// Another match follows: the next page, from `skip + matches.length`, has one.
    pub more: bool,
}

/// How `graph_load_to` ended.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// The graph in place loads the commit, or will once its walk gets there.
    Loaded,
    /// The commit is older than the largest commit limit allows: nothing was raised.
    TooOld,
    /// The commit is no longer in the history of the tab's scope (its branch was deleted,
    /// say): nothing was raised.
    NotInHistory,
}

/// What `graph_load_to` did.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct GraphLoadTo {
    /// The graph now in place: replaced with a raised limit, or the one before when nothing
    /// was raised.
    pub length: GraphLength,
    /// How it ended.
    pub outcome: LoadOutcome,
    /// The largest commit limit allowed (`GRAPH_COMMIT_LIMITS`): the commits a graph can
    /// load at most, which `TooOld` is about.
    pub most: u32,
}

/// Where each of several commits is in one generation of a repository's commit graph.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct GraphIndexes {
    /// The generation of the graph that answered.
    pub generation: u32,
    /// The graph's walk had ended when this was read.
    pub complete: bool,
    /// Each commit's row, in the order asked; `None` for one with no row (yet).
    pub rows: Vec<Option<u32>>,
}

/// The most commits one `graph_indexes_of` asks about: two pages of a history search.
pub const MAX_INDEXES: usize = 2 * graph::HISTORY_PAGE;

/// HEAD, branches with their upstream counts, remote branches, tags and stashes.
#[tauri::command]
pub async fn refs_list(state: State<'_, AppState>, id: RepoId) -> Result<Refs, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, |repo| refs::list(&repo)).await
}

/// What a merge, rebase, cherry-pick, revert or reset of `rev` would do to the current
/// branch, worked out without running Git. `rev` is a full reference name or a full
/// commit id. A merge is forecast as the settings say it runs: fast-forwarding or not.
#[tauri::command]
pub async fn forecast(
    state: State<'_, AppState>,
    id: RepoId,
    kind: ForecastKind,
    rev: String,
) -> Result<Forecast, CoreError> {
    forecast_in(&state, id, kind, rev).await
}

/// The body of `forecast`, with the fast-forward setting as the app holds it now.
async fn forecast_in(
    state: &AppState,
    id: RepoId,
    kind: ForecastKind,
    rev: String,
) -> Result<Forecast, CoreError> {
    let repo = state.repo(id)?;
    let fast_forward = state.fast_forward();
    blocking(repo, move |repo| {
        memegit_core::read::forecast::forecast(&repo, kind, &rev, fast_forward)
    })
    .await
}

/// The commits an interactive rebase from `from` would rewrite, for its dialog; read on
/// demand, in-process, without the write turn.
#[tauri::command]
pub async fn rebase_list(
    state: State<'_, AppState>,
    id: RepoId,
    from: RebaseFrom,
) -> Result<RebaseList, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, move |repo| rebase_list::rebase_list(&repo, &from)).await
}

/// The commits of the current branch an interactive rebase can start from, newest first.
#[tauri::command]
pub async fn rebase_starts(
    state: State<'_, AppState>,
    id: RepoId,
) -> Result<Vec<RebaseStart>, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, |repo| rebase_list::rebase_starts(&repo)).await
}

/// One commit's message, people, parents and changed files. `oid` is a full 40-character id.
/// The core refuses any other text before reading.
#[tauri::command]
pub async fn commit_details(
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
) -> Result<CommitDetails, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, move |repo| commits::details(&repo, &oid)).await
}

/// The commit HEAD is at in repository `id`, as 40 hexadecimal digits; `None` when its
/// branch has no commits yet. One look at HEAD, on a blocking thread.
#[tauri::command]
pub async fn head_oid(state: State<'_, AppState>, id: RepoId) -> Result<Option<String>, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, |repo| commits::head_oid(&repo)).await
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

/// The body of `graph_rows`.
async fn graph_rows_in(
    state: &AppState,
    id: RepoId,
    start: u32,
    end: u32,
) -> Result<GraphPage, CoreError> {
    let graph = live_graph(state, id)?;
    off_thread(READ_STOPPED, move || Ok(page(&graph, start, end))).await
}

/// The row of commit `oid` (a full 40-character id) in the current graph, if it is known yet.
/// Text that is no known id answers with no row; it is not refused.
#[tauri::command]
pub async fn graph_index_of(
    state: State<'_, AppState>,
    id: RepoId,
    oid: String,
) -> Result<GraphIndex, CoreError> {
    graph_index_of_in(&state, id, oid).await
}

/// The body of `graph_index_of`.
async fn graph_index_of_in(
    state: &AppState,
    id: RepoId,
    oid: String,
) -> Result<GraphIndex, CoreError> {
    let graph = live_graph(state, id)?;
    off_thread(READ_STOPPED, move || Ok(index_of(&graph, &oid))).await
}

/// The commits of the run from commit `anchor` toward `to` in the current graph (full
/// ids), newest first, with the generation they belong to.
#[tauri::command]
pub async fn graph_run(
    state: State<'_, AppState>,
    id: RepoId,
    anchor: String,
    to: RunTo,
) -> Result<GraphRun, CoreError> {
    graph_run_in(&state, id, anchor, to).await
}

/// The body of `graph_run`.
async fn graph_run_in(
    state: &AppState,
    id: RepoId,
    anchor: String,
    to: RunTo,
) -> Result<GraphRun, CoreError> {
    // `live_graph`'s order: the repository (refused when gone), then its graph.
    let repo = state.repo(id)?;
    let graph = state.graph(id)?;
    off_thread(READ_STOPPED, move || run_of(&graph, &repo, &anchor, &to)).await
}

/// Whether repository `id`'s folder has disappeared. A tab whose folder is gone shows
/// only that, whenever it is shown: the `RepoGone` event comes once.
// Async, so it waits for the session and gone locks off the main (interface) thread.
#[tauri::command]
pub async fn repo_gone(app: AppHandle, id: RepoId) -> Result<bool, CoreError> {
    repo_gone_in(&app.state::<AppState>(), id)
}

/// The body of `repo_gone`.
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

/// Rows `start..end` of `graph`, at most `MAX_PAGE_ROWS`.
fn page(graph: &Graph, start: u32, end: u32) -> GraphPage {
    page_within(graph, start, end, MAX_PAGE_ROWS)
}

/// [`page`], at most `max` rows.
fn page_within(graph: &Graph, start: u32, end: u32, max: u32) -> GraphPage {
    let held = end.min(start.saturating_add(max));
    let rows = graph.store.rows(start, held);
    GraphPage {
        generation: graph.generation,
        capped: held < end && rows.len() as u32 == max,
        rows,
    }
}

/// The rows of `graph` matching `query`, at most `MAX_MATCHES`.
fn matches(graph: &Graph, query: &str) -> GraphMatches {
    matches_within(graph, query, MAX_MATCHES)
}

/// [`matches`], at most `max` matching rows.
fn matches_within(graph: &Graph, query: &str, max: usize) -> GraphMatches {
    // Read before searching: a walk complete then has every row in the search.
    let len = graph.store.len();
    let found = graph.store.search_capped(query, max);
    GraphMatches {
        generation: graph.generation,
        complete: len.complete,
        truncated: len.complete && len.truncated,
        searched: found.searched,
        rows: found.rows,
        capped: found.capped,
        scope: graph.scope,
        limit: graph.limit,
    }
}

/// The run from `anchor` toward `to` in `graph`, with whether the walk had ended first.
fn run_of(graph: &Graph, repo: &Repo, anchor: &str, to: &RunTo) -> Result<GraphRun, CoreError> {
    // Read before the run, as `matches` reads before searching: a walk that ends while the
    // run is read is reported as not complete (the interface asks again), never the other
    // way round. Read after, a walk ending in between would call an answer final that was
    // read from rows the walk had not finished.
    let complete = graph.store.len().complete;
    let run = graph::run(repo, &graph.store, anchor, to)?;
    Ok(GraphRun {
        generation: graph.generation,
        commits: run.commits,
        capped: run.capped,
        complete,
    })
}

/// Where commit `oid` is in `graph`, and why it has no row when it has none.
fn index_of(graph: &Graph, oid: &str) -> GraphIndex {
    // Read before the row, as `matches` reads before searching: a walk that ends in between
    // is reported as not complete, never the other way round.
    let complete = graph.store.len().complete;
    GraphIndex {
        complete,
        generation: graph.generation,
        index: graph.store.index_of(oid),
        past_limit: graph.store.past_limit(oid),
        outside_scope: graph.store.outside_scope(oid),
        needs_exact: !graph.exact && graph.store.needs_exact(),
    }
}

/// How many graph rows are known, whether the walk is complete, and the graph's generation.
#[tauri::command]
pub async fn graph_len(state: State<'_, AppState>, id: RepoId) -> Result<GraphLength, CoreError> {
    graph_len_in(&state, id)
}

/// The body of `graph_len`.
fn graph_len_in(state: &AppState, id: RepoId) -> Result<GraphLength, CoreError> {
    Ok(length(&*live_graph(state, id)?))
}

/// `graph`'s length now, with its generation, scope, limit and e-mail.
fn length(graph: &Graph) -> GraphLength {
    let len = graph.store.len();
    GraphLength {
        generation: graph.generation,
        known: len.known,
        complete: len.complete,
        truncated: len.truncated,
        scope: graph.scope,
        limit: graph.limit,
        raised: graph.raised,
        email: graph.email.clone(),
    }
}

/// Makes `scope` the scope of tab `id`'s graph: a new graph, one generation later, unless
/// `scope` is the one last asked for and `user.email` is as the graph has it (read again
/// for Mine, and when the graph has none). Mine without an e-mail changes nothing. Answers
/// with the graph now in place, before any of its rows are known; its progress follows as
/// `GraphProgress` events.
#[tauri::command]
pub async fn graph_set_scope(
    app: tauri::AppHandle,
    id: RepoId,
    scope: GraphScope,
) -> Result<GraphLength, CoreError> {
    // Off the async runtime's threads: it may open the repository to read `user.email`.
    super::repo::off_main(app, move |state| graph_set_scope_in(state, id, scope)).await
}

/// The body of `graph_set_scope`.
fn graph_set_scope_in(
    state: &AppState,
    id: RepoId,
    scope: GraphScope,
) -> Result<GraphLength, CoreError> {
    // A gone tab gives the missing-folder error, like every other graph command.
    state.repo(id)?;
    Ok(length(&*state.set_graph_scope(id, scope)?))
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

/// The body of `graph_search`.
async fn graph_search_in(
    state: &AppState,
    id: RepoId,
    query: String,
) -> Result<GraphMatches, CoreError> {
    let graph = live_graph(state, id)?;
    off_thread(READ_STOPPED, move || Ok(matches(&graph, &query))).await
}

/// Matches `skip..skip + 500`, newest first, of a search of the whole history of tab `id`'s
/// graph's scope for `query` (see `memegit_core::graph::search_history`): every commit, not
/// only the loaded ones, whose message, author name or e-mail contains `query` (taken
/// literally, ignoring case), or whose id starts with it (4 to 64 hexadecimal digits). Each
/// match says its row in the current graph, if it has one.
///
/// Runs as operation `op_id` (a UUID, checked by `AppState::op_begin`), which `op_cancel`
/// ends at once (`Cancelled`). A `query` holding NUL, or longer than
/// `memegit_core::graph::MAX_HISTORY_QUERY` bytes, is refused before anything is read. The
/// scope and e-mail are the graph's, never the interface's. Runs no Git and logs nothing.
#[tauri::command]
pub async fn graph_search_history(
    state: State<'_, AppState>,
    id: RepoId,
    query: String,
    skip: u32,
    op_id: String,
) -> Result<GraphHistory, CoreError> {
    graph_search_history_in(&state, id, query, skip, op_id).await
}

/// The body of `graph_search_history`.
async fn graph_search_history_in(
    state: &AppState,
    id: RepoId,
    query: String,
    skip: u32,
    op_id: String,
) -> Result<GraphHistory, CoreError> {
    // `live_graph`'s order: the repository (refused when gone), then its graph.
    let repo = state.repo(id)?;
    let graph = state.graph(id)?;
    let op = state.op_begin(&op_id)?;
    let cancel = op.cancel_token().clone();
    let result = off_thread(READ_STOPPED, move || {
        history_of(&graph, &repo, &query, skip, &cancel)
    })
    .await;
    drop(op);
    result
}

/// One page of the search of the whole history of `graph`'s scope for `query`, from match
/// `skip`, each match with its row in `graph`.
fn history_of(
    graph: &Graph,
    repo: &Repo,
    query: &str,
    skip: u32,
    cancel: &CancelToken,
) -> Result<GraphHistory, CoreError> {
    let question = HistoryQuery {
        text: query,
        scope: graph.scope,
        email: graph.email.as_deref(),
    };
    let page = graph::search_history(repo, question, skip as usize, graph::HISTORY_PAGE, cancel)?;
    let matches = page
        .matches
        .into_iter()
        .map(|m| HistoryHit {
            row: graph.store.index_of(&m.oid),
            oid: m.oid,
            summary: m.summary,
            author: m.author,
            time: m.time,
        })
        .collect();
    Ok(GraphHistory {
        generation: graph.generation,
        scope: graph.scope,
        limit: graph.limit,
        matches,
        more: page.more,
    })
}

/// Raises the commit limit of tab `id`'s graph for this session just enough to load commit
/// `oid` (a full 40-character id, refused otherwise without echoing it): the commit's place
/// in the walk of the tab's scope, plus one, and at least the smallest allowed limit. The graph is then
/// replaced, one generation later, and the tab's later graphs keep the raised limit until
/// it closes or the saved setting is changed; raising does not change the setting. A commit the walk does not reach within
/// the largest allowed limit (`GRAPH_COMMIT_LIMITS`) changes nothing and answers `TooOld`:
/// the graph never loads more than that; one no longer in the scope's history answers
/// `NotInHistory`. A commit the graph already loads changes nothing. A commit past one missing
/// from the repository is refused (`Io`, naming the missing commit): no limit loads it.
///
/// Runs as operation `op_id`, which `op_cancel` ends (`Cancelled`). Runs no Git.
#[tauri::command]
pub async fn graph_load_to(
    app: AppHandle,
    id: RepoId,
    oid: String,
    op_id: String,
) -> Result<GraphLoadTo, CoreError> {
    let state = app.state::<AppState>();
    let repo = state.repo(id)?;
    let graph = state.graph(id)?;
    let op = state.op_begin(&op_id)?;
    let cancel = op.cancel_token().clone();
    let most = *GRAPH_COMMIT_LIMITS.end();
    let result = super::repo::off_main(app.clone(), move |state| {
        load_to(state, id, &graph, &repo, &oid, most, &cancel)
    })
    .await;
    drop(op);
    result
}

/// The body of `graph_load_to`, on a blocking thread: `graph` is the tab's graph when it
/// was called, `most` the largest limit it may be raised to.
fn load_to(
    state: &AppState,
    id: RepoId,
    graph: &Graph,
    repo: &Repo,
    oid: &str,
    most: u32,
    cancel: &CancelToken,
) -> Result<GraphLoadTo, CoreError> {
    let least = *GRAPH_COMMIT_LIMITS.start();
    // The scope the next graph is built in: a scope change may still be on its way.
    let scope = state.graph_scope(id)?;
    let unchanged = |outcome| GraphLoadTo {
        length: length(graph),
        outcome,
        most,
    };
    let position = match graph::history_position(repo, scope, oid, most as usize, cancel)? {
        HistoryPosition::At(position) => position,
        HistoryPosition::PastMax => return Ok(unchanged(LoadOutcome::TooOld)),
        HistoryPosition::NotInHistory => return Ok(unchanged(LoadOutcome::NotInHistory)),
    };
    let needed = (position + 1).max(least);
    let graph = state.raise_graph_limit(id, needed)?;
    Ok(GraphLoadTo {
        length: length(&graph),
        outcome: LoadOutcome::Loaded,
        most,
    })
}

/// The rows of commits `oids` (full ids; any other text has no row) in tab `id`'s current
/// graph, in the order asked, for the marks of a history search's matches. At most
/// [`MAX_INDEXES`] ids; more are refused.
#[tauri::command]
pub async fn graph_indexes_of(
    state: State<'_, AppState>,
    id: RepoId,
    oids: Vec<String>,
) -> Result<GraphIndexes, CoreError> {
    graph_indexes_of_in(&state, id, oids).await
}

/// The body of `graph_indexes_of`.
async fn graph_indexes_of_in(
    state: &AppState,
    id: RepoId,
    oids: Vec<String>,
) -> Result<GraphIndexes, CoreError> {
    if oids.len() > MAX_INDEXES {
        return Err(CoreError::new(
            ErrorKind::Internal,
            "Too many commits asked about at once.",
        ));
    }
    let graph = live_graph(state, id)?;
    off_thread(READ_STOPPED, move || Ok(indexes_of(&graph, &oids))).await
}

/// Where each of `oids` is in `graph`.
fn indexes_of(graph: &Graph, oids: &[String]) -> GraphIndexes {
    let complete = graph.store.len().complete;
    GraphIndexes {
        generation: graph.generation,
        complete,
        rows: oids.iter().map(|oid| graph.store.index_of(oid)).collect(),
    }
}

/// One file's diff in commit `oid` against its first parent. `path` is repo-relative; the
/// core checks it by its text (`Repo::check_relative`) and `oid` by its shape before
/// reading.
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

/// One file's staged (HEAD to index) or unstaged (index to working tree) diff. The core
/// checks `path` by its text (`Repo::check_relative`) before reading.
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
/// environment `git` children get. Calls for one repository share runs (`StatusRuns`).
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
    /// The repositories with a run in progress, each with the run queued behind it.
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
    /// Where the queued run stands; its callers wait on `changed` for it to move.
    state: Mutex<QueuedState<T>>,
    /// Notified when `state` changes.
    changed: Condvar,
}

/// Where a queued run stands.
enum QueuedState<T> {
    /// The run before it is still in progress.
    Waiting,
    /// The run before ended: the caller that queued this run starts it.
    Start,
    /// The run ended with this result, which every caller that joined it gets.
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

/// Locks `mutex`; a lock poisoned by a panic is taken over, not passed on.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs a read off the async runtime's worker threads.
pub(crate) async fn blocking<T: Send + 'static>(
    repo: Repo,
    read: impl FnOnce(Repo) -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    off_thread(READ_STOPPED, move || read(repo)).await
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use memegit_core::graph::GraphOptions;

    use super::*;
    use crate::events::GraphProgress;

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
        graph_in(generation, messages, &[], GraphOptions::all(limit))
    }

    /// Runs `git args` in `dir` with a fixed identity; returns what it printed.
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = crate::test_git::git(dir)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .envs(crate::test_git::IDENTITY)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A new repository with `messages` committed in order on `main`, and `side`
    /// committed in order on a branch `side` made from `main`'s last commit, `main`
    /// checked out. A complete graph of it, generation `generation`, read with
    /// `options`; returns it and `main`'s commit ids, newest first.
    fn graph_in(
        generation: u32,
        messages: &[&str],
        side: &[&str],
        options: GraphOptions,
    ) -> (tempfile::TempDir, Graph, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| git(dir.path(), args);
        git(&["init", "-q", "-b", "main"]);
        for m in messages {
            git(&["commit", "-q", "--allow-empty", "-m", m]);
        }
        if !side.is_empty() {
            git(&["checkout", "-q", "-b", "side"]);
            for m in side {
                git(&["commit", "-q", "--allow-empty", "-m", m]);
            }
            git(&["checkout", "-q", "main"]);
        }
        let oids: Vec<String> = git(&["rev-list", "HEAD"]).lines().map(Into::into).collect();
        let repo = Repo::open_isolated(dir.path()).unwrap();
        let (limit, scope, email) = (options.limit, options.scope, options.email.clone());
        let priority = options.priority.clone();
        let store = memegit_core::graph::GraphStore::start(&repo, options, |_| {});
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
            raised: false,
            scope,
            email,
            priority,
        };
        (dir, graph, oids)
    }

    /// An app state with one open repository, `main` with two commits checked out and a
    /// branch `side` with one more, whose own `user.email` is `me@example.com`. Returns
    /// `side`'s commit too.
    fn open_branched() -> (tempfile::TempDir, AppState, RepoId, String) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["config", "user.email", "me@example.com"]);
        git(&path, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&path, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git(&path, &["checkout", "-q", "-b", "side"]);
        git(&path, &["commit", "-q", "--allow-empty", "-m", "three"]);
        git(&path, &["checkout", "-q", "main"]);
        let side = git(&path, &["rev-parse", "side"]);
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        let id = state.open(&path).unwrap().id;
        (dir, state, id, side)
    }

    #[test]
    fn forecast_of_a_merge_follows_the_fast_forward_setting() {
        let (_dir, state, id, side) = open_branched();
        let ask = || {
            tauri::async_runtime::block_on(forecast_in(
                &state,
                id,
                ForecastKind::Merge,
                "refs/heads/side".into(),
            ))
            .unwrap()
        };
        let Forecast::Adds { parents, joins } = ask() else {
            panic!("off by default: a merge commit");
        };
        assert_eq!((parents[1].as_str(), joins), (side.as_str(), 1));
        state.set_merge_fast_forward(true).unwrap();
        assert_eq!(
            ask(),
            Forecast::Moves {
                to: side,
                leaves: 0,
                joins: 1
            }
        );
    }

    /// An app state with one open repository, `a`, whose folder is reported gone.
    fn gone_repo() -> (tempfile::TempDir, AppState, RepoId) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap().join("a");
        std::fs::create_dir_all(&path).unwrap();
        let out = crate::test_git::git(&path)
            .args(["-c", "commit.gpgsign=false", "init", "-q"])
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
        is_missing(
            tauri::async_runtime::block_on(graph_run_in(
                &state,
                id,
                "0".repeat(40),
                RunTo::Row("0".repeat(40)),
            ))
            .unwrap_err(),
        );
        is_missing(graph_set_scope_in(&state, id, GraphScope::CurrentBranch).unwrap_err());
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
            crate::test_git::git(&path)
                .args(["init", "-q"])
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
                outside_scope: false,
                needs_exact: false,
                complete: true,
            }
        );
        assert_eq!(index_of(&graph, &"0".repeat(40)).index, None);
        assert_eq!(index_of(&graph, "not an id").index, None);
        assert_eq!(index_of(&graph, &oids[0][..8]).index, None, "full ids only");
    }

    #[test]
    fn graph_run_answers_with_the_generation() {
        let (dir, graph, oids) = graph_of(4, &["one", "two", "three"]);
        let repo = Repo::open_isolated(dir.path()).unwrap();
        let run = run_of(&graph, &repo, &oids[0], &RunTo::Row(oids[2].clone())).unwrap();
        assert_eq!(run.generation, 4);
        let got: Vec<_> = run.commits.iter().map(|c| c.oid.as_str()).collect();
        assert_eq!(got, [oids[0].as_str(), oids[1].as_str(), oids[2].as_str()]);
        assert!(!run.capped);
        // The graph's walk had ended: the answer is final. (A walk cannot be held open in
        // a test here, so only a finished one is asserted.)
        assert!(run.complete);
        assert!(run_of(&graph, &repo, "HEAD", &RunTo::Older(oids[0].clone())).is_err());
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
                rows: vec![0, 2],
                capped: false,
                scope: GraphScope::All,
                limit: 1000,
            }
        );
        assert!(matches(&graph, "").rows.is_empty());
    }

    #[test]
    fn a_search_stopped_at_its_most_matches_says_so_and_how_far_it_searched() {
        let msgs = ["fix one", "fix two", "add three", "fix four", "add five"];
        let (_dir, graph, _oids) = graph_of(2, &msgs);
        // Newest first: rows 1, 3 and 4 match.
        let found = matches_within(&graph, "fix", 2);
        assert_eq!(found.rows, vec![1, 3]);
        assert!(found.capped, "told it stopped, not a short answer");
        assert_eq!(
            found.searched, 4,
            "rows after the second match were not searched"
        );
        let all = matches_within(&graph, "fix", 3);
        assert_eq!(
            (all.rows, all.capped, all.searched),
            (vec![1, 3, 4], false, 5)
        );
        let json = serde_json::to_value(matches_within(&graph, "fix", 9)).unwrap();
        assert!(json.get("capped").is_none(), "left out when false");
    }

    /// A complete graph of `n` commits on `main`, made at once with `git fast-import`,
    /// whose messages are `fix N` (N from 0, oldest first).
    fn graph_of_many(n: usize) -> (tempfile::TempDir, Graph) {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        let mut stream = String::new();
        for i in 0..n {
            let message = format!("fix {i}\n");
            stream.push_str(&format!(
                "commit refs/heads/main\ncommitter T <t@example.com> {} +0000\ndata {}\n{message}\n",
                1_700_000_000 + i,
                message.len()
            ));
        }
        let mut child = crate::test_git::git(dir.path())
            .args(["fast-import", "--quiet"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), stream.as_bytes()).unwrap();
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        let repo = Repo::open_isolated(dir.path()).unwrap();
        let options = GraphOptions::all(100_000);
        let (limit, scope, email) = (options.limit, options.scope, options.email.clone());
        let priority = options.priority.clone();
        let store = memegit_core::graph::GraphStore::start(&repo, options, |_| {});
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !store.len().complete {
            assert!(
                std::time::Instant::now() < deadline,
                "graph did not complete"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        let graph = Graph {
            generation: 1,
            store,
            exact: false,
            limit,
            raised: false,
            scope,
            email,
            priority,
        };
        (dir, graph)
    }

    /// With the real caps: a rows answer holds at most `MAX_PAGE_ROWS` and says so; a
    /// search holds at most `MAX_MATCHES` and says how far it searched.
    #[test]
    fn the_real_caps_hold_and_are_told() {
        let n = MAX_MATCHES + 500;
        let (_dir, graph) = graph_of_many(n);
        let known = graph.store.len().known;
        assert_eq!(known as usize, n);
        let held = page(&graph, 0, 5_000);
        assert_eq!(held.rows.len(), MAX_PAGE_ROWS as usize);
        assert!(held.capped);
        let found = matches(&graph, "fix");
        assert_eq!(found.rows.len(), MAX_MATCHES);
        assert!(found.capped);
        assert!(found.searched < known, "{} of {known}", found.searched);
        assert_eq!(
            found.searched as usize, MAX_MATCHES,
            "every row matches: it stopped there"
        );
    }

    #[test]
    fn a_page_asked_for_past_its_most_rows_says_so() {
        let (_dir, graph, _oids) = graph_of(1, &["a", "b", "c", "d", "e"]);
        let held = page_within(&graph, 1, 5, 2);
        assert_eq!(held.rows.len(), 2);
        assert!(held.capped, "the rest is to be asked for, not missing");
        let whole = page_within(&graph, 1, 5, 4);
        assert_eq!((whole.rows.len(), whole.capped), (4, false));
        let past_end = page_within(&graph, 3, 50, 4);
        assert_eq!((past_end.rows.len(), past_end.capped), (2, false));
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
                rows: vec![0],
                capped: false,
                scope: GraphScope::All,
                limit: 2,
            }
        );
    }

    #[test]
    fn graph_len_says_the_scope_the_limit_and_the_email() {
        let (_dir, state, id, _) = open_branched();
        let len = graph_len_in(&state, id).unwrap();
        assert_eq!(
            (len.generation, len.scope, len.limit, len.email.as_deref()),
            (0, GraphScope::All, 1000, Some("me@example.com"))
        );
        state.set_graph_commit_limit(100).unwrap();
        state.set_graph_scope(id, GraphScope::Mine).unwrap();
        let len = graph_len_in(&state, id).unwrap();
        assert_eq!(
            (len.generation, len.scope, len.limit, len.email.as_deref()),
            (2, GraphScope::Mine, 100, Some("me@example.com"))
        );
    }

    /// The id every history search test runs its operation as.
    const OP: &str = "3f2b8c1e-7a4d-4e9b-9c2a-1b5d6e7f8a90";

    /// An app state with one open repository of `n` commits on `main` (`"c <i>"`, one
    /// second apart, written with one `git fast-import`), the commit limit 100. Returns
    /// the ids, oldest first.
    fn open_long(n: usize) -> (tempfile::TempDir, AppState, RepoId, Vec<String>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        git(&path, &["init", "-q", "-b", "main"]);
        let mut stream = String::new();
        for i in 0..n {
            let msg = format!("c {i}");
            let at = 1_700_000_000 + i;
            stream += &format!(
                "commit refs/heads/main\nmark :{}\nauthor T <t@example.com> {at} +0000\n\
                 committer T <t@example.com> {at} +0000\ndata {}\n{msg}\n",
                i + 1,
                msg.len()
            );
            if i > 0 {
                stream += &format!("from :{i}\n");
            }
            stream += "\n";
        }
        let mut child = crate::test_git::git(&path)
            .args(["fast-import", "--quiet"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write as _;
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stream.as_bytes())
            .unwrap();
        assert!(child.wait().unwrap().success());
        let mut ids: Vec<String> = git(&path, &["rev-list", "main"])
            .lines()
            .map(Into::into)
            .collect();
        ids.reverse();
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        state.set_graph_commit_limit(100).unwrap();
        let id = state.open(&path).unwrap().id;
        complete_graph(&state, id);
        (dir, state, id, ids)
    }

    /// Waits until tab `id`'s graph in place is complete; returns it.
    fn complete_graph(state: &AppState, id: RepoId) -> Arc<Graph> {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        loop {
            if let Ok(graph) = state.graph(id)
                && graph.store.len().complete
            {
                return graph;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "graph did not complete"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// A history search of tab `id` as the interface asks for it.
    fn search_history_of(
        state: &AppState,
        id: RepoId,
        query: &str,
        skip: u32,
    ) -> Result<GraphHistory, CoreError> {
        tauri::async_runtime::block_on(graph_search_history_in(
            state,
            id,
            query.into(),
            skip,
            OP.into(),
        ))
    }

    #[test]
    fn a_history_search_finds_commits_past_the_limit_and_says_which_have_rows() {
        let (_dir, state, id, ids) = open_long(150);
        let graph = complete_graph(&state, id);
        assert_eq!(graph.limit, 100);
        let found = search_history_of(&state, id, "c 1", 0).unwrap();
        assert_eq!(
            (found.generation, found.scope, found.limit),
            (graph.generation, GraphScope::All, 100)
        );
        // "c 1", "c 10".."c 19", "c 100".."c 149": 61 commits, newest first.
        assert_eq!(found.matches.len(), 61);
        assert!(!found.more);
        let newest = &found.matches[0];
        assert_eq!(
            (newest.oid.as_str(), newest.summary.as_str()),
            (ids[149].as_str(), "c 149")
        );
        assert_eq!(newest.row, Some(0), "loaded");
        let oldest = found.matches.last().unwrap();
        assert_eq!(
            (oldest.oid.as_str(), oldest.row),
            (ids[1].as_str(), None),
            "past the limit"
        );
        let by_id = search_history_of(&state, id, &ids[0][..12], 0).unwrap();
        assert_eq!(by_id.matches.len(), 1);
        assert_eq!(by_id.matches[0].oid, ids[0]);
        // The operation ended with the search: its id can be used again.
        assert!(state.op_begin(OP).is_ok());
    }

    #[test]
    fn a_history_search_refuses_what_it_cannot_take() {
        let (_dir, state, id, _ids) = open_long(3);
        for query in ["a\0b".to_string(), "x".repeat(1025)] {
            let e = search_history_of(&state, id, &query, 0).unwrap_err();
            assert_eq!(e.kind, ErrorKind::SearchTextRefused, "{}", e.message);
        }
        let e = tauri::async_runtime::block_on(graph_search_history_in(
            &state,
            id,
            "c".into(),
            0,
            "not a uuid".into(),
        ))
        .unwrap_err();
        assert_eq!(e.kind, ErrorKind::Internal);
        // An operation of that id already running: refused, and it runs on.
        let running = state.op_begin(OP).unwrap();
        assert_eq!(
            search_history_of(&state, id, "c", 0).unwrap_err().kind,
            ErrorKind::Busy
        );
        drop(running);
        assert!(
            search_history_of(&state, id, "", 0)
                .unwrap()
                .matches
                .is_empty()
        );
        state.close(id).unwrap();
        assert_eq!(
            search_history_of(&state, id, "c", 0).unwrap_err().kind,
            ErrorKind::NotARepo
        );
    }

    #[test]
    fn a_history_search_is_ended_by_op_cancel() {
        let (_dir, state, id, _ids) = open_long(3);
        let graph = state.graph(id).unwrap();
        let repo = state.repo(id).unwrap();
        let op = state.op_begin(OP).unwrap();
        state.op_cancel(OP);
        let e = history_of(&graph, &repo, "c", 0, op.cancel_token()).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Cancelled);
    }

    #[test]
    fn a_history_search_searches_the_graphs_scope() {
        let (_dir, state, id, side) = open_branched();
        complete_graph(&state, id);
        let all = search_history_of(&state, id, "three", 0).unwrap();
        assert_eq!(all.matches.len(), 1);
        assert_eq!(all.matches[0].oid, side);
        state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        complete_graph(&state, id);
        let current = search_history_of(&state, id, "three", 0).unwrap();
        assert_eq!(current.scope, GraphScope::CurrentBranch);
        assert!(current.matches.is_empty(), "side is not the current branch");
    }

    #[test]
    fn loading_up_to_a_commit_raises_the_limit_for_this_session_only() {
        let (_dir, state, id, ids) = open_long(150);
        let graph = complete_graph(&state, id);
        let repo = state.repo(id).unwrap();
        let cancel = CancelToken::new();
        // ids[20] is the 130th newest: position 129.
        let loaded = load_to(&state, id, &graph, &repo, &ids[20], 100_000, &cancel).unwrap();
        assert_eq!(loaded.outcome, LoadOutcome::Loaded);
        assert_eq!(loaded.length.limit, 130, "just enough");
        assert!(loaded.length.raised, "said to be raised for this session");
        assert_eq!(loaded.length.generation, graph.generation + 1);
        let raised = complete_graph(&state, id);
        assert!(raised.store.index_of(&ids[20]).is_some());
        assert!(raised.store.index_of(&ids[19]).is_none());
        assert_eq!(
            state.graph_commit_limit(),
            100,
            "the setting is not changed"
        );
        // Later graphs of the tab keep the raised limit.
        state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        assert_eq!(complete_graph(&state, id).limit, 130);
        // A commit already loaded changes nothing.
        let again = load_to(&state, id, &raised, &repo, &ids[100], 100_000, &cancel).unwrap();
        assert_eq!(again.length.limit, 130);
        assert_eq!(again.outcome, LoadOutcome::Loaded);
        // A new saved limit is the person's latest choice: the raise goes.
        state.set_graph_commit_limit(110).unwrap();
        let after = complete_graph(&state, id);
        assert_eq!((after.limit, after.raised), (110, false));
        assert!(!length(&after).raised);
    }

    #[test]
    fn a_commit_no_longer_in_the_history_is_said_to_be_so() {
        let (dir, state, id, side) = open_branched();
        let path = dir.path().canonicalize().unwrap();
        let graph = complete_graph(&state, id);
        let repo = state.repo(id).unwrap();
        let cancel = CancelToken::new();
        git(&path, &["branch", "-D", "side"]);
        let gone = load_to(&state, id, &graph, &repo, &side, 100_000, &cancel).unwrap();
        assert_eq!(gone.outcome, LoadOutcome::NotInHistory);
        assert_eq!(gone.length.generation, graph.generation, "nothing replaced");
    }

    #[test]
    fn graph_index_of_says_whether_the_walk_had_ended() {
        let (_dir, graph, oids) = graph_of(1, &["one"]);
        assert!(index_of(&graph, &oids[0]).complete);
        let (_dir, state, id, ids) = open_long(3);
        complete_graph(&state, id);
        let found = tauri::async_runtime::block_on(graph_indexes_of_in(
            &state,
            id,
            vec![ids[2].clone(), "not an id".into(), ids[0].clone()],
        ))
        .unwrap();
        assert_eq!(found.rows, [Some(0), None, Some(2)]);
        assert!(found.complete);
        let many = vec![ids[0].clone(); MAX_INDEXES + 1];
        let e = tauri::async_runtime::block_on(graph_indexes_of_in(&state, id, many)).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Internal);
    }

    #[test]
    fn a_commit_past_the_largest_limit_is_not_loaded() {
        let (_dir, state, id, ids) = open_long(150);
        let graph = complete_graph(&state, id);
        let repo = state.repo(id).unwrap();
        let cancel = CancelToken::new();
        // With 120 as the largest limit, the 150th newest is too old.
        let refused = load_to(&state, id, &graph, &repo, &ids[0], 120, &cancel).unwrap();
        assert_eq!((refused.outcome, refused.most), (LoadOutcome::TooOld, 120));
        assert_eq!(
            (refused.length.generation, refused.length.limit),
            (graph.generation, 100),
            "nothing replaced"
        );
        let Err(e) = state.raise_graph_limit(id, 100_001) else {
            panic!("a limit past the largest is refused");
        };
        assert_eq!(e.kind, ErrorKind::Internal);
        let e = load_to(&state, id, &graph, &repo, "not an id\u{202e}", 120, &cancel).unwrap_err();
        assert_eq!(e.kind, ErrorKind::Internal);
        assert!(
            !e.message.contains("not an id"),
            "not echoed: {}",
            e.message
        );
    }

    #[test]
    fn graph_set_scope_answers_with_the_new_graph() {
        let (_dir, state, id, _) = open_branched();
        let len = graph_set_scope_in(&state, id, GraphScope::CurrentBranch).unwrap();
        assert_eq!(
            (len.generation, len.scope, len.limit, len.email.as_deref()),
            (1, GraphScope::CurrentBranch, 1000, Some("me@example.com"))
        );
        // The scope last asked for again: the same graph.
        let again = graph_set_scope_in(&state, id, GraphScope::CurrentBranch).unwrap();
        assert_eq!(
            (again.generation, again.scope),
            (1, GraphScope::CurrentBranch)
        );
        state.close(id).unwrap();
        assert_eq!(
            graph_set_scope_in(&state, id, GraphScope::All)
                .unwrap_err()
                .kind,
            ErrorKind::NotARepo
        );
    }

    #[test]
    fn graph_index_of_says_when_the_exact_walk_replaces_the_graph() {
        // A tagged parent newer than its child: the streaming walk needs the exact order.
        let dir = tempfile::tempdir().unwrap();
        let at = |args: &[&str], seconds: i64| {
            let date = format!("{seconds} +0000");
            let out = crate::test_git::git(dir.path())
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .env("GIT_AUTHOR_NAME", "T")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "T")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .env("GIT_AUTHOR_DATE", &date)
                .env("GIT_COMMITTER_DATE", &date)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
        };
        let t = 1_700_000_000;
        at(&["init", "-q", "-b", "main"], t);
        at(&["commit", "-q", "--allow-empty", "-m", "A"], t + 100);
        at(&["tag", "a"], t);
        at(&["commit", "-q", "--allow-empty", "-m", "B"], t + 50);
        at(&["commit", "-q", "--allow-empty", "-m", "C"], t + 200);
        let repo = Repo::open_isolated(dir.path()).unwrap();
        for exact in [false, true] {
            let options = GraphOptions::all(1000);
            let store = if exact {
                memegit_core::graph::GraphStore::start_exact(&repo, options.clone(), |_| {})
            } else {
                memegit_core::graph::GraphStore::start(&repo, options.clone(), |_| {})
            };
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while !store.len().complete {
                assert!(
                    std::time::Instant::now() < deadline,
                    "graph did not complete"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            let graph = Graph {
                generation: 1,
                store,
                exact,
                limit: options.limit,
                raised: false,
                scope: options.scope,
                email: None,
                priority: Vec::new(),
            };
            let answer = index_of(&graph, &"0".repeat(40));
            assert_eq!(answer.index, None);
            assert_eq!(answer.needs_exact, !exact, "exact: {exact}");
        }
    }

    #[test]
    fn graph_index_of_says_when_the_scope_left_a_commit_out() {
        // `main`: oids[0] "three", oids[1] "two", oids[2] "one"; two loaded. `side` holds
        // "four" on top of "three".
        let options = GraphOptions {
            limit: 2,
            scope: GraphScope::CurrentBranch,
            email: None,
            priority: Vec::new(),
        };
        let (dir, graph, oids) = graph_in(1, &["one", "two", "three"], &["four"], options);
        let side = git(dir.path(), &["rev-parse", "side"]);
        assert_eq!(
            index_of(&graph, &side),
            GraphIndex {
                generation: 1,
                index: None,
                past_limit: false,
                outside_scope: true,
                needs_exact: false,
                complete: true,
            }
        );
        let past = index_of(&graph, &oids[2]);
        assert_eq!(
            (past.index, past.past_limit, past.outside_scope),
            (None, true, false)
        );
        let loaded = index_of(&graph, &oids[0]);
        assert_eq!((loaded.index, loaded.outside_scope), (Some(0), false));

        // In `All` nothing is left out by the scope.
        let (dir, graph, _) = graph_in(1, &["one"], &["two"], GraphOptions::all(1000));
        let side = git(dir.path(), &["rev-parse", "side"]);
        let found = index_of(&graph, &side);
        assert_eq!((found.index, found.outside_scope), (Some(0), false));
    }

    #[test]
    fn a_search_says_the_scope_it_searched() {
        let options = GraphOptions {
            limit: 1000,
            scope: GraphScope::CurrentBranch,
            email: None,
            priority: Vec::new(),
        };
        let (_dir, graph, _) = graph_in(4, &["fix one", "add two"], &["fix three"], options);
        assert_eq!(
            matches(&graph, "fix"),
            GraphMatches {
                generation: 4,
                complete: true,
                truncated: false,
                searched: 2,
                rows: vec![1],
                capped: false,
                scope: GraphScope::CurrentBranch,
                limit: 1000,
            }
        );
    }

    #[test]
    fn every_progress_event_carries_its_graphs_scope_limit_and_email() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().canonicalize().unwrap();
        git(&path, &["init", "-q", "-b", "main"]);
        git(&path, &["config", "user.email", "me@example.com"]);
        git(&path, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        let (tx, rx) = mpsc::channel();
        state.on_graph_progress(move |id, generation, len, inputs| {
            let _ = tx.send(GraphProgress::new(id, generation, len, inputs));
        });
        let id = state.open(&path).unwrap().id;
        state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        state.set_graph_commit_limit(100).unwrap();
        state.set_graph_scope(id, GraphScope::Mine).unwrap();
        let expected = [
            (GraphScope::All, 1000),
            (GraphScope::CurrentBranch, 1000),
            (GraphScope::CurrentBranch, 100),
            (GraphScope::Mine, 100),
        ];
        loop {
            let event = rx
                .recv_timeout(Duration::from_secs(30))
                .expect("the last graph completes");
            assert_eq!(event.id, id);
            let (scope, limit) = expected[event.generation as usize];
            assert_eq!(
                (event.scope, event.limit, event.email.as_deref()),
                (scope, limit, Some("me@example.com")),
                "generation {}",
                event.generation
            );
            if event.generation == 3 && event.complete {
                break;
            }
        }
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

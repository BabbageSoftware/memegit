//! What the app holds between commands: the located Git, the settings, and the open tabs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use perseus_core::github::GithubAccount;
use perseus_core::github::pull_list::PullAnswer;
use perseus_core::github::pulls::{GithubRepo, OpenPull};
use perseus_core::graph::{GraphLen, GraphOptions, GraphScope, GraphStore, priority_glob};
use perseus_core::oplog::{OpLog, OpLogEntry};
use perseus_core::platform::GitLocation;
use perseus_core::prompt::{PromptHub, PromptRequest};
use perseus_core::terminal::{OUTPUT_WINDOW, OutputWindow, TermSession};
use perseus_core::watch::{ChangeScope, Watcher};
use perseus_core::write::remote_ops::PullMode;
use perseus_core::write::{CancelToken, EnvSource, FastForward, GitRunner, RepoWriter};
use perseus_core::{CoreError, ErrorKind, HeadState, Repo, Result, is_branch_name};
use serde::{Deserialize, Serialize};

use crate::settings::{self, Settings, Theme};

/// How many recent repositories the settings remember.
const RECENT_LIMIT: usize = 10;

/// Said when a session change could not be saved; the next change tries again.
const SETTINGS_UNSAVED: &str = "Your open tabs and recent repositories could not be saved. \
                                GitPerseus keeps them for this run and tries again the next time \
                                a tab opens or closes or a setting changes.";

/// Said once when the settings file is there and cannot be read.
const SETTINGS_UNREADABLE: &str = "Settings could not be read, so this run uses the defaults \
                                   and saves nothing. Your settings file is unchanged.";

/// The interface's handle for an open repository. Issued on open; never reused.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RepoId(pub u32);

/// An open repository as the tab bar shows it.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct RepoInfo {
    /// The tab's handle, issued when the tab opened.
    pub id: RepoId,
    /// The tab's title: the last part of the tab's folder path (the whole path when it has
    /// none), as the person's disk names it (a part that is not UTF-8 becomes U+FFFD).
    pub name: String,
    /// The working tree's root, as the settings save it (a part that is not UTF-8
    /// becomes U+FFFD).
    pub path: String,
    /// `None` when HEAD has never been read: a tab whose folder could not be reached at
    /// launch. A gone tab keeps the last HEAD read.
    pub head: Option<HeadState>,
}

/// The open tabs, as `session_restore` answers.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct SessionState {
    /// The tabs in tab order, gone ones included.
    pub tabs: Vec<RepoInfo>,
    /// Index into `tabs`; 0 when there are none. `u32`: the bindings refuse `usize`.
    pub active: u32,
    /// The recent repositories' working tree paths, most recently opened first.
    pub recent: Vec<String>,
    /// Saved tab paths that exist and are no longer repositories: their tabs were
    /// removed, and they left the recent list. Only in the first answer of a run.
    pub dropped: Vec<String>,
    /// Sentences to tell once: what happened to saved tabs at launch, one each (a tab kept
    /// as a gone tab because its folder could not be reached, a volume not mounted, say;
    /// a removed tab is told only through `dropped`), and that the settings could not be
    /// read or saved.
    pub notices: Vec<String>,
    /// Grows by one with every answer, in the order the session reached the state it
    /// describes: an answer with a lower `seq` than one already applied is older.
    pub seq: u32,
}

/// An open repository's commit graph. `generation` counts from 0 and goes up by one each
/// time the graph is replaced, so the interface can drop pages of a replaced graph.
pub struct Graph {
    /// This graph's number among the tab's graphs (see above).
    pub generation: u32,
    /// The commit rows and their layout, filled in as the walk goes.
    pub store: GraphStore,
    /// Read with the exact walk: this repository's commit times are out of order enough
    /// that the streaming walk could not lay it out, so every later graph is exact too.
    pub exact: bool,
    /// The most commits it holds: the settings' limit when it started, or the tab's raised
    /// limit when that was larger.
    pub limit: u32,
    /// `limit` is the tab's limit raised for this session (`AppState::raise_graph_limit`),
    /// above the settings' limit.
    pub raised: bool,
    /// The scope it was built in.
    pub scope: GraphScope,
    /// `user.email` when it started.
    pub email: Option<String>,
    /// The repository's priority branches when it started, most significant first. Only
    /// the tests read it.
    #[cfg(test)]
    pub priority: Vec<String>,
}

/// What a graph was started with, as each of its progress reports gives it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GraphInputs {
    /// The scope the graph is built in.
    pub scope: GraphScope,
    /// The most commits it holds.
    pub limit: u32,
    /// `limit` is the tab's limit raised for this session, above the settings' limit.
    pub raised: bool,
    /// `user.email` as read in-process when the graph started, trimmed; `None` when unset,
    /// empty or unreadable.
    pub email: Option<String>,
}

/// Every open tab's graph, and the first graphs being started.
#[derive(Default)]
struct Graphs {
    /// Each open tab's graph, once its first one is in place.
    slots: HashMap<RepoId, GraphSlot>,
    /// Tabs whose first graph (generation 0) is starting, and whether it has already
    /// completed.
    starting: HashMap<RepoId, bool>,
    /// Tabs in `starting` whose references changed meanwhile: the graph is replaced once
    /// it is in place.
    refs_starting: HashSet<RepoId>,
}

impl Graphs {
    /// Graph `generation` of `id` completed. Returns whether to replace it, and if so
    /// whether with an exact graph. A graph still starting has its completion kept for
    /// when it is put in place; one never put in place (superseded, closed or gone) has
    /// it ignored.
    fn completed(&mut self, id: RepoId, generation: u32) -> Option<bool> {
        match self.slots.get_mut(&id) {
            Some(slot) if slot.latest != generation => None,
            Some(slot) if slot.starting => {
                slot.completed_early = true;
                None
            }
            Some(slot) if slot.graph.generation == generation => slot.completed(id),
            Some(_) => None,
            None => {
                if generation == 0
                    && let Some(early) = self.starting.get_mut(&id)
                {
                    *early = true;
                }
                None
            }
        }
    }
}

/// An open tab's current graph and what is under way for it.
struct GraphSlot {
    /// The graph in place: the one `AppState::graph` hands out.
    graph: Arc<Graph>,
    /// The latest generation decided on; above `graph.generation` while its store starts.
    latest: u32,
    /// Graph `latest` is starting and not yet in place.
    starting: bool,
    /// Graph `latest` completed before it was put in place.
    completed_early: bool,
    /// The replacements reference changes asked for.
    refresh: Refresh,
    /// The tab's scope: the one last asked for. Every graph started for the tab is built
    /// in it.
    scope: GraphScope,
    /// The commit limit this tab's graphs were raised to for this session (see
    /// [`AppState::raise_graph_limit`]): every graph started for the tab holds this many
    /// commits while it is above the settings' limit. `None` until raised, and again once
    /// the settings' limit is changed; never saved.
    raised: Option<u32>,
}

impl GraphSlot {
    /// The slot of a tab's first graph `graph`, in place with nothing under way, in the
    /// graph's scope.
    fn new(graph: Arc<Graph>) -> Self {
        Self {
            latest: graph.generation,
            scope: graph.scope,
            graph,
            starting: false,
            completed_early: false,
            refresh: Refresh::default(),
            raised: None,
        }
    }

    /// Whether the next graph must be exact: once a graph needed it, every later one does.
    fn exact(&self) -> bool {
        self.graph.exact || self.graph.store.needs_exact()
    }

    /// The current graph completed; called once per graph put in place. Returns whether
    /// to replace it, and if so whether with an exact graph: an exact one if the
    /// streaming walk found commit times too far out of order, else one for a reference
    /// change that arrived meanwhile.
    fn completed(&mut self, id: RepoId) -> Option<bool> {
        if let Some(e) = self.graph.store.error() {
            eprintln!(
                "perseus: the graph of repository {} stopped early: {} {}",
                id.0,
                e.message,
                e.detail.unwrap_or_default()
            );
        }
        if !self.graph.exact && self.graph.store.needs_exact() {
            return Some(true);
        }
        if self.refresh.queued {
            self.refresh.queued = false;
            return Some(self.exact());
        }
        self.refresh.in_flight = false;
        None
    }
}

/// Replacements made because the references changed.
#[derive(Default)]
struct Refresh {
    /// The current graph was started for a reference change and is still walking.
    in_flight: bool,
    /// Another reference change arrived meanwhile.
    queued: bool,
}

/// Receives graph progress: repository, graph generation, rows known, and what the graph
/// was started with.
type GraphListener = Box<dyn Fn(RepoId, u32, GraphLen, &GraphInputs) + Send + Sync>;

/// Hears that a repository's timeline of steps changed.
type StepsListener = Box<dyn Fn(RepoId) + Send + Sync>;
/// Who hears which submodules a step left behind, with the tab.
type BehindListener = Box<dyn Fn(RepoId, Vec<String>) + Send + Sync>;

/// Hears that the tabs, the active tab, or a tab's folder changed.
type SessionListener = Box<dyn Fn() + Send + Sync>;

/// Shared state behind every command.
pub struct AppState {
    /// Where `settings.json` lives; `None` in measurement mode, which never reads
    /// or writes it.
    config_dir: Option<PathBuf>,
    /// The app's local data folder, which never roams between machines (set at launch with
    /// [`AppState::with_local_data_dir`]); `None` until then, and the settings folder is
    /// used in its place. Only the SSH key folder's place reads it
    /// ([`perseus_core::platform::key_parent`]; macOS keeps the key by the settings).
    local_data_dir: Option<PathBuf>,
    /// Where the settings are saved: `config_dir`, unless the file could not be read at
    /// launch (then nothing is saved over it in this run).
    settings_dir: Option<PathBuf>,
    /// Sentences for the next session answer, each said once. Lock order: taken alone.
    notices: Mutex<Vec<String>>,
    /// Counts the session changes, raised under the session lock as each is put in place:
    /// a graph sync reads it without that lock to see that its copy of the tabs is current.
    tabs_changes: std::sync::atomic::AtomicU64,
    /// The merges' step records, queued per repository.
    pub(crate) merge_records: crate::commands::pull_panel::RecordQueues,
    /// Held across a theme's save and its application to the window, so themes reach
    /// the window in the order they were saved. Lock order: taken first, before `session`.
    theme_order: Mutex<()>,
    /// What the settings saves have tried and written, by the number of the settings
    /// (`Session::settings_seq`). Every write of the settings file happens while it is
    /// held, so writes reach the file one at a time and in the order of the changes.
    /// Lock order: taken alone or after `session`; no other lock is taken while it is held.
    saves: Mutex<Saves>,
    /// The Git found at launch, or why there is none to use (not found, or too old); not
    /// looked for again.
    git: Result<GitLocation>,
    /// The tabs and the settings. Lock order: taken after `theme_order`, `watchers`,
    /// `writers`, `graphs` and the pull request locks when one of those is needed too;
    /// `gone` and `saves` are taken after it.
    session: Mutex<Session>,
    /// Starts the file watcher for a newly opened tab; unset in tests, which watch nothing.
    start_watch: OnceLock<StartWatch>,
    /// One watcher per open tab, dropped when the tab closes. Locked before `session`
    /// when both are needed.
    watchers: Mutex<HashMap<RepoId, Watcher>>,
    /// Open tabs whose folder disappeared; never a closed tab's id. Lock order: after
    /// `session` (taken inside `change` and by `mark_gone` while `session` is held), and
    /// no other lock is taken while it is held.
    gone: Mutex<HashSet<RepoId>>,
    /// Set once by [`AppState::start_writes`].
    writes: OnceLock<Writes>,
    /// One write queue per open repository, made on first use.
    writers: Mutex<HashMap<RepoId, Arc<RepoWriter>>>,
    /// Set once by [`AppState::use_prompts`]: the credential prompt hub and the
    /// askpass helper that talks to it. A `OnceLock`, read without a lock. Lock order:
    /// the hub's own lock is taken alone, never while an `AppState` lock is held, and no
    /// `AppState` lock is taken while it is held.
    prompts: OnceLock<(Arc<PromptHub>, Option<PathBuf>)>,
    /// One graph per open tab. Lock order: `graphs`, then `session`, then `gone`; never
    /// taken while `session`, `watchers` or `writers` is held, and held while starting
    /// no store. Readers clone the `Arc` and read without the lock.
    graphs: Mutex<Graphs>,
    /// Set once by `AppState::on_graph_progress`; every graph's progress reports go to it.
    graph_listener: Arc<OnceLock<GraphListener>>,
    /// Set once by [`AppState::on_steps_changed`]; every writer calls it with its tab.
    steps_listener: Arc<OnceLock<StepsListener>>,
    /// Set once by [`AppState::on_submodules_left_behind`]; every writer calls it with its
    /// tab.
    behind_listener: Arc<OnceLock<BehindListener>>,
    /// Set once by [`AppState::on_session_changed`]; called with no lock held.
    session_listener: OnceLock<SessionListener>,
    /// Tests only: runs after a graph's store has started and before it is put in place,
    /// with no lock held, given the repository and the graph's generation.
    #[cfg(test)]
    before_install: OnceLock<Box<dyn Fn(RepoId, u32) + Send + Sync>>,
    /// Tests only: runs in a session restore after it read the tabs' HEADs and before it
    /// applies them, with no lock held.
    #[cfg(test)]
    before_heads_apply: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Tests only: runs in a sync of the graphs after it copied the tabs and before it takes
    /// the graphs lock, with no lock held.
    #[cfg(test)]
    before_graph_sync: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Tests only: runs as the settings are about to be written to the file.
    #[cfg(test)]
    on_settings_write: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Tests only: runs as a session change's save of settings number `seq` begins,
    /// before it takes the saves lock, with no lock held.
    #[cfg(test)]
    before_save: OnceLock<Box<dyn Fn(u64) + Send + Sync>>,
    /// How many times `session` has been locked, for tests that count lock takes.
    #[cfg(test)]
    session_takes: std::sync::atomic::AtomicUsize,
    /// The cancel token of each running operation (a clone, fetch, pull or push, or any
    /// write given an `op_id`), by its `op_id`.
    /// Lock order: taken alone, never while another `AppState` lock is held, and no
    /// other lock is taken while it is held.
    ops: Mutex<HashMap<String, CancelToken>>,
    /// The open terminal sessions, at most one per tab. Lock order: taken alone, never
    /// while another `AppState` lock is held, and no other lock is taken while it is
    /// held; a session is cloned out and written to, resized or ended only after it is
    /// released, so a write blocked on a full terminal holds up nothing else.
    terminals: Mutex<Terminals>,
    /// The folder the clone picker returned last in this run; a clone goes only there.
    /// Lock order: taken alone, and no other lock is taken while it is held.
    clone_dest: Mutex<Option<PathBuf>>,
    /// The folder the `On GitHub` picker returned last in this run; a repository is created
    /// on GitHub from that folder only. Lock order: taken alone.
    create_folder: Mutex<Option<PathBuf>>,
    /// The GitHub sign-in, made the first time it is asked for, by a command of the
    /// interface or by a Git run whose credential question the sign-in answers (never at
    /// launch, so the Keychain is not read before the first window).
    github: OnceLock<Arc<GithubAccount>>,
    /// The open pull requests found per open repository, in memory only. Lock order: may
    /// take the session lock (to see the tab is still open) while held; never taken while
    /// another `AppState` lock is held. No request is made while it is held.
    pulls: Mutex<HashMap<RepoId, Pulls>>,
    /// What the pull request commands keep per open repository besides [`Pulls`], in
    /// memory only. Lock order: as `pulls`, and never taken while `pulls` is held.
    pr_kept: Mutex<HashMap<RepoId, PrKept>>,
    /// The pull request list per open repository (`pr_list`), in memory only. Lock order:
    /// as `pulls`, and never taken while `pulls` or `pr_kept` is held.
    pull_lists: Mutex<HashMap<RepoId, PullListHeld>>,
    /// Opens a page on GitHub in the browser: [`open_github_page`] in the app; in tests,
    /// one that opens nothing unless a test puts its own in place.
    ///
    /// [`open_github_page`]: perseus_core::platform::github::open_github_page
    opener: Mutex<Opener>,
    /// What a connect does with its code: [`DEVICE_PAGE`], replaced by tests.
    device_page: Mutex<DevicePage>,
    /// The access findings: GitHub's answers about repositories a run failed against, and
    /// the marks per tab and remote, in memory only (see `crate::access`).
    access: Arc<crate::access::Access>,
}

/// Opens a page on GitHub, given the address the core built (`pulls::page_address`,
/// `github::web`).
pub type Opener = fn(&str) -> Result<()>;

/// The opener [`AppState`] starts with: the browser in the app, never in a test.
#[cfg(not(test))]
const OPENER: Opener = perseus_core::platform::github::open_github_page;
#[cfg(test)]
const OPENER: Opener = |_| Err(CoreError::new(ErrorKind::Internal, "No browser in tests."));

/// GitHub's device page and the pasteboard, for a connect's code: `open` opens the one
/// device page in the browser, `copy` puts the code on the pasteboard.
#[derive(Clone, Copy)]
pub struct DevicePage {
    /// Opens GitHub's device page in the browser.
    pub open: fn() -> Result<()>,
    /// Puts a connect's code on the pasteboard.
    pub copy: fn(&str) -> Result<()>,
}

/// The device page and pasteboard [`AppState`] starts with: the browser and the pasteboard
/// in the app; in tests, neither (both refuse unless a test puts its own in place).
#[cfg(not(test))]
const DEVICE_PAGE: DevicePage = DevicePage {
    open: perseus_core::platform::github::open_device_page,
    copy: perseus_core::platform::github::copy_text,
};
#[cfg(test)]
const DEVICE_PAGE: DevicePage = DevicePage {
    open: || Err(CoreError::new(ErrorKind::Io, "No browser in tests.")),
    copy: |_| Err(CoreError::new(ErrorKind::Io, "No clipboard in tests.")),
};

/// The open pull requests of one repository, for one owner and repository on GitHub and
/// one head branch (the current branch's on the active remote) together: replaced whole
/// when either differs, removed when the repository closes.
pub struct Pulls {
    /// The owner and repository on GitHub these are for.
    pub repo: GithubRepo,
    /// The head branch these are for.
    pub head: String,
    /// Lowest number first.
    pub open: Vec<OpenPull>,
    /// The ticket of the refresh for these three in flight, if one is: another is not
    /// started. Tickets are never reused, so an answer to a request made for the same
    /// three before they were replaced and held again (A, B, then A) neither ends the
    /// newer request's turn nor replaces what it brings.
    pub asking: Option<u64>,
}

/// The pull request list of one repository (`pr_list`): what the newest request was for,
/// and the newest answer taken for it. Replaced only by an answer to the newest request,
/// for the same repository, remote and account; removed when the repository closes.
pub struct PullListHeld {
    /// The newest request's ticket: an answer to an older one is dropped.
    pub asked: u64,
    /// What the newest request was for.
    pub key: PullListKey,
    /// The answer taken for `key`, once one came. Checkout and merge look numbers up here
    /// only.
    pub answer: Option<PullAnswer>,
    /// A merge was asked of GitHub since `answer`: the list is asked again before another.
    pub stale: bool,
}

/// What a pull request list is for: the repository pull requests belong to (its owner and
/// repository on GitHub, and the remote they came from) and the signed-in login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullListKey {
    /// The owner and repository on GitHub the pull requests belong to.
    pub repo: GithubRepo,
    /// The remote they came from.
    pub remote: String,
    /// The signed-in login; `None` when not signed in.
    pub login: Option<String>,
}

/// What the pull request commands keep for one open repository besides [`Pulls`], until
/// its tab closes.
#[derive(Default)]
pub struct PrKept {
    /// The owner and repository behind the active remote when the dialog was last opened
    /// (`pr_entry`): a create's fresh look compares it with the repository's now.
    pub dialog: Option<GithubRepo>,
    /// The pull requests created (or found by the recheck) in this session, each with the
    /// owner and repository it is in: `pr_open` opens these whatever the branch is.
    pub created: Vec<(GithubRepo, u32)>,
}

/// The open terminal sessions by their id, each with the tab it belongs to.
#[derive(Default)]
struct Terminals {
    /// The last id issued; ids count from 1 and are never reused while the app runs.
    /// They are plain counters, not secrets: the one window may use any of them.
    last: u32,
    /// The open sessions, by id.
    open: HashMap<u32, Terminal>,
}

/// An open terminal session: its tab, the session, and the flow control of its output.
#[derive(Clone)]
struct Terminal {
    /// The tab it belongs to.
    repo: RepoId,
    /// The shell session.
    session: Arc<TermSession>,
    /// The flow control of its output: how much the interface has not acknowledged.
    window: Arc<OutputWindow>,
}

impl Terminal {
    /// Ends the session and its output: a pump waiting on the window stops.
    fn end(&self) {
        self.session.end();
        self.window.close();
    }
}

/// Whether a terminal's exit callback has run: given to the session's start by
/// [`AppState::term_open`], marked by the exit callback after the exit marker is queued
/// and before it calls [`AppState::term_exited`]. Whichever of the callback and the
/// registration comes second ends the session, so it is ended exactly when all its
/// output and the marker are on their way.
#[derive(Clone, Default)]
pub struct ExitSeen(Arc<std::sync::atomic::AtomicBool>);

impl ExitSeen {
    /// Records that the exit callback has run; the exit callback calls it.
    pub fn mark(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether the exit callback has run.
    fn seen(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Terminals {
    /// Removes the sessions of tab `id` and returns them, to be ended after the lock.
    fn take_tab(&mut self, id: RepoId) -> Vec<Terminal> {
        let mut taken = Vec::new();
        self.open.retain(|_, t| {
            if t.repo == id {
                taken.push(t.clone());
            }
            t.repo != id
        });
        taken
    }
}

/// A running operation's entry in the registry of [`AppState::op_begin`], removed when
/// this is dropped, however the operation ends.
pub struct RunningOp<'a> {
    /// The registry the entry is removed from when this is dropped.
    ops: &'a Mutex<HashMap<String, CancelToken>>,
    /// The operation's id, in lower case.
    id: String,
    /// What `AppState::op_cancel` cancels.
    cancel: CancelToken,
}

impl RunningOp<'_> {
    /// What [`AppState::op_cancel`] cancels.
    pub fn cancel_token(&self) -> &CancelToken {
        &self.cancel
    }

    /// The operation's id, in lower case.
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl Drop for RunningOp<'_> {
    fn drop(&mut self) {
        lock(self.ops).remove(&self.id);
    }
}

/// What every write shares: the operation log and the runner (absent without Git).
struct Writes {
    /// The operation log the runner and `AppState::log_action` record to.
    oplog: Arc<OpLog>,
    /// The runner every write, and a clone, runs `git` through; the error when no usable Git
    /// was found at launch.
    runner: Result<Arc<GitRunner>>,
    /// The login-shell environment `git` children get; terminals start from it too.
    env: EnvSource,
}

/// See [`AppState::set_watcher`].
type StartWatch = Box<dyn Fn(RepoId, &Repo) -> Result<Watcher> + Send + Sync>;

/// The settings saves, by the number of the settings each one writes.
#[derive(Default)]
struct Saves {
    /// The newest settings a save has tried to write. A save of older settings that comes
    /// after it writes nothing: the newer settings hold its change too.
    tried: u64,
    /// The settings the file holds.
    written: u64,
}

/// Tabs in order plus the settings they persist to. A tab change is made on a clone and
/// swapped in whole (`AppState::change`), then saved, unless only the active tab changed
/// (that waits for the next save or the exit): a failed save keeps the change, and
/// memory stays ahead of the file until a later save. A settings change
/// (`AppState::keep_settings`) is kept only once it is written, or at once when there is
/// nowhere to save.
#[derive(Clone)]
struct Session {
    /// The settings as kept in memory: what the next save writes.
    settings: Settings,
    /// The tabs in tab order, each with its handle.
    tabs: Vec<(RepoId, Tab)>,
    /// Index into `tabs` of the active tab; 0 when there are none.
    active: usize,
    /// The handle the next tab gets; handles count up and are never reused.
    next_id: u32,
    /// The saved tabs have been reopened (the first restore of the run ran).
    restored: bool,
    /// The tabs saved at launch, and the index of the active one: until they are
    /// restored, every save keeps them, ahead of any tab opened meanwhile.
    saved: (Vec<String>, usize),
    /// The number of `settings`: raised by one with each change of them. Settings whose
    /// number is past [`Saves::written`] hold a change not written yet (the active tab, a
    /// save under way, or a save that failed): the next save writes it, or
    /// [`AppState::save_at_exit`].
    settings_seq: u64,
    /// The last HEAD read of each tab, kept so a gone tab still shows it.
    heads: HashMap<RepoId, HeadState>,
    /// The HEAD reads restores began, counted: each restore's number is its ticket.
    head_reads: u32,
    /// The ticket of the read each tab's HEAD in `heads` came from: a restore applies a
    /// HEAD only from a read begun after it, so an older read never replaces a newer one.
    head_tickets: HashMap<RepoId, u32>,
    /// The `seq` of the last session answer.
    answers: u32,
}

/// A tab: an open repository, or a saved one whose folder could not be reached at launch.
/// An unreachable tab is gone from the start: every command for it fails, and it stays
/// until the person closes it or opens its folder again, which replaces it in place.
#[derive(Clone)]
enum Tab {
    /// A repository opened in this run (its folder may have gone since: see
    /// `AppState::gone`).
    Open(Repo),
    /// A saved tab whose folder could not be reached at launch: its working tree path.
    Unreachable(PathBuf),
}

impl Tab {
    /// The repository, unless the tab could not be reached at launch.
    fn repo(&self) -> Option<&Repo> {
        match self {
            Tab::Open(repo) => Some(repo),
            Tab::Unreachable(_) => None,
        }
    }

    /// The working tree root: what the settings save for the tab.
    fn path(&self) -> &Path {
        match self {
            Tab::Open(repo) => repo.workdir(),
            Tab::Unreachable(path) => path,
        }
    }
}

/// What the first restore of a run did with the saved tabs.
#[derive(Default)]
struct FirstRestore {
    /// Saved tab paths that exist and are no longer repositories (`SessionState::dropped`).
    dropped: Vec<String>,
    /// What became of saved tabs that could not be reached, one sentence each.
    notices: Vec<String>,
}

/// A saved tab path, opened at launch.
enum Saved {
    /// It opens as a repository whose working tree root is that path.
    Open(Repo),
    /// It exists and is not a repository: its tab is removed, and it leaves the recent list.
    NotARepo,
    /// It cannot be reached or read: its tab is kept as a gone tab, with this notice.
    Unreachable(String),
}

impl AppState {
    /// Loads the settings from `config_dir`. `git` is the result of locating Git at launch.
    /// Settings that cannot be read (other than missing) leave the file alone: this run
    /// uses the defaults, saves nothing, and says so once.
    pub fn new(config_dir: PathBuf, git: Result<GitLocation>) -> Self {
        match settings::read(&config_dir) {
            Ok(settings) => Self::with(Some(config_dir), settings, git),
            Err(_) => {
                let mut state = Self::with(Some(config_dir), Settings::default(), git);
                state.settings_dir = None;
                state
                    .notices
                    .get_mut()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(SETTINGS_UNREADABLE.into());
                state
            }
        }
    }

    /// This state with the app's local data folder `dir` (Tauri's `app_local_data_dir`),
    /// given at launch as the settings folder is: where the system keeps the app's SSH key
    /// folder when it is not the settings folder ([`perseus_core::platform::key_parent`];
    /// Windows' `%LOCALAPPDATA%`, which does not roam). Changes nothing on macOS.
    pub fn with_local_data_dir(mut self, dir: PathBuf) -> Self {
        self.local_data_dir = Some(dir);
        self
    }

    /// For measurement mode: default settings, nothing restored, nothing saved, so
    /// the person's session is untouched.
    pub fn without_settings(git: Result<GitLocation>) -> Self {
        Self::with(None, Settings::default(), git)
    }

    /// What both constructors make: settings in `config_dir` (`None`: none read or saved),
    /// `settings` in memory, no tab open, nothing started.
    fn with(config_dir: Option<PathBuf>, settings: Settings, git: Result<GitLocation>) -> Self {
        Self {
            settings_dir: config_dir.clone(),
            config_dir,
            local_data_dir: None,
            notices: Mutex::new(Vec::new()),
            tabs_changes: std::sync::atomic::AtomicU64::new(0),
            merge_records: Default::default(),
            theme_order: Mutex::new(()),
            saves: Mutex::new(Saves::default()),
            git,
            session: Mutex::new(Session {
                saved: (settings.open_tabs.clone(), settings.active_tab),
                settings,
                tabs: Vec::new(),
                active: 0,
                next_id: 1,
                restored: false,
                settings_seq: 0,
                heads: HashMap::new(),
                head_reads: 0,
                head_tickets: HashMap::new(),
                answers: 0,
            }),
            start_watch: OnceLock::new(),
            watchers: Mutex::new(HashMap::new()),
            gone: Mutex::new(HashSet::new()),
            writes: OnceLock::new(),
            writers: Mutex::new(HashMap::new()),
            prompts: OnceLock::new(),
            ops: Mutex::new(HashMap::new()),
            terminals: Mutex::new(Terminals::default()),
            clone_dest: Mutex::new(None),
            create_folder: Mutex::new(None),
            github: OnceLock::new(),
            pulls: Mutex::new(HashMap::new()),
            pr_kept: Mutex::new(HashMap::new()),
            pull_lists: Mutex::new(HashMap::new()),
            opener: Mutex::new(OPENER),
            device_page: Mutex::new(DEVICE_PAGE),
            access: Arc::new(crate::access::Access::default()),
            graphs: Mutex::new(Graphs::default()),
            graph_listener: Arc::new(OnceLock::new()),
            steps_listener: Arc::new(OnceLock::new()),
            behind_listener: Arc::new(OnceLock::new()),
            session_listener: OnceLock::new(),
            #[cfg(test)]
            before_install: OnceLock::new(),
            #[cfg(test)]
            before_heads_apply: OnceLock::new(),
            #[cfg(test)]
            before_graph_sync: OnceLock::new(),
            #[cfg(test)]
            on_settings_write: OnceLock::new(),
            #[cfg(test)]
            before_save: OnceLock::new(),
            #[cfg(test)]
            session_takes: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Lets Git commands ask for credentials through `hub`, run by the helper at
    /// `askpass`. Call before [`AppState::start_writes`]; later calls change nothing.
    pub fn use_prompts(&self, hub: Arc<PromptHub>, askpass: Option<PathBuf>) {
        let _ = self.prompts.set((hub, askpass));
    }

    /// Lets the prompt hub answer the one question of a run the GitHub sign-in answers with
    /// the token `source` gives at that moment (see `perseus_core::prompt`); nothing
    /// without a hub. Later calls change nothing.
    pub fn use_sign_in(
        &self,
        source: impl Fn() -> Option<perseus_core::github::Secret> + Send + Sync + 'static,
    ) {
        if let Some((hub, _)) = self.prompts.get() {
            hub.use_sign_in(source);
        }
    }

    /// The GitHub token for that one answer, and for deciding whether a run is answered:
    /// `None` when not connected, not set up in this build, or the Keychain gives nothing.
    /// Makes the sign-in on first use, as [`AppState::github`] does; reads the Keychain
    /// the first time.
    pub fn sign_in_token(&self) -> Option<perseus_core::github::Secret> {
        self.github().git_token()
    }

    /// Why Git cannot ask for a password or passphrase in this run, for a notice at
    /// startup: the prompt service did not start, or the askpass helper was not found
    /// beside GitPerseus. `None` when prompts work.
    pub fn prompt_notice(&self) -> Option<String> {
        const FAILS: &str = "so Git cannot ask for a password or passphrase: a fetch, pull, \
                             push or clone that needs one fails.";
        match self.prompts.get() {
            None => Some(format!(
                "GitPerseus could not start its credential prompt service, {FAILS}"
            )),
            Some((_, None)) => Some(format!(
                "The credential helper perseus-askpass was not found beside GitPerseus, {FAILS} \
                 Reinstall GitPerseus to restore it."
            )),
            Some((_, Some(_))) => None,
        }
    }

    /// The credential prompts waiting for an answer, oldest first; empty without a hub.
    /// Lock order: `prompts` is a `OnceLock` (no lock); the hub's own lock is taken
    /// alone, with no `AppState` lock held.
    pub fn prompts_pending(&self) -> Vec<PromptRequest> {
        match self.prompts.get() {
            Some((hub, _)) => hub.pending(),
            None => Vec::new(),
        }
    }

    /// Answers credential prompt `prompt_id`; `None` cancels it. Ignored when that
    /// prompt is not pending.
    pub fn prompt_answer(&self, prompt_id: u64, answer: Option<String>) {
        if let Some((hub, _)) = self.prompts.get() {
            hub.answer(prompt_id, answer);
        }
    }

    /// Watches every tab, from now on, with `start`: tabs already open, and each tab
    /// as it opens. Set once, at launch.
    pub fn set_watcher(
        &self,
        start: impl Fn(RepoId, &Repo) -> Result<Watcher> + Send + Sync + 'static,
    ) {
        let _ = self.start_watch.set(Box::new(start));
        self.sync_watchers();
    }

    /// Whether tab `id` has a file watcher running: a change on disk there is reported
    /// by it. Takes only `watchers`.
    pub fn is_watched(&self, id: RepoId) -> bool {
        lock(&self.watchers).contains_key(&id)
    }

    /// Records that tab `id`'s folder disappeared: its commands fail from now on, and
    /// its terminal is ended. The mark is ignored for an id that is not an open tab (a
    /// late report from a closed or replaced tab's watcher). Takes `session`, then
    /// `gone`, so a close or a replacement cannot slip in between the check and the
    /// insert; the terminals are ended after both are released.
    pub fn mark_gone(&self, id: RepoId) {
        {
            let session = self.lock();
            if session.tabs.iter().any(|(tab, _)| *tab == id) {
                lock(&self.gone).insert(id);
            }
        }
        self.end_terminals(id);
        self.session_changed();
    }

    /// Whether open tab `id`'s folder has disappeared (or could not be reached at
    /// launch); `NotARepo` once the tab is closed.
    pub fn is_gone(&self, id: RepoId) -> Result<bool> {
        let unreachable = {
            let session = self.lock();
            let tab = session.tabs.iter().find(|(tab, _)| *tab == id);
            matches!(tab.ok_or_else(closed)?.1, Tab::Unreachable(_))
        };
        Ok(unreachable || lock(&self.gone).contains(&id))
    }

    /// Makes writes possible: `env` is where `git` children get their environment,
    /// `on_add` hears of each operation log entry. Later calls change nothing.
    pub fn start_writes(
        &self,
        env: EnvSource,
        on_add: impl Fn(&OpLogEntry) + Send + Sync + 'static,
    ) {
        self.writes.get_or_init(|| {
            let oplog = Arc::new(OpLog::new(on_add));
            let (hub, askpass) = self.prompts.get().cloned().unzip();
            let runner = self.git().map(|git| {
                let askpass = askpass.flatten();
                let runner = GitRunner::new(git, env.clone(), oplog.clone(), askpass, hub);
                if let Some(dir) = self.github_key_dir() {
                    runner.use_ssh_key(perseus_core::github::key::private_path(&dir));
                }
                Arc::new(runner)
            });
            Writes { oplog, runner, env }
        });
    }

    /// The write queue of open repository `id`; `NotARepo` once its tab is closed.
    pub fn writer(&self, id: RepoId) -> Result<Arc<RepoWriter>> {
        // Held across the open check and the insert, so `close` (which removes the
        // writer after the tab) can never leave a writer behind for a closed tab.
        let mut writers = self.writers.lock().unwrap_or_else(|e| e.into_inner());
        let repo = self.repo(id)?;
        let writes = self.writes.get().ok_or_else(|| {
            CoreError::new(ErrorKind::Internal, "Git commands are not ready yet.")
        })?;
        let runner = writes.runner.clone()?;
        let writer = writers.entry(id).or_insert_with(|| {
            let writer = RepoWriter::new(repo, runner, id.0);
            let listener = self.steps_listener.clone();
            writer.on_steps_changed(move || {
                if let Some(listener) = listener.get() {
                    listener(id);
                }
            });
            let behind = self.behind_listener.clone();
            writer.on_submodules_left_behind(move |paths| {
                if let Some(listener) = behind.get() {
                    listener(id, paths);
                }
            });
            Arc::new(writer)
        });
        Ok(writer.clone())
    }

    /// The folder of the app's own SSH key, in the folder the system keeps it in
    /// ([`perseus_core::platform::key_parent`] of the settings folder and the local data
    /// folder: on macOS next to the settings); `None` in measurement mode, which keeps no
    /// files.
    fn github_key_dir(&self) -> Option<PathBuf> {
        self.config_dir.as_ref().map(|config| {
            let local_data = self.local_data_dir.as_deref().unwrap_or(config);
            perseus_core::platform::key_parent(config, local_data)
                .join(perseus_core::github::key::KEY_FOLDER)
        })
    }

    /// The GitHub sign-in, made on first use: the token in the Keychain, each secret
    /// registered with the operation log's redactions when writes started before this
    /// first use (in the app they start before any command can run).
    pub fn github(&self) -> Arc<GithubAccount> {
        self.github
            .get_or_init(|| {
                let oplog = self.writes.get().map(|w| w.oplog.clone());
                GithubAccount::new(
                    perseus_core::github::GITHUB_CLIENT_ID,
                    Box::new(perseus_core::platform::github::SystemStore {}),
                    self.github_key_dir(),
                    move |secret| {
                        if let Some(oplog) = &oplog {
                            oplog.add_redaction(secret.to_string());
                        }
                    },
                )
            })
            .clone()
    }

    /// Stops a GitHub connect still running, at exit; makes nothing when there is no
    /// sign-in yet (no Keychain read).
    pub fn end_github_connect(&self) {
        if let Some(github) = self.github.get() {
            github.connect_cancel(None);
        }
    }

    /// Tests only: the sign-in [`AppState::github`] gives, with `client_id` and `store`
    /// in place of the build's and the Keychain, and its requests going to `endpoints` (a
    /// local test server; never GitHub). Call before anything asks for it.
    #[cfg(test)]
    pub fn use_github_store(
        &self,
        endpoints: perseus_core::github::Endpoints,
        client_id: &str,
        store: Box<dyn perseus_core::github::SecretStore>,
    ) {
        let oplog = self.writes.get().map(|w| w.oplog.clone());
        let _ = self.github.set(GithubAccount::new_at(
            endpoints,
            client_id,
            store,
            self.github_key_dir(),
            move |secret| {
                if let Some(oplog) = &oplog {
                    oplog.add_redaction(secret.to_string());
                }
            },
        ));
    }

    /// The runner every write shares, for a clone, which has no repository yet.
    pub fn runner(&self) -> Result<Arc<GitRunner>> {
        let writes = self.writes.get().ok_or_else(|| {
            CoreError::new(ErrorKind::Internal, "Git commands are not ready yet.")
        })?;
        writes.runner.clone()
    }

    /// Registers operation `op_id` (a UUID made by the interface, in its canonical
    /// 36-character form) so [`AppState::op_cancel`] can stop it. Refused when `op_id`
    /// is not such a UUID or names an operation still running. Letter case does not
    /// matter: ids are compared in lower case.
    pub fn op_begin(&self, op_id: &str) -> Result<RunningOp<'_>> {
        let op_id = op_id.to_ascii_lowercase();
        let op_id = op_id.as_str();
        if !is_canonical_uuid(op_id) {
            return Err(CoreError::new(
                ErrorKind::Internal,
                "The operation id is not a UUID.",
            ));
        }
        let mut ops = lock(&self.ops);
        if ops.contains_key(op_id) {
            return Err(CoreError::new(
                ErrorKind::Busy,
                "An operation with this id is already running.",
            ));
        }
        let cancel = CancelToken::new();
        ops.insert(op_id.to_string(), cancel.clone());
        Ok(RunningOp {
            ops: &self.ops,
            id: op_id.to_string(),
            cancel,
        })
    }

    /// Cancels running operation `op_id`; nothing happens when no such operation is
    /// running (unknown, or already finished).
    pub fn op_cancel(&self, op_id: &str) {
        if let Some(cancel) = lock(&self.ops).get(&op_id.to_ascii_lowercase()) {
            cancel.cancel();
        }
    }

    /// Remembers `dest`, the folder the clone picker just returned.
    pub fn clone_dest_picked(&self, dest: PathBuf) {
        *lock(&self.clone_dest) = Some(dest);
    }

    /// Refused (`PathOutsideRepo`) unless `dest` is the folder the clone picker returned
    /// last in this run.
    pub fn check_clone_dest(&self, dest: &Path) -> Result<()> {
        if lock(&self.clone_dest)
            .as_deref()
            .is_some_and(|picked| perseus_core::platform::canonical_same(picked, dest))
        {
            return Ok(());
        }
        Err(CoreError::new(
            ErrorKind::PathOutsideRepo,
            "Choose the folder to clone into with the folder picker, then clone again.",
        ))
    }

    /// Remembers `folder`, the folder the `On GitHub` picker just returned.
    pub fn create_folder_picked(&self, folder: PathBuf) {
        *lock(&self.create_folder) = Some(folder);
    }

    /// Refused (`PathOutsideRepo`) unless `folder` is the folder the `On GitHub` picker
    /// returned last in this run.
    pub fn check_create_folder(&self, folder: &Path) -> Result<()> {
        if lock(&self.create_folder)
            .as_deref()
            .is_some_and(|picked| perseus_core::platform::canonical_same(picked, folder))
        {
            return Ok(());
        }
        Err(CoreError::new(
            ErrorKind::PathOutsideRepo,
            "Choose the folder with the folder picker, then create the repository again.",
        ))
    }

    /// Cancels every running operation; at exit, before the exit hook ends their `git`
    /// children.
    pub fn cancel_all_ops(&self) {
        for cancel in lock(&self.ops).values() {
            cancel.cancel();
        }
    }

    /// Runs `write` as operation `op_id` when there is one, so [`AppState::op_cancel`]
    /// can stop it (it then fails as `Cancelled` and its write turn is released); without
    /// one it runs as before and cannot be cancelled. `op_id` is checked as for
    /// [`AppState::op_begin`] before `write` starts.
    ///
    /// `write` is boxed before it is awaited or handed on, so this future, and the
    /// command's that awaits it, hold it once, as a pointer, rather than a copy per layer
    /// (see `docs/architecture/writes.md`).
    pub async fn run_as_op<T>(
        &self,
        op_id: Option<&str>,
        write: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let write = Box::pin(write);
        let Some(op_id) = op_id else {
            return write.await;
        };
        let op = self.op_begin(op_id)?;
        perseus_core::write::cancellable(op.cancel_token().clone(), write).await
    }

    /// How many operations are registered (running).
    #[cfg(test)]
    pub fn running_ops(&self) -> usize {
        lock(&self.ops).len()
    }

    /// Records an action of repository `id` that is not a Git command and not a step (see
    /// [`OpLog::record_action`]). Nothing is recorded before writes have started.
    pub fn log_action(
        &self,
        id: RepoId,
        command: &str,
        started_ms: i64,
        duration_ms: u32,
        exit_code: Option<i32>,
        output: &str,
    ) {
        if let Some(writes) = self.writes.get() {
            writes
                .oplog
                .record_action(id.0, command, started_ms, duration_ms, exit_code, output);
        }
    }

    /// The open pull requests held per repository; see [`Pulls`] for the lock's order.
    pub fn pulls(&self) -> MutexGuard<'_, HashMap<RepoId, Pulls>> {
        lock(&self.pulls)
    }

    /// What the pull request commands keep per repository; see [`PrKept`], and the field
    /// for the lock's order.
    pub fn pr_kept(&self) -> MutexGuard<'_, HashMap<RepoId, PrKept>> {
        lock(&self.pr_kept)
    }

    /// The pull request lists per repository; see [`PullListHeld`], and the field for the
    /// lock's order.
    pub fn pull_lists(&self) -> MutexGuard<'_, HashMap<RepoId, PullListHeld>> {
        lock(&self.pull_lists)
    }

    /// The access findings and marks (see `crate::access`).
    pub fn access(&self) -> Arc<crate::access::Access> {
        self.access.clone()
    }

    /// The sign-in the access check asks with: made on first use, as
    /// [`AppState::github`] does, in the app. In tests only one a test put in place
    /// ([`AppState::use_github_store`]), so no test reaches the Keychain through it.
    pub fn github_for_access(&self) -> Option<Arc<GithubAccount>> {
        if cfg!(test) {
            self.github.get().cloned()
        } else {
            Some(self.github())
        }
    }

    /// The function that opens a pull request's page.
    pub fn opener(&self) -> Opener {
        *lock(&self.opener)
    }

    /// Tests only: `opener` opens pages on GitHub from now on.
    #[cfg(test)]
    pub fn use_opener(&self, opener: Opener) {
        *lock(&self.opener) = opener;
    }

    /// What opens GitHub's device page and copies a connect's code.
    pub fn device_page(&self) -> DevicePage {
        *lock(&self.device_page)
    }

    /// Tests only: `page` opens the device page and copies the code from now on.
    #[cfg(test)]
    pub fn use_device_page(&self, page: DevicePage) {
        *lock(&self.device_page) = page;
    }

    /// The operation log, oldest entry first.
    pub fn oplog_list(&self) -> Vec<OpLogEntry> {
        self.writes
            .get()
            .map(|w| w.oplog.list())
            .unwrap_or_default()
    }

    /// Sets where every graph's progress goes. Only the first call has an effect.
    pub fn on_graph_progress(
        &self,
        listener: impl Fn(RepoId, u32, GraphLen, &GraphInputs) + Send + Sync + 'static,
    ) {
        let _ = self.graph_listener.set(Box::new(listener));
    }

    /// Sets who hears that the tabs, the active tab or a tab's folder changed (the auto
    /// fetch timer). Only the first call has an effect.
    pub fn on_session_changed(&self, listener: impl Fn() + Send + Sync + 'static) {
        let _ = self.session_listener.set(Box::new(listener));
    }

    /// Tells the session listener (the auto fetch timer) that the tabs, the active tab or
    /// a tab's folder changed; called with no lock held.
    fn session_changed(&self) {
        if let Some(listener) = self.session_listener.get() {
            listener();
        }
    }

    /// The active tab, when it is an open repository whose folder is there.
    pub fn active_repo(&self) -> Option<RepoId> {
        let id = {
            let session = self.lock();
            session.tabs.get(session.active).map(|(id, _)| *id)?
        };
        self.repo(id).is_ok().then_some(id)
    }

    /// Sets who hears that a repository's steps changed, with its tab. Only the first
    /// call has an effect; it reaches writers made before it as well.
    pub fn on_steps_changed(&self, listener: impl Fn(RepoId) + Send + Sync + 'static) {
        let _ = self.steps_listener.set(Box::new(listener));
    }

    /// Sets who hears which submodules a step left behind, with the tab (see
    /// [`RepoWriter::on_submodules_left_behind`]). Only the first call has an effect; it
    /// reaches writers made before it as well.
    pub fn on_submodules_left_behind(
        &self,
        listener: impl Fn(RepoId, Vec<String>) + Send + Sync + 'static,
    ) {
        let _ = self.behind_listener.set(Box::new(listener));
    }

    /// The commit graph of open repository `id`; `NotARepo` once its tab is closed.
    pub fn graph(&self, id: RepoId) -> Result<Arc<Graph>> {
        self.lock_graphs()
            .slots
            .get(&id)
            .map(|slot| slot.graph.clone())
            .ok_or_else(closed)
    }

    /// Replaces repository `id`'s graph with a new one read from the repository as it is
    /// now, one generation later; the old graph's walk stops. Returns the generation of
    /// the graph put in place.
    pub fn replace_graph(&self, id: RepoId) -> Result<u32> {
        self.replace_graph_if(id, |slot| {
            // This graph reads the references as they are now: nothing is left to refresh.
            slot.refresh = Refresh::default();
            Some(slot.exact())
        })
        .ok_or_else(closed)
    }

    /// Makes `scope` the scope of tab `id` and returns the graph now in place: a new one,
    /// one generation later, built in `scope`; or the current one when `scope` is the
    /// scope last asked for. The closed-tab error when `id` has no graph.
    ///
    /// "Last asked for" is the tab's scope, not the current graph's: while a graph for
    /// one scope starts, asking for the scope before it starts another, which wins.
    ///
    /// `user.email` is read again when Mine is asked for, and when the graph in place has
    /// none (set since, perhaps, as the tip asked): a new one replaces the graph even in
    /// the same scope. Mine is never built without one: asked then, nothing changes.
    pub fn set_graph_scope(&self, id: RepoId, scope: GraphScope) -> Result<Arc<Graph>> {
        let current = self.graph(id)?;
        let email = match scope == GraphScope::Mine || current.email.is_none() {
            true => Some(self.repo(id)?.user_email()),
            false => None,
        };
        if scope == GraphScope::Mine && email == Some(None) {
            return Ok(current);
        }
        let mut graphs = self.lock_graphs();
        let slot = graphs.slots.get_mut(&id).ok_or_else(closed)?;
        let email_moved = email.is_some_and(|email| email != slot.graph.email);
        if slot.scope != scope || email_moved {
            slot.scope = scope;
            // This graph reads the references as they are now: nothing is left to refresh.
            slot.refresh = Refresh::default();
            let exact = slot.exact();
            self.start_replacement(graphs, id, exact);
        } else {
            drop(graphs);
        }
        self.graph(id)
    }

    /// The scope of tab `id`: the one last asked for, which the next graph is built in (the
    /// graph in place may still be of the scope before). The closed-tab error when `id` has
    /// no graph.
    pub fn graph_scope(&self, id: RepoId) -> Result<GraphScope> {
        self.lock_graphs()
            .slots
            .get(&id)
            .map(|slot| slot.scope)
            .ok_or_else(closed)
    }

    /// Raises the commit limit of tab `id`'s graphs to `limit` for this session, so its
    /// graph loads an older commit: the graph is replaced with one read with the new limit,
    /// one generation later, and every later graph of the tab holds as many until the saved
    /// setting is changed (raising does not change it). A limit outside [`settings::GRAPH_COMMIT_LIMITS`] is
    /// refused and changes nothing; one no higher than the graph's own limit changes
    /// nothing either. Returns the graph now in place. The closed-tab error when `id` has
    /// no graph.
    pub fn raise_graph_limit(&self, id: RepoId, limit: u32) -> Result<Arc<Graph>> {
        if !settings::GRAPH_COMMIT_LIMITS.contains(&limit) {
            return Err(CoreError::new(
                ErrorKind::Internal,
                "The number of commits loaded must be from 100 to 100,000.",
            ));
        }
        let mut graphs = self.lock_graphs();
        let slot = graphs.slots.get_mut(&id).ok_or_else(closed)?;
        let now = slot.raised.unwrap_or(0).max(slot.graph.limit);
        if limit > now {
            slot.raised = Some(limit);
            // This graph reads the references as they are now: nothing is left to refresh.
            slot.refresh = Refresh::default();
            let exact = slot.exact();
            self.start_replacement(graphs, id, exact);
        } else {
            drop(graphs);
        }
        self.graph(id)
    }

    /// Repository `id` changed in `scopes`: a change to its references replaces its graph
    /// (see [`AppState::refs_changed`]).
    pub fn repo_changed(&self, id: RepoId, scopes: &[ChangeScope]) {
        if scopes.contains(&ChangeScope::Refs) {
            self.refs_changed(id);
        }
    }

    /// Repository `id`'s references changed: replaces its graph, unless a replacement made
    /// for an earlier change is still walking, in which case one more replacement follows
    /// when it completes ([`AppState::graph_completed`]). A burst of changes therefore
    /// starts at most two graphs.
    /// A change while the tab's first graph starts is kept for when it is put in place.
    pub fn refs_changed(&self, id: RepoId) {
        let mut graphs = self.lock_graphs();
        if graphs.starting.contains_key(&id) {
            graphs.refs_starting.insert(id);
            return;
        }
        let Some(slot) = graphs.slots.get_mut(&id) else {
            return;
        };
        if slot.refresh.in_flight {
            slot.refresh.queued = true;
            return;
        }
        slot.refresh.in_flight = true;
        let exact = slot.exact();
        self.start_replacement(graphs, id, exact);
    }

    /// Graph progress, as every graph reports it: a completed graph goes to
    /// [`AppState::graph_completed`].
    pub fn graph_progressed(&self, id: RepoId, generation: u32, len: GraphLen) {
        if len.complete {
            self.graph_completed(id, generation);
        }
    }

    /// Graph `generation` of repository `id` completed. Handled once for each graph put
    /// in place, whether it completed before or after: if the streaming walk found commit
    /// times too far out of order, the graph is replaced once with an exact one;
    /// otherwise a reference change queued meanwhile, if any, replaces it. Ignored for a
    /// graph never put in place.
    pub fn graph_completed(&self, id: RepoId, generation: u32) {
        let mut graphs = self.lock_graphs();
        if let Some(exact) = graphs.completed(id, generation) {
            self.start_replacement(graphs, id, exact);
        }
    }

    /// Replaces `id`'s graph if `decide`, run on its slot under the `graphs` lock, returns
    /// whether the new graph is exact. Returns the generation put in place.
    fn replace_graph_if(
        &self,
        id: RepoId,
        decide: impl FnOnce(&mut GraphSlot) -> Option<bool>,
    ) -> Option<u32> {
        let mut graphs = self.lock_graphs();
        let exact = decide(graphs.slots.get_mut(&id)?)?;
        self.start_replacement(graphs, id, exact)
    }

    /// Starts the next graph of `id` with `graphs` released, then puts it in place under
    /// the lock, unless a later replacement was decided meanwhile or the tab closed or
    /// went away. If the graph completed before it was put in place, handles that
    /// completion, which may start one more. Returns the last generation put in place.
    fn start_replacement<'a>(
        &'a self,
        mut graphs: MutexGuard<'a, Graphs>,
        id: RepoId,
        mut exact: bool,
    ) -> Option<u32> {
        // Replaced graphs, dropped after the lock is released: dropping one frees its rows.
        let mut replaced = Vec::new();
        let mut last = None;
        while let Some(slot) = graphs.slots.get_mut(&id) {
            slot.latest += 1;
            slot.starting = true;
            slot.completed_early = false;
            let generation = slot.latest;
            let scope = slot.scope;
            let raised = slot.raised;
            drop(graphs);
            let graph = self
                .repo(id)
                .ok()
                .map(|repo| self.start_graph(id, generation, exact, scope, raised, &repo));
            #[cfg(test)]
            if let Some(hook) = self.before_install.get() {
                hook(id, generation);
            }
            graphs = self.lock_graphs();
            let present = self.repo(id).is_ok();
            let Some(slot) = graphs
                .slots
                .get_mut(&id)
                .filter(|slot| slot.latest == generation)
            else {
                // Closed, or a later replacement was decided and takes over.
                replaced.extend(graph);
                break;
            };
            slot.starting = false;
            let Some(graph) = graph.filter(|_| present) else {
                // Gone, which lasts: the current graph stays, with nothing under way, and
                // generation numbers are never reused.
                slot.refresh = Refresh::default();
                break;
            };
            replaced.push(std::mem::replace(&mut slot.graph, graph));
            last = Some(generation);
            if !std::mem::take(&mut slot.completed_early) {
                break;
            }
            match slot.completed(id) {
                Some(next) => exact = next,
                None => break,
            }
        }
        drop(graphs);
        drop(replaced);
        last
    }

    /// Starts graph `generation` of `id` in `scope`, with the settings' limit (or `raised`,
    /// the tab's raised limit, when that is larger), the repository's priority branches,
    /// and the person's e-mail as Git gives it now.
    fn start_graph(
        &self,
        id: RepoId,
        generation: u32,
        exact: bool,
        scope: GraphScope,
        raised: Option<u32>,
        repo: &Repo,
    ) -> Arc<Graph> {
        let setting = self.graph_commit_limit();
        let raised = raised.filter(|&r| r > setting);
        let inputs = GraphInputs {
            scope,
            limit: raised.unwrap_or(setting),
            raised: raised.is_some(),
            email: repo.user_email(),
        };
        let priority = self.priority_of(repo);
        // Each input is copied only where a second owner needs it: the e-mail for the
        // walk and for the graph (the progress reports keep `inputs`); the priority list
        // goes to the walk whole, and is copied only for the tests that read it back.
        #[cfg(test)]
        let kept = priority.clone();
        let options = GraphOptions {
            limit: inputs.limit,
            scope,
            email: inputs.email.clone(),
            priority,
        };
        let (limit, email) = (inputs.limit, inputs.email.clone());
        let raised = inputs.raised;
        let listener = self.graph_listener.clone();
        let on_progress = move |len| {
            if let Some(listener) = listener.get() {
                listener(id, generation, len, &inputs);
            }
        };
        let store = if exact {
            GraphStore::start_exact(repo, options, on_progress)
        } else {
            GraphStore::start(repo, options, on_progress)
        };
        Arc::new(Graph {
            generation,
            store,
            exact,
            limit,
            raised,
            scope,
            email,
            #[cfg(test)]
            priority: kept,
        })
    }

    /// Starts a graph for every tab that has none and drops the graphs of closed tabs.
    /// Stores start with no lock held.
    fn sync_graphs(&self) {
        let (closed, missing): (Vec<GraphSlot>, Vec<(RepoId, Repo)>) = loop {
            // The tabs are copied first, so the graphs lock never waits for the session
            // (which a save to disk can hold); a change of the tabs between the copy and the
            // graphs lock is seen by its count, and the copy taken again.
            let (tabs, seen) = {
                let session = self.lock();
                let seen = self.tabs_changes.load(std::sync::atomic::Ordering::SeqCst);
                (session.tabs.clone(), seen)
            };
            #[cfg(test)]
            if let Some(hook) = self.before_graph_sync.get() {
                hook();
            }
            let mut graphs = self.lock_graphs();
            if self.tabs_changes.load(std::sync::atomic::Ordering::SeqCst) != seen {
                continue;
            }
            let open: Vec<RepoId> = tabs.iter().map(|(id, _)| *id).collect();
            let shut: Vec<RepoId> = graphs
                .slots
                .keys()
                .filter(|id| !open.contains(id))
                .copied()
                .collect();
            let closed = shut
                .iter()
                .filter_map(|id| graphs.slots.remove(id))
                .collect();
            let missing: Vec<(RepoId, Repo)> = tabs
                .into_iter()
                .filter_map(|(id, tab)| Some((id, tab.repo()?.clone())))
                .filter(|(id, _)| {
                    !graphs.slots.contains_key(id) && !graphs.starting.contains_key(id)
                })
                .collect();
            for (id, _) in &missing {
                graphs.starting.insert(*id, false);
            }
            break (closed, missing);
        };
        drop(closed);
        for (id, repo) in missing {
            // A tab's first graph is always in `All`: its scope is set only once it has one.
            let graph = self.start_graph(id, 0, false, GraphScope::All, None, &repo);
            #[cfg(test)]
            if let Some(hook) = self.before_install.get() {
                hook(id, 0);
            }
            let mut graphs = self.lock_graphs();
            let completed = graphs.starting.remove(&id).unwrap_or(false);
            let refs_changed = graphs.refs_starting.remove(&id);
            // The tab may have closed meanwhile.
            let open = self.lock().tabs.iter().any(|(tab, _)| *tab == id);
            if !open {
                drop(graphs);
                continue;
            }
            // The limit changed while it started: it is replaced at once.
            let outdated = graph.limit != self.graph_commit_limit();
            let mut slot = GraphSlot::new(graph);
            if refs_changed {
                // As a change that came while a replacement walked: replaced when it
                // completes (at once if it already has).
                slot.refresh = Refresh {
                    in_flight: true,
                    queued: true,
                };
            }
            let next = if completed { slot.completed(id) } else { None };
            let next = next.or_else(|| outdated.then(|| slot.exact()));
            graphs.slots.insert(id, slot);
            if let Some(exact) = next {
                self.start_replacement(graphs, id, exact);
            }
        }
    }

    /// Takes the `graphs` lock (see the field for its order), recovering it after a panic
    /// elsewhere.
    fn lock_graphs(&self) -> MutexGuard<'_, Graphs> {
        self.graphs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The Git found at launch, or why there is none.
    pub fn git(&self) -> Result<GitLocation> {
        self.git.clone()
    }

    /// The open repository `id`; `NotARepo` once its tab is closed or its folder is gone.
    pub fn repo(&self, id: RepoId) -> Result<Repo> {
        let tab = {
            let session = self.lock();
            session
                .tabs
                .iter()
                .find(|(tab, _)| *tab == id)
                .map(|(_, tab)| tab.clone())
                .ok_or_else(closed)?
        };
        match tab {
            Tab::Open(repo) if !lock(&self.gone).contains(&id) => Ok(repo),
            tab => Err(CoreError::new(
                ErrorKind::NotARepo,
                format!(
                    "The folder {} is missing. Close its tab, or restore the folder and open it again.",
                    tab.path().display()
                ),
            )),
        }
    }

    /// Opens the repository at `path` in a tab and activates it. A repository that is
    /// already open is activated instead of opened twice, unless its tab is gone (its
    /// folder disappeared and is back): that tab is replaced in its place by a new one.
    pub fn open(&self, path: &Path) -> Result<RepoInfo> {
        self.open_repo(Repo::open(path)?)
    }

    /// Tests only: [`AppState::open`] with the repository opened by `Repo::open_isolated`,
    /// so the developer's global and system Git configuration cannot change what the app
    /// reads of it in-process (an address rewrite, say).
    #[cfg(test)]
    pub fn open_isolated(&self, path: &Path) -> Result<RepoInfo> {
        self.open_repo(Repo::open_isolated(path)?)
    }

    /// The body of [`AppState::open`], for repository `repo` already opened.
    fn open_repo(&self, repo: Repo) -> Result<RepoInfo> {
        // A ticket as a restore's read has: an older read never replaces a newer HEAD.
        let ticket = {
            let mut session = self.lock();
            session.head_reads += 1;
            session.head_reads
        };
        let head = repo.head()?;
        let mut replaced = None;
        let info = self.change(|s| {
            let index = match s
                .tabs
                .iter()
                .position(|(_, tab)| tab.path() == repo.workdir())
            {
                Some(index)
                    if matches!(s.tabs[index].1, Tab::Unreachable(_))
                        || lock(&self.gone).contains(&s.tabs[index].0) =>
                {
                    replaced = Some(s.tabs[index].0);
                    s.tabs[index] = (RepoId(s.next_id), Tab::Open(repo.clone()));
                    s.next_id += 1;
                    index
                }
                Some(index) => index,
                None => {
                    s.tabs.push((RepoId(s.next_id), Tab::Open(repo.clone())));
                    s.next_id += 1;
                    s.tabs.len() - 1
                }
            };
            s.active = index;
            let workdir = path_string(repo.workdir());
            s.settings.recent.retain(|p| *p != workdir);
            s.settings.recent.insert(0, workdir);
            s.settings.recent.truncate(RECENT_LIMIT);
            let id = s.tabs[index].0;
            if s.head_tickets.get(&id).is_none_or(|t| *t < ticket) {
                s.heads.insert(id, head);
                s.head_tickets.insert(id, ticket);
            }
            Ok(tab_info(id, &s.tabs[index].1, s.heads.get(&id).cloned()))
        })?;
        if let Some(old) = replaced {
            self.forget(old);
        }
        Ok(info)
    }

    /// Opens the `index`th recent repository.
    pub fn open_recent(&self, index: u32) -> Result<RepoInfo> {
        let path = self.lock().settings.recent.get(index as usize).cloned();
        let path = path.ok_or_else(|| {
            CoreError::new(
                ErrorKind::NotARepo,
                "That recent repository is no longer listed.",
            )
        })?;
        self.open(Path::new(&path))
    }

    /// Runs `git init` in `path` and opens it in a tab.
    pub fn init(&self, path: &Path) -> Result<RepoInfo> {
        let repo = Repo::init(path, &self.git()?)?;
        self.open(repo.workdir())
    }

    /// Closes tab `id`. If it was active, the tab to its right (else its left) becomes active.
    pub fn close(&self, id: RepoId) -> Result<()> {
        self.change(|s| {
            let index = s.index_of(id)?;
            s.tabs.remove(index);
            if index < s.active || s.active >= s.tabs.len() {
                s.active = s.active.saturating_sub(1);
            }
            Ok(())
        })?;
        self.forget(id);
        Ok(())
    }

    /// Drops what is kept for tab `id` besides the session, once it has left the tabs:
    /// its write queue, its gone mark, its pull requests and its terminal. Its watcher
    /// and graph went with the session change. Each lock is taken alone.
    fn forget(&self, id: RepoId) {
        // A command still running keeps its queue alive until it finishes.
        self.writers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        lock(&self.gone).remove(&id);
        self.pulls().remove(&id);
        self.pr_kept().remove(&id);
        self.access.forget_tab(id);
        self.pull_lists().remove(&id);
        self.end_terminals(id);
    }

    /// The most commits a graph holds, from the settings.
    pub fn graph_commit_limit(&self) -> u32 {
        self.lock().settings.graph_commit_limit
    }

    /// Every setting as kept now, read under one take of the session lock.
    pub fn settings(&self) -> Settings {
        self.lock().settings.clone()
    }

    /// Saves `limit` as the most commits a graph holds and replaces every open tab's
    /// graph with one read with it, one generation later. A limit outside
    /// [`settings::GRAPH_COMMIT_LIMITS`] is refused and changes nothing; the same limit
    /// again replaces nothing. Without a settings file (measurement mode) it is kept for
    /// this run only.
    pub fn set_graph_commit_limit(&self, limit: u32) -> Result<()> {
        if !settings::GRAPH_COMMIT_LIMITS.contains(&limit) {
            return Err(CoreError::new(
                ErrorKind::Internal,
                "The number of commits loaded must be from 100 to 100,000.",
            ));
        }
        {
            let mut session = self.lock();
            if session.settings.graph_commit_limit == limit {
                return Ok(());
            }
            let mut next = session.settings.clone();
            next.graph_commit_limit = limit;
            self.keep_settings(&mut session, next)?;
        }
        // The person's latest choice wins: a limit raised for a tab's session goes with it.
        let open: Vec<RepoId> = {
            let mut graphs = self.lock_graphs();
            for slot in graphs.slots.values_mut() {
                slot.raised = None;
            }
            graphs.slots.keys().copied().collect()
        };
        for id in open {
            // A tab closed meanwhile has nothing to replace.
            let _ = self.replace_graph(id);
        }
        Ok(())
    }

    /// Whether a merge fast-forwards when it can, from the settings.
    pub fn merge_fast_forward(&self) -> bool {
        self.lock().settings.merge_fast_forward
    }

    /// What every merge the app runs, and its forecast, are told about fast-forwards: the
    /// one source for both, so the preview and the result cannot disagree.
    pub fn fast_forward(&self) -> FastForward {
        if self.merge_fast_forward() {
            FastForward::WhenPossible
        } else {
            FastForward::Never
        }
    }

    /// Saves whether a merge fast-forwards when it can; the next merge and the next
    /// forecast use it. Without a settings file (measurement mode) it is kept for this run
    /// only.
    pub fn set_merge_fast_forward(&self, on: bool) -> Result<()> {
        let mut session = self.lock();
        if session.settings.merge_fast_forward == on {
            return Ok(());
        }
        let mut next = session.settings.clone();
        next.merge_fast_forward = on;
        self.keep_settings(&mut session, next)?;
        Ok(())
    }

    /// Saves whether the conflicted files of an operation the app ran are resolved
    /// automatically when it stops. Without a settings file (measurement mode) it is kept
    /// for this run only.
    pub fn set_auto_resolve_conflicts(&self, on: bool) -> Result<()> {
        let mut session = self.lock();
        if session.settings.auto_resolve_conflicts == on {
            return Ok(());
        }
        let mut next = session.settings.clone();
        next.auto_resolve_conflicts = on;
        self.keep_settings(&mut session, next)?;
        Ok(())
    }

    /// Whether updates install automatically: `None` until the person has answered.
    pub fn auto_update(&self) -> Option<bool> {
        self.lock().settings.auto_update
    }

    /// Saves whether updates install automatically, which also answers the first start's
    /// question. Without a settings file (measurement mode) it is kept for this run only.
    pub fn set_auto_update(&self, on: bool) -> Result<()> {
        let mut session = self.lock();
        if session.settings.auto_update == Some(on) {
            return Ok(());
        }
        let mut next = session.settings.clone();
        next.auto_update = Some(on);
        self.keep_settings(&mut session, next)?;
        Ok(())
    }

    /// How a pull joins the upstream when the person does not choose, from the settings.
    pub fn pull_mode(&self) -> PullMode {
        self.lock().settings.pull_mode
    }

    /// Saves how a pull joins the upstream when the person does not choose; the next pull
    /// uses it. Without a settings file (measurement mode) it is kept for this run only.
    pub fn set_pull_mode(&self, mode: PullMode) -> Result<()> {
        let mut session = self.lock();
        if session.settings.pull_mode == mode {
            return Ok(());
        }
        let mut next = session.settings.clone();
        next.pull_mode = mode;
        self.keep_settings(&mut session, next)?;
        Ok(())
    }

    /// Seconds between background fetches, from the settings; 0: off.
    pub fn auto_fetch_seconds(&self) -> u32 {
        self.lock().settings.auto_fetch_seconds
    }

    /// Saves `seconds` as the time between background fetches: 0 turns them off, anything
    /// else is kept within [`settings::AUTO_FETCH_SECONDS`]. Returns the value saved.
    /// Without a settings file (measurement mode) it is kept for this run only.
    pub fn set_auto_fetch_seconds(&self, seconds: u32) -> Result<u32> {
        let seconds = settings::auto_fetch_seconds(f64::from(seconds));
        let mut session = self.lock();
        if session.settings.auto_fetch_seconds == seconds {
            return Ok(seconds);
        }
        let mut next = session.settings.clone();
        next.auto_fetch_seconds = seconds;
        self.keep_settings(&mut session, next)?;
        Ok(seconds)
    }

    /// The priority branches of open repository `id`, most significant first; empty when
    /// it has none.
    pub fn priority_branches(&self, id: RepoId) -> Result<Vec<String>> {
        Ok(self.priority_of(&self.repo(id)?))
    }

    /// Saves `names` as the priority branches of open repository `id`, most significant
    /// first, and returns every open tab of that repository whose folder is there (`id`
    /// included: worktrees of one repository share the list), whose graphs and panels must
    /// follow. More than [`settings::MAX_PRIORITY_BRANCHES`] entries (checked first), or an
    /// entry that is neither a branch name nor an accepted pattern, is refused and changes
    /// nothing; repeats are dropped after that check, the first kept. A name not on the
    /// saved list whose branch exists but would get no place (the list with its patterns
    /// already stands for 16 branches before it) is refused with [`NO_PLACE`]: an entry that
    /// can get no place is never added. An empty list removes the repository's entry. The same list again saves
    /// nothing and returns no tabs. Without a settings file (measurement mode) it is kept
    /// for this run only.
    pub fn set_priority_branches(&self, id: RepoId, names: Vec<String>) -> Result<Vec<RepoId>> {
        if names.len() > settings::MAX_PRIORITY_BRANCHES {
            return Err(CoreError::new(
                ErrorKind::Internal,
                format!(
                    "The priority list holds at most {} branches.",
                    settings::MAX_PRIORITY_BRANCHES
                ),
            ));
        }
        check_priority_names(&names)?;
        let mut list: Vec<String> = Vec::with_capacity(names.len());
        for name in names {
            if !list.contains(&name) {
                list.push(name);
            }
        }
        // A name can lose its place only to the patterns, and only an added name is
        // refused: the branches are read only when the list holds a pattern and a name the
        // saved list does not hold. A move, a removal, or a pattern added or removed never
        // reads them, so it can never be refused or failed by that read.
        let stored = self.priority_of(&self.repo(id)?);
        let added: Vec<&String> = list
            .iter()
            .filter(|e| !priority_glob::is_pattern(e) && !stored.contains(e))
            .collect();
        if !added.is_empty() && list.iter().any(|e| priority_glob::is_pattern(e)) {
            // Outside the session lock: reading the branches and expanding take time, and
            // the check only decides whether to refuse. What is saved below is the list as
            // sent and validated, so a list saved meanwhile by another press changes
            // nothing here: the last save wins, as for every save of the list.
            #[cfg(test)]
            BRANCH_READS.with(|n| n.set(n.get() + 1));
            let locals = priority_glob::local_branches(&self.repo(id)?)?;
            let placed = priority_glob::expand(&list, &locals);
            if added
                .iter()
                .any(|e| locals.contains(e) && !placed.contains(e))
            {
                return Err(CoreError::new(ErrorKind::Internal, NO_PLACE));
            }
        }
        let tabs = self.change_priority(id, |_| Some(list))?;
        Ok(tabs)
    }

    /// Branch `from` of open repository `id` was renamed to `to` in the app: when `from`
    /// is on the repository's priority list by name (a pattern is never rewritten), `to` takes its place and every open tab of the
    /// repository whose folder is there is returned, as `AppState::set_priority_branches`
    /// does. When it is not, nothing is saved and no tab is returned.
    pub fn rename_priority_branch(&self, id: RepoId, from: &str, to: &str) -> Result<Vec<RepoId>> {
        self.change_priority(id, |list| {
            // Only a name follows a rename: a pattern is never rewritten, even if asked.
            let at = list
                .iter()
                .position(|name| name == from && !priority_glob::is_pattern(name))?;
            // `to` may already be on the list, as a name with no branch: its first place is kept.
            let mut next: Vec<String> = Vec::with_capacity(list.len());
            for (i, name) in list.iter().enumerate() {
                let name = if i == at { to } else { name.as_str() };
                if !next.iter().any(|n| n == name) {
                    next.push(name.to_string());
                }
            }
            Some(next)
        })
    }

    /// The priority list saved for `repo`'s repository; empty when there is none.
    fn priority_of(&self, repo: &Repo) -> Vec<String> {
        self.lock()
            .settings
            .priority_branches
            .get(&path_string(repo.common_dir()))
            .cloned()
            .unwrap_or_default()
    }

    /// Saves the priority list `next` makes of open repository `id`'s current one, unless
    /// it returns `None` or the same list. Returns every open tab of the repository whose
    /// folder is there after a save, none otherwise. The list is read and saved under one
    /// hold of the session lock, so no other change of it falls between.
    pub(crate) fn change_priority(
        &self,
        id: RepoId,
        next: impl FnOnce(&[String]) -> Option<Vec<String>>,
    ) -> Result<Vec<RepoId>> {
        let key = path_string(self.repo(id)?.common_dir());
        let tabs: Vec<RepoId> = {
            let mut session = self.lock();
            let current = session
                .settings
                .priority_branches
                .get(&key)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let Some(list) = next(current).filter(|list| list.as_slice() != current) else {
                return Ok(Vec::new());
            };
            let mut settings = session.settings.clone();
            if list.is_empty() {
                settings.priority_branches.remove(&key);
            } else {
                settings.priority_branches.insert(key.clone(), list);
            }
            self.keep_settings(&mut session, settings)?;
            session
                .tabs
                .iter()
                .filter(|(_, tab)| {
                    tab.repo()
                        .is_some_and(|r| path_string(r.common_dir()) == key)
                })
                .map(|(tab, _)| *tab)
                .collect()
        };
        Ok(tabs
            .into_iter()
            .filter(|tab| !lock(&self.gone).contains(tab))
            .collect())
    }

    /// The theme in the settings.
    pub fn theme(&self) -> Theme {
        self.lock().settings.theme
    }

    /// Saves `theme` in the settings. Touches nothing else: in particular, tabs saved
    /// and not yet restored are still restored. Only the tests call it.
    #[cfg(test)]
    pub fn set_theme(&self, theme: Theme) -> Result<()> {
        self.set_theme_applied(theme, |_| {})
    }

    /// Saves `theme` in the settings and touches nothing else (saved tabs not yet restored
    /// are still restored), then runs `apply` (the window's appearance) with the theme
    /// saved, when it changed; the next theme is saved only after that, so the window
    /// takes them in the order they were saved. `apply` runs with no session lock held.
    pub fn set_theme_applied(&self, theme: Theme, apply: impl FnOnce(Theme)) -> Result<()> {
        let _order = lock(&self.theme_order);
        {
            let mut session = self.lock();
            if session.settings.theme == theme {
                return Ok(());
            }
            let mut next = session.settings.clone();
            next.theme = theme;
            self.keep_settings(&mut session, next)?;
        }
        apply(theme);
        Ok(())
    }

    /// The environment terminals start from: the login-shell environment looked up once
    /// at launch for `git` children (or its fallback), never looked up again.
    pub fn terminal_env(&self) -> Result<EnvSource> {
        let writes = self
            .writes
            .get()
            .ok_or_else(|| CoreError::new(ErrorKind::Internal, "The terminal is not ready yet."))?;
        Ok(writes.env.clone())
    }

    /// Starts a terminal for open tab `id` and returns its session id. `start` gets the
    /// repository's root, the new session's id and the window its output is sent within,
    /// and starts the session.
    ///
    /// One session per tab: a session the tab already has is replaced, and ended. A tab
    /// closed or gone while the session started has it ended at once (`NotARepo`). A
    /// shell that exited before its session was registered has it ended at once too
    /// (its exit, reported meanwhile, could not end it).
    pub fn term_open(
        &self,
        id: RepoId,
        start: impl FnOnce(&Path, u32, Arc<OutputWindow>, ExitSeen) -> Result<TermSession>,
    ) -> Result<u32> {
        let root = self.repo(id)?.workdir().to_path_buf();
        let term = {
            let mut terminals = lock(&self.terminals);
            terminals.last += 1;
            terminals.last
        };
        let window = Arc::new(OutputWindow::new(OUTPUT_WINDOW));
        let exit_seen = ExitSeen::default();
        let session = Arc::new(start(&root, term, window.clone(), exit_seen.clone())?);
        let terminal = Terminal {
            repo: id,
            session,
            window,
        };
        let replaced = {
            let mut terminals = lock(&self.terminals);
            let replaced = terminals.take_tab(id);
            terminals.open.insert(term, terminal.clone());
            replaced
        };
        for old in replaced {
            old.end();
        }
        // The session's exit callback may have run before the insert above, finding
        // nothing to end: end it here. Not merely because the shell has exited: its
        // output and exit marker may not have been passed on yet, and ending the session
        // would drop them; the exit callback, which follows them, finds it registered.
        if exit_seen.seen() {
            self.term_exited(term);
            return Ok(term);
        }
        // `close` and `mark_gone` end a tab's terminals after the tab is closed or
        // marked: if that happened before the insert above, end this one here.
        if let Err(e) = self.repo(id) {
            let _ = self.term_close(term);
            return Err(e);
        }
        Ok(term)
    }

    /// Open session `term`; refused when no such session is open.
    pub fn term(&self, term: u32) -> Result<Arc<TermSession>> {
        lock(&self.terminals)
            .open
            .get(&term)
            .map(|t| t.session.clone())
            .ok_or_else(term_closed)
    }

    /// The interface has processed `bytes` more of session `term`'s output; refused when
    /// no such session is open. Clamped to what is outstanding.
    pub fn term_ack(&self, term: u32, bytes: u32) -> Result<()> {
        let window = lock(&self.terminals)
            .open
            .get(&term)
            .map(|t| t.window.clone())
            .ok_or_else(term_closed)?;
        window.ack(usize::try_from(bytes).unwrap_or(usize::MAX));
        Ok(())
    }

    /// Session `term`'s shell exited by itself: what it left running is ended, but its
    /// output still drains to the interface under the window, up to the exit marker. The
    /// session stays registered until its tab closes, a new session replaces it, or
    /// `term_close`; each of those closes its window, which frees a pump whose interface
    /// stopped acknowledging. Nothing when `term` is not registered.
    pub fn term_exited(&self, term: u32) {
        let exited = lock(&self.terminals).open.get(&term).cloned();
        if let Some(terminal) = exited {
            terminal.session.end();
        }
    }

    /// Ends every terminal, output included, when the app exits: readers stop waiting
    /// for a web view that no longer acknowledges.
    pub fn end_all_terminals(&self) {
        let all: Vec<Terminal> = lock(&self.terminals).open.drain().map(|(_, t)| t).collect();
        for terminal in all {
            terminal.end();
        }
    }

    /// Ends session `term`; refused when no such session is open.
    pub fn term_close(&self, term: u32) -> Result<()> {
        let removed = lock(&self.terminals).open.remove(&term);
        removed.ok_or_else(term_closed)?.end();
        Ok(())
    }

    /// Ends every terminal of tab `id`.
    fn end_terminals(&self, id: RepoId) {
        let ended = lock(&self.terminals).take_tab(id);
        for terminal in ended {
            terminal.end();
        }
    }

    /// Makes tab `id` the active one.
    pub fn activate(&self, id: RepoId) -> Result<()> {
        self.change(|s| {
            s.active = s.index_of(id)?;
            Ok(())
        })
    }

    /// The open tabs, each with its HEAD, numbered by `seq`. The first call of a run
    /// reopens the tabs saved in the settings (see [`AppState::restore_saved`]); later
    /// calls (after every tab action, or a reloaded window) never remove a tab: HEAD is
    /// not read for a gone tab, and a tab whose HEAD cannot be read is kept, marked gone
    /// only if its repository no longer opens. Repositories are read with no lock held.
    /// Only the tests call it.
    #[cfg(test)]
    pub fn restore(&self) -> Result<SessionState> {
        self.restore_telling(|_| {})
    }

    /// [`AppState::restore`], telling `gone` of each tab it finds gone.
    pub fn restore_telling(&self, gone: impl Fn(RepoId)) -> Result<SessionState> {
        let mut first = self.restore_saved()?;
        first.notices.append(&mut lock(&self.notices));
        let (ticket, readable): (u32, Vec<(RepoId, Repo)>) = {
            let mut session = self.lock();
            session.head_reads += 1;
            let gone = lock(&self.gone);
            let readable = session
                .tabs
                .iter()
                .filter(|(id, _)| !gone.contains(id))
                .filter_map(|(id, tab)| Some((*id, tab.repo()?.clone())))
                .collect();
            (session.head_reads, readable)
        };
        let (mut heads, mut lost) = (Vec::new(), Vec::new());
        for (id, repo) in readable {
            match repo.head() {
                Ok(head) => heads.push((id, head)),
                // Kept either way: a read can fail for a moment (a ref being rewritten).
                Err(_) if Repo::open(repo.workdir()).is_err() => lost.push(id),
                Err(_) => {}
            }
        }
        #[cfg(test)]
        if let Some(hook) = self.before_heads_apply.get() {
            hook();
        }
        let state = self.change(|s| {
            let open = |s: &Session, id: RepoId| s.tabs.iter().any(|(tab, _)| *tab == id);
            for (id, head) in heads {
                // A newer read already applied for this tab keeps its HEAD.
                let newer = s.head_tickets.get(&id).is_some_and(|t| *t > ticket);
                if open(s, id) && !newer {
                    s.heads.insert(id, head);
                    s.head_tickets.insert(id, ticket);
                }
            }
            // As `mark_gone` does: only open tabs, under `session`.
            lost.retain(|id| open(s, *id));
            lock(&self.gone).extend(lost.iter().copied());
            s.answers += 1;
            Ok(SessionState {
                tabs: s
                    .tabs
                    .iter()
                    .map(|(id, tab)| tab_info(*id, tab, s.heads.get(id).cloned()))
                    .collect(),
                active: s.active as u32,
                recent: s.settings.recent.clone(),
                dropped: first.dropped,
                notices: first.notices,
                seq: s.answers,
            })
        })?;
        for id in lost {
            self.end_terminals(id);
            gone(id);
        }
        Ok(state)
    }

    /// Reopens the tabs saved in the settings, once per run, ahead of any tab opened
    /// before it (which stays active). A saved path that exists and is not a repository loses its
    /// tab and leaves the recent list; one that cannot be reached (missing, perhaps on a
    /// volume not mounted, or unreadable) keeps its tab as a gone tab and stays in the
    /// recent list. The paths are opened with no lock held.
    fn restore_saved(&self) -> Result<FirstRestore> {
        let saved = {
            let s = self.lock();
            (!s.restored).then(|| s.saved.clone())
        };
        let Some((paths, saved_active)) = saved else {
            return Ok(FirstRestore::default());
        };
        let opened: Vec<(String, Saved)> = paths
            .into_iter()
            .map(|path| {
                let saved = open_saved(&path);
                (path, saved)
            })
            .collect();
        let mut first = FirstRestore::default();
        self.change(|s| {
            if s.restored {
                return Ok(());
            }
            s.restored = true;
            // Tabs opened before the restore: the saved tabs go ahead of them, and the
            // active one stays active.
            let meanwhile = std::mem::take(&mut s.tabs);
            let active_meanwhile = s.active;
            s.active = 0;
            for (i, (path, saved)) in opened.into_iter().enumerate() {
                let open = |tabs: &[(RepoId, Tab)]| {
                    tabs.iter().any(|(_, tab)| tab.path() == Path::new(&path))
                };
                if open(&s.tabs) || open(&meanwhile) {
                    continue; // saved twice, or opened meanwhile
                }
                let tab = match saved {
                    Saved::Open(repo) => Tab::Open(repo),
                    Saved::Unreachable(notice) => {
                        first.notices.push(notice);
                        Tab::Unreachable(PathBuf::from(&path))
                    }
                    // Told through `dropped`, which the interface words.
                    Saved::NotARepo => {
                        first.dropped.push(path);
                        continue;
                    }
                };
                // The saved active tab, or the nearest survivor to its left.
                if i <= saved_active {
                    s.active = s.tabs.len();
                }
                s.tabs.push((RepoId(s.next_id), tab));
                s.next_id += 1;
            }
            if !meanwhile.is_empty() {
                s.active = s.tabs.len() + active_meanwhile;
            }
            s.tabs.extend(meanwhile);
            s.settings.recent.retain(|p| !first.dropped.contains(p));
            Ok(())
        })?;
        Ok(first)
    }

    /// Takes the session lock, recovering it after a panic elsewhere; the tests count each
    /// take.
    fn lock(&self) -> MutexGuard<'_, Session> {
        #[cfg(test)]
        self.session_takes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // A panic while holding the lock leaves the session usable: every change is
        // applied to a copy and swapped in whole.
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many times the session lock has been taken so far (tests only).
    #[cfg(test)]
    pub(crate) fn session_takes(&self) -> usize {
        self.session_takes.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Starts a watcher for each open tab that has none and drops those of closed tabs.
    fn sync_watchers(&self) {
        let Some(start) = self.start_watch.get() else {
            return;
        };
        let mut watchers = lock(&self.watchers);
        let tabs = self.lock().tabs.clone();
        watchers.retain(|id, _| tabs.iter().any(|(tab, _)| tab == id));
        for (id, tab) in tabs {
            let Some(repo) = tab.repo() else {
                continue;
            };
            if watchers.contains_key(&id) {
                continue;
            }
            match start(id, repo) {
                Ok(watcher) => {
                    watchers.insert(id, watcher);
                }
                // The tab still works; it only misses changes made outside GitPerseus.
                Err(e) => eprintln!("perseus: {}", e.message),
            }
        }
    }

    /// Tells `sentence` in the next session answer, once until then.
    pub fn tell(&self, sentence: &str) {
        let mut notices = lock(&self.notices);
        if !notices.iter().any(|n| n == sentence) {
            notices.push(sentence.into());
        }
    }

    /// Writes `settings` to the file in `dir`, made durable before it replaces the file.
    fn write_settings(&self, dir: &Path, settings: &Settings) -> Result<()> {
        #[cfg(test)]
        if let Some(hook) = self.on_settings_write.get() {
            hook();
        }
        settings::save(dir, settings, true)
    }

    /// Saves `next` as the settings and keeps it in `session`, with what was not written
    /// yet. Kept for this run only when there is nowhere to save (measurement mode, or a
    /// settings file that could not be read).
    fn keep_settings(&self, session: &mut Session, next: Settings) -> Result<()> {
        if let Some(dir) = &self.settings_dir {
            let seq = session.settings_seq + 1;
            let mut saves = lock(&self.saves);
            self.write_settings(dir, &next)?;
            *saves = Saves {
                tried: seq,
                written: seq,
            };
            session.settings_seq = seq;
        }
        session.settings = next;
        Ok(())
    }

    /// Writes `settings`, number `seq`, unless newer settings were tried first (they hold
    /// this change too). Called with no lock held.
    fn save_unless_newer(&self, dir: &Path, seq: u64, settings: &Settings) -> Result<()> {
        #[cfg(test)]
        if let Some(hook) = self.before_save.get() {
            hook(seq);
        }
        let mut saves = lock(&self.saves);
        if seq <= saves.tried {
            return Ok(());
        }
        saves.tried = seq;
        self.write_settings(dir, settings)?;
        saves.written = seq;
        Ok(())
    }

    /// Writes what is not written yet (a change of the active tab, or a save that failed),
    /// at exit.
    /// A save under way when it is called finishes first: it waits for the saves lock.
    pub fn save_at_exit(&self) {
        let session = self.lock();
        let Some(dir) = &self.settings_dir else {
            return;
        };
        let mut saves = lock(&self.saves);
        let seq = session.settings_seq;
        if saves.written >= seq {
            return;
        }
        saves.tried = saves.tried.max(seq);
        match self.write_settings(dir, &session.settings) {
            Ok(()) => saves.written = seq,
            Err(e) => eprintln!("perseus: {}", e.message),
        }
    }

    /// Applies `f` to a copy of the session, saves the settings it implies, and keeps
    /// the copy if `f` succeeds. A save that fails is said in the next session answer
    /// (once until that answer) and tried again at the next change.
    fn change<T>(&self, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut session = self.lock();
        let mut next = session.clone();
        let out = f(&mut next)?;
        let open: Vec<String> = next
            .tabs
            .iter()
            .map(|(_, tab)| path_string(tab.path()))
            .collect();
        let active = open.get(next.active).cloned();
        if next.restored {
            next.settings.open_tabs = open;
        } else {
            // Not restored yet: the saved tabs stay saved, ahead of any opened meanwhile.
            let mut tabs = next.saved.0.clone();
            tabs.extend(open.into_iter().filter(|p| !next.saved.0.contains(p)));
            next.settings.open_tabs = tabs;
        }
        next.settings.active_tab = match active {
            Some(path) => next
                .settings
                .open_tabs
                .iter()
                .position(|p| *p == path)
                .unwrap_or(0),
            None if next.restored => 0,
            None => next.saved.1,
        };
        let tabs = &next.tabs;
        next.heads
            .retain(|id, _| tabs.iter().any(|(tab, _)| tab == id));
        next.head_tickets
            .retain(|id, _| tabs.iter().any(|(tab, _)| tab == id));
        let mut save = None;
        if let Some(dir) = &self.settings_dir
            && next.settings != session.settings
        {
            // A change of the active tab alone waits for the next save, or the exit.
            next.settings_seq += 1;
            if settings::needs_sync(&session.settings, &next.settings) {
                save = Some((dir, next.settings_seq, next.settings.clone()));
            }
        }
        *session = next;
        self.tabs_changes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        drop(session);
        // Written with the session lock released, so commands read the session meanwhile.
        // The change is kept either way; a failed save is said, and tried again.
        if let Some((dir, seq, settings)) = save
            && self.save_unless_newer(dir, seq, &settings).is_err()
        {
            self.tell(SETTINGS_UNSAVED);
        }
        self.sync_watchers();
        self.sync_graphs();
        self.session_changed();
        Ok(out)
    }
}

impl Session {
    /// Where tab `id` is in `tabs`; the closed-tab error when it is not there.
    fn index_of(&self, id: RepoId) -> Result<usize> {
        self.tabs
            .iter()
            .position(|(tab, _)| *tab == id)
            .ok_or_else(closed)
    }
}

/// What the tab bar shows of tab `id`, with `head` as last read.
fn tab_info(id: RepoId, tab: &Tab, head: Option<HeadState>) -> RepoInfo {
    let name = match tab {
        Tab::Open(repo) => repo.name(),
        Tab::Unreachable(path) => path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path_string(path)),
    };
    RepoInfo {
        id,
        name,
        path: path_string(tab.path()),
        head,
    }
}

/// Opens saved tab path `path` at launch and says what becomes of its tab; a notice's path
/// and the core's reason in it are each made one line by [`perseus_core::one_line`].
fn open_saved(path: &str) -> Saved {
    let dir = Path::new(path);
    let error = match Repo::open(dir) {
        Ok(repo) if repo.workdir() == dir => return Saved::Open(repo),
        // A repository above it: this folder is not one any more.
        Ok(_) => None,
        Err(e) => Some(e),
    };
    // The path and the core's reason made one line: neither can add a line to the notice
    // or reorder it.
    let cannot = |why: String| {
        Saved::Unreachable(format!(
            "{} {why}. Its tab stays, unavailable, until you close it; open the folder again \
             once it is back.",
            perseus_core::one_line(path)
        ))
    };
    match dir.try_exists() {
        Ok(false) => cannot(
            "cannot be found: it was moved or deleted, or it is on a volume that is not \
             mounted"
                .into(),
        ),
        Ok(true) if !dir.join(".git").exists() => Saved::NotARepo,
        Ok(true) => cannot(match error {
            Some(e) => format!(
                "could not be opened: {}",
                perseus_core::one_line(e.message.trim_end_matches('.'))
            ),
            None => "could not be opened as a Git repository".into(),
        }),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            cannot("cannot be reached: GitPerseus is not allowed to look into its folder".into())
        }
        Err(_) => cannot("cannot be reached".into()),
    }
}

/// `path` as text, for the settings and the interface; a part that is not UTF-8 becomes
/// U+FFFD.
fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Locks `mutex`, recovering it after a panic elsewhere: what it guards stays consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// `8-4-4-4-12` hexadecimal digits with hyphens, as `crypto.randomUUID()` makes.
fn is_canonical_uuid(s: &str) -> bool {
    s.len() == 36
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// The error for a tab that is no longer open (`NotARepo`).
fn closed() -> CoreError {
    CoreError::new(ErrorKind::NotARepo, "That repository is no longer open.")
}

/// The error for a terminal session that is no longer open.
fn term_closed() -> CoreError {
    CoreError::new(ErrorKind::Io, "That terminal is no longer open.")
}

/// The refusal of a branch added to a priority list that already stands for 16 branches.
pub(crate) const NO_PLACE: &str = "16 branches are priority branches already. Remove a name or a pattern under Priority branches… first.";

#[cfg(test)]
thread_local! {
    /// How many times `set_priority_branches` read the local branches on this thread.
    pub(crate) static BRANCH_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Refuses `names` for the priority list when one is neither a branch name nor a pattern
/// the list accepts (see [`check_priority_pattern`]).
pub(crate) fn check_priority_names<S: AsRef<str>>(names: &[S]) -> Result<()> {
    for name in names.iter().map(AsRef::as_ref) {
        if priority_glob::is_pattern(name) {
            check_priority_pattern(name)?;
        } else if !is_branch_name(name) {
            return Err(CoreError::new(
                ErrorKind::Internal,
                // Fixed: the text came from the interface and is not repeated.
                "That is not a branch name.",
            ));
        }
    }
    Ok(())
}

/// Refuses `pattern` for the priority list when `priority_glob::pattern_refusal` gives a
/// reason (no wildcard among them). The sentence is fixed: the text given is not repeated,
/// since it comes from the interface and may be anything.
pub(crate) fn check_priority_pattern(pattern: &str) -> Result<()> {
    match priority_glob::pattern_refusal(pattern) {
        Some(why) => Err(CoreError::new(ErrorKind::Internal, why)),
        None => Ok(()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_git;
    use std::process::Command;

    /// A temp folder holding a config dir and real repositories made with `git init`.
    pub(crate) struct Fixture {
        root: tempfile::TempDir,
    }

    impl Fixture {
        pub(crate) fn new() -> Self {
            Self {
                root: tempfile::tempdir().unwrap(),
            }
        }
        fn base(&self) -> PathBuf {
            self.root.path().canonicalize().unwrap()
        }
        fn config(&self) -> PathBuf {
            self.base().join("config")
        }
        pub(crate) fn repo(&self, name: &str) -> PathBuf {
            let dir = self.base().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let ok = test_git::git(&dir)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success();
            assert!(ok);
            dir
        }
        pub(crate) fn state(&self) -> AppState {
            AppState::new(self.config(), perseus_core::platform::locate_git())
        }
    }

    /// macOS keeps the app's SSH key folder next to its settings, whether or not the local
    /// data folder is given; measurement mode keeps none.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_key_folder_stays_next_to_the_settings_on_macos() {
        let f = Fixture::new();
        let expected = f.config().join("ssh");
        assert_eq!(f.state().github_key_dir(), Some(expected.clone()));
        let with_local = f.state().with_local_data_dir(f.base().join("local"));
        assert_eq!(with_local.github_key_dir(), Some(expected));
        let none = AppState::without_settings(perseus_core::platform::locate_git())
            .with_local_data_dir(f.base().join("local"));
        assert_eq!(none.github_key_dir(), None);
    }

    /// Without the askpass helper, or without the prompt service, Git cannot ask for a
    /// password: that is said at startup, not left to a failing `/usr/bin/false`.
    #[test]
    fn a_missing_credential_helper_is_reported() {
        let parent = tempfile::tempdir().unwrap();
        let no_service = AppState::without_settings(perseus_core::platform::locate_git());
        let notice = no_service.prompt_notice().expect("no service");
        assert!(notice.contains("could not start"), "{notice}");

        let missing = AppState::without_settings(perseus_core::platform::locate_git());
        let hub = PromptHub::start(parent.path(), |_| {}).unwrap();
        missing.use_prompts(hub.clone(), None);
        let notice = missing.prompt_notice().expect("no helper");
        assert!(notice.contains("perseus-askpass"), "{notice}");
        assert!(notice.contains("password"), "{notice}");

        let found = AppState::without_settings(perseus_core::platform::locate_git());
        found.use_prompts(hub.clone(), Some(PathBuf::from("/bin/sh")));
        assert_eq!(found.prompt_notice(), None);
        hub.shutdown();
    }

    #[test]
    fn without_settings_neither_reads_nor_writes_the_settings_file() {
        let f = Fixture::new();
        let a = f.repo("a");
        f.state().open(&f.repo("saved")).unwrap();
        let before = std::fs::read(f.config().join("settings.json")).unwrap();

        let state = AppState::without_settings(perseus_core::platform::locate_git());
        state.open(&a).unwrap();
        let s = state.restore().unwrap();
        let names: Vec<_> = s.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a"], "saved tabs are not restored");
        assert!(s.recent.iter().all(|p| !p.ends_with("saved")));
        state.close(s.tabs[0].id).unwrap();

        let after = std::fs::read(f.config().join("settings.json")).unwrap();
        assert_eq!(before, after);
    }

    /// B2: a settings file that is there and cannot be read is never saved over: the run
    /// uses the defaults, saves nothing, and says so once.
    #[cfg(unix)]
    #[test]
    fn settings_that_cannot_be_read_are_left_alone_and_said_once() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let a = f.repo("a");
        f.state().open(&f.repo("saved")).unwrap();
        let file = f.config().join("settings.json");
        let before = std::fs::read(&file).unwrap();
        let mode = |m| std::fs::set_permissions(&file, std::fs::Permissions::from_mode(m));
        mode(0o000).unwrap();

        let state = f.state();
        let s = state.restore().unwrap();
        assert!(s.tabs.is_empty(), "the defaults: no saved tabs");
        assert_eq!(s.notices, [SETTINGS_UNREADABLE]);
        let id = state.open(&a).unwrap().id;
        state.set_theme(Theme::Dark).unwrap();
        state.set_graph_commit_limit(500).unwrap();
        state.set_merge_fast_forward(true).unwrap();
        state.set_pull_mode(PullMode::Rebase).unwrap();
        state.set_auto_fetch_seconds(0).unwrap();
        state
            .set_priority_branches(id, vec!["main".into()])
            .unwrap();
        let s = state.restore().unwrap();
        assert!(s.notices.is_empty(), "said once: {:?}", s.notices);
        // Kept for this run.
        assert_eq!(state.theme(), Theme::Dark);
        state.close(id).unwrap();

        mode(0o600).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), before);
        let names: Vec<_> = std::fs::read_dir(f.config())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["settings.json"]);
    }

    #[test]
    fn both_constructors_give_a_working_writer_per_open_repository() {
        let f = Fixture::new();
        let a = f.repo("a");
        for state in [
            f.state(),
            AppState::without_settings(perseus_core::platform::locate_git()),
        ] {
            let id = state.open(&a).unwrap().id;
            assert_eq!(
                state.writer(id).err().map(|e| e.kind),
                Some(ErrorKind::Internal),
                "no writes before start_writes"
            );
            let env = test_git::git_env(&f.base(), Path::new("/dev/null"));
            let added = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let counter = added.clone();
            state.start_writes(EnvSource::fixed(env), move |_| {
                counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            });
            let writer = state.writer(id).unwrap();
            assert!(Arc::ptr_eq(&writer, &state.writer(id).unwrap()));
            assert_eq!(writer.repo().workdir(), a.as_path());

            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let cmd = perseus_core::write::GitCmd::new(["rev-parse", "--git-dir"]);
            rt.block_on(writer.run(cmd)).unwrap();
            assert_eq!(state.oplog_list().len(), 1);
            assert_eq!(added.load(std::sync::atomic::Ordering::SeqCst), 1);

            state.close(id).unwrap();
            assert_eq!(
                state.writer(id).err().map(|e| e.kind),
                Some(ErrorKind::NotARepo)
            );
        }
    }

    #[test]
    fn closing_a_tab_never_leaves_its_writer_behind() {
        let f = Fixture::new();
        let a = f.repo("a");
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let env = test_git::git_env(&f.base(), Path::new("/dev/null"));
        state.start_writes(EnvSource::fixed(env), |_| {});
        let writers = |state: &AppState| state.writers.lock().unwrap().len();

        // Sequential: a closed tab gets no writer, and close drops an existing one.
        let id = state.open(&a).unwrap().id;
        state.writer(id).unwrap();
        state.close(id).unwrap();
        assert_eq!(writers(&state), 0);
        assert!(state.writer(id).is_err());
        assert_eq!(writers(&state), 0);

        // Racing: `writer` and `close` on the same tab from two threads.
        for _ in 0..200 {
            let id = state.open(&a).unwrap().id;
            std::thread::scope(|scope| {
                scope.spawn(|| while state.writer(id).is_ok() {});
                scope.spawn(|| state.close(id).unwrap());
            });
            assert_eq!(writers(&state), 0, "a closed tab kept its writer");
        }
    }

    #[test]
    fn opening_an_open_repository_activates_its_tab() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        std::fs::create_dir(a.join("sub")).unwrap();
        let state = f.state();
        let first = state.open(&a).unwrap();
        state.open(&b).unwrap();
        let again = state.open(&a.join("sub")).unwrap();
        assert_eq!(again.id, first.id);
        let session = state.restore().unwrap();
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.active, 0);
        assert_eq!(session.recent[0], a.to_string_lossy());
    }

    #[test]
    fn closing_the_active_tab_activates_its_neighbour() {
        let f = Fixture::new();
        let state = f.state();
        let ids: Vec<_> = ["a", "b", "c"]
            .iter()
            .map(|n| state.open(&f.repo(n)).unwrap().id)
            .collect();
        state.activate(ids[1]).unwrap();
        state.close(ids[1]).unwrap();
        let s = state.restore().unwrap();
        assert_eq!(s.tabs[s.active as usize].id, ids[2]);
        state.close(ids[2]).unwrap();
        let s = state.restore().unwrap();
        assert_eq!(s.tabs[s.active as usize].id, ids[0]);
        assert_eq!(state.repo(ids[1]).unwrap_err().kind, ErrorKind::NotARepo);
    }

    fn watched(state: &AppState) -> Vec<RepoId> {
        let mut ids: Vec<_> = lock(&state.watchers).keys().copied().collect();
        ids.sort_by_key(|id| id.0);
        ids
    }

    #[test]
    fn each_open_tab_is_watched_until_it_closes() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        state.set_watcher(|_, repo| perseus_core::watch::watch(repo, |_| {}));
        assert_eq!(watched(&state), [a], "tabs already open are watched");
        let b = state.open(&f.repo("b")).unwrap().id;
        assert_eq!(watched(&state), [a, b]);
        assert!(state.is_watched(a) && state.is_watched(b));
        state.close(a).unwrap();
        assert_eq!(watched(&state), [b]);
        assert!(!state.is_watched(a));
    }

    #[test]
    fn a_tab_whose_folder_is_gone_fails_clearly() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        state.mark_gone(id);
        let err = state.repo(id).unwrap_err();
        assert_eq!(err.kind, ErrorKind::NotARepo);
        assert!(err.message.contains("is missing"), "{}", err.message);
        state.close(id).unwrap();
    }

    #[test]
    fn a_gone_tab_reopened_after_its_folder_returns_starts_fresh() {
        let f = Fixture::new();
        let state = f.state();
        state.set_watcher(|_, repo| perseus_core::watch::watch(repo, |_| {}));
        let path = f.repo("a");
        let b = state.open(&f.repo("b")).unwrap().id;
        let old = state.open(&path).unwrap().id;
        state.mark_gone(old);
        // The folder is back: opening it again replaces the dead tab in its place, with
        // a new id, a new watcher and a new graph; nothing of the old tab is kept.
        let fresh = state.open(&path).unwrap().id;
        assert_ne!(fresh, old);
        assert!(!state.is_gone(fresh).unwrap());
        state.repo(fresh).unwrap();
        assert_eq!(state.graph(fresh).unwrap().generation, 0);
        assert_eq!(watched(&state), [b, fresh]);
        assert_eq!(state.is_gone(old).unwrap_err().kind, ErrorKind::NotARepo);
        assert!(!lock(&state.gone).contains(&old));
        let s = state.restore().unwrap();
        assert_eq!(
            s.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            [b, fresh],
            "same place in the tab order"
        );
        assert_eq!(s.tabs[s.active as usize].id, fresh);

        // Closing a gone tab forgets it entirely.
        state.mark_gone(fresh);
        state.close(fresh).unwrap();
        assert!(lock(&state.gone).is_empty());
    }

    #[test]
    fn a_late_gone_report_for_a_tab_no_longer_open_is_ignored() {
        let f = Fixture::new();
        let state = f.state();
        let path = f.repo("a");
        let old = state.open(&path).unwrap().id;
        state.mark_gone(old);
        let fresh = state.open(&path).unwrap().id;
        // The old watcher's report, still in flight, arrives after the replacement.
        state.mark_gone(old);
        assert!(!lock(&state.gone).contains(&old));
        state.close(fresh).unwrap();
        state.mark_gone(fresh);
        state.mark_gone(RepoId(999));
        assert!(lock(&state.gone).is_empty());
    }

    /// Adds `n` commits to the repository at `dir` in one `git fast-import`.
    fn add_commits(dir: &Path, n: usize) {
        let mut stream = String::new();
        for i in 0..n {
            let (at, message) = (1_600_000_000 + i, format!("c{i}"));
            stream.push_str(&format!(
                "commit refs/heads/main\ncommitter T <t@example.com> {at} +0000\ndata {}\n{message}\n",
                message.len()
            ));
        }
        let mut child = test_git::git(dir)
            .args(["fast-import", "--quiet"])
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(child.stdin.as_mut().unwrap(), stream.as_bytes()).unwrap();
        assert!(child.wait().unwrap().success());
        let ok = test_git::git(dir)
            .args(["symbolic-ref", "HEAD", "refs/heads/main"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
    }

    /// Waits until open repository `id`'s current graph is complete; returns it.
    fn complete_graph(state: &AppState, id: RepoId) -> Arc<Graph> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            let graph = state.graph(id).unwrap();
            if graph.store.len().complete {
                return graph;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "graph did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[test]
    fn a_new_commit_limit_is_saved_and_restarts_every_open_graph() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        add_commits(&a, 150);
        add_commits(&b, 120);
        let state = f.state();
        assert_eq!(state.graph_commit_limit(), 1000);
        let a = state.open(&a).unwrap().id;
        let b = state.open(&b).unwrap().id;
        let len = complete_graph(&state, a).store.len();
        assert_eq!((len.known, len.truncated), (150, false));

        // Outside the range: refused, nothing saved, nothing restarted.
        for wrong in [99, 100_001] {
            let e = state.set_graph_commit_limit(wrong).unwrap_err();
            assert!(e.message.contains("100 to 100,000"), "{}", e.message);
        }
        assert_eq!(settings::load(&f.config()).graph_commit_limit, 1000);
        assert_eq!(state.graph(a).unwrap().generation, 0);

        state.set_graph_commit_limit(100).unwrap();
        assert_eq!(state.graph_commit_limit(), 100);
        assert_eq!(settings::load(&f.config()).graph_commit_limit, 100);
        for (id, generation) in [(a, 1), (b, 1)] {
            let graph = complete_graph(&state, id);
            assert_eq!(graph.generation, generation);
            let len = graph.store.len();
            assert_eq!((len.known, len.truncated), (100, true));
        }
        // The same limit again changes nothing.
        state.set_graph_commit_limit(100).unwrap();
        assert_eq!(state.graph(a).unwrap().generation, 1);
        // A later start uses the saved limit.
        drop(state);
        assert_eq!(f.state().graph_commit_limit(), 100);
    }

    #[test]
    fn a_commit_limit_set_without_settings_is_never_written() {
        let f = Fixture::new();
        let a = f.repo("a");
        add_commits(&a, 150);
        f.state().open(&f.repo("saved")).unwrap();
        let before = std::fs::read(f.config().join("settings.json")).unwrap();
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        state.set_graph_commit_limit(100).unwrap();
        let id = state.open(&a).unwrap().id;
        assert_eq!(complete_graph(&state, id).store.len().known, 100);
        assert_eq!(
            std::fs::read(f.config().join("settings.json")).unwrap(),
            before
        );
    }

    /// B31: a session change whose save fails still happens; the failure is said once,
    /// in the next session answer, and the next change tries the save again.
    #[cfg(unix)]
    #[test]
    fn a_failed_save_keeps_the_change_and_says_so_once() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        let state = f.state();
        state.open(&a).unwrap();
        let config = f.config();
        let mode = |m| std::fs::set_permissions(&config, std::fs::Permissions::from_mode(m));
        mode(0o500).unwrap();
        let opened = state.open(&b);
        let s = state.restore();
        let again = state.restore();
        mode(0o700).unwrap();
        let b = opened.unwrap().id;
        let s = s.unwrap();
        assert_eq!(s.tabs.len(), 2);
        assert_eq!(
            s.notices,
            [
                "Your open tabs and recent repositories could not be saved. GitPerseus keeps them \
              for this run and tries again the next time a tab opens or closes or a setting \
              changes."
            ]
        );
        assert!(again.unwrap().notices.is_empty(), "said once");
        assert_eq!(settings::load(&f.config()).open_tabs.len(), 1);
        // Writable again: the next change saves everything.
        state.close(b).unwrap();
        state.open(&f.repo("c")).unwrap();
        assert_eq!(settings::load(&f.config()).open_tabs.len(), 2);
    }

    /// B17: a change of the active tab alone is not written at once (every write reaches
    /// the disk before it replaces the file, and a tab click is not worth that): it goes
    /// with the next save, or at exit.
    #[test]
    fn a_change_of_the_active_tab_alone_is_saved_with_the_next_save_or_at_exit() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        let b = state.open(&f.repo("b")).unwrap().id;
        let file = f.config().join("settings.json");
        let before = std::fs::read_to_string(&file).unwrap();
        state.activate(a).unwrap();
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            before,
            "not written"
        );
        assert_eq!(state.restore().unwrap().active, 0);
        state.save_at_exit();
        assert_eq!(settings::load(&f.config()).active_tab, 0);
        // With nothing left unsaved, exit writes nothing.
        std::fs::remove_file(&file).unwrap();
        state.save_at_exit();
        assert!(!file.exists());
        // The next save takes it along.
        state.activate(b).unwrap();
        assert!(!file.exists());
        state.set_theme(Theme::Dark).unwrap();
        assert_eq!(settings::load(&f.config()).active_tab, 1);
    }

    /// B3: a repository opened before the saved tabs are restored (in the moment between
    /// the restore's check and its change, say) does not lose them: they stay in the
    /// settings meanwhile, and the restore still opens them, ahead of it.
    #[test]
    fn a_repository_opened_before_the_restore_keeps_the_saved_tabs() {
        let f = Fixture::new();
        let (s1, s2, a) = (f.repo("s1"), f.repo("s2"), f.repo("a"));
        {
            let state = f.state();
            state.open(&s1).unwrap();
            state.open(&s2).unwrap();
        }
        let path = |p: &PathBuf| p.to_string_lossy().into_owned();
        let state = f.state();
        let opened = state.open(&a).unwrap().id;
        let saved = settings::load(&f.config());
        assert_eq!(saved.open_tabs, [path(&s1), path(&s2), path(&a)]);
        assert_eq!(saved.active_tab, 2);
        let s = state.restore().unwrap();
        let names: Vec<_> = s.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["s1", "s2", "a"]);
        assert_eq!(s.tabs[s.active as usize].id, opened, "the one just opened");
        let saved = settings::load(&f.config());
        assert_eq!(saved.open_tabs, [path(&s1), path(&s2), path(&a)]);
        assert_eq!(saved.active_tab, 2);
        // Restored once: a later answer opens nothing more.
        state.close(opened).unwrap();
        assert_eq!(state.restore().unwrap().tabs.len(), 2);
    }

    #[test]
    fn the_theme_is_saved_with_the_settings_and_leaves_the_tabs_alone() {
        let f = Fixture::new();
        let path = f.repo("a");
        {
            let state = f.state();
            state.open(&path).unwrap();
        }
        // Chosen before the saved tabs are restored: they are still restored.
        let state = f.state();
        assert_eq!(state.theme(), Theme::System);
        state.set_theme(Theme::Dark).unwrap();
        assert_eq!(state.theme(), Theme::Dark);
        assert_eq!(state.restore().unwrap().tabs.len(), 1);
        let saved = settings::load(&f.config());
        assert_eq!(saved.theme, Theme::Dark);
        assert_eq!(saved.open_tabs.len(), 1);
        assert_eq!(f.state().theme(), Theme::Dark);
    }

    /// APP-6: a session change writes the settings with the session lock released, so a
    /// command for an open tab answers on another thread while the write is under way.
    #[test]
    fn a_command_answers_while_a_session_change_is_being_saved() {
        use std::sync::mpsc;
        use std::time::Duration;
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        let b = f.repo("b");
        let (entered, writing) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let hook = move || {
            let _ = entered.send(());
            // Held until the test lets go (then every later write passes at once).
            let _ = held.lock().unwrap().recv();
        };
        assert!(state.on_settings_write.set(Box::new(hook)).is_ok());
        std::thread::scope(|s| {
            let opening = s.spawn(|| state.open(&b));
            writing
                .recv_timeout(Duration::from_secs(10))
                .expect("the save started");
            let (tx, rx) = mpsc::channel();
            let state = &state;
            s.spawn(move || tx.send(state.repo(a).is_ok()));
            let answered = rx.recv_timeout(Duration::from_secs(2));
            drop(release);
            assert_eq!(answered, Ok(true), "answered while the save was under way");
            opening.join().unwrap().unwrap();
        });
        assert_eq!(settings::load(&f.config()).open_tabs.len(), 2);
    }

    /// APP-6: saves reach the file in the order of their changes: a save that starts late
    /// (after a newer change's save) writes nothing over the newer settings.
    #[test]
    fn an_older_save_that_starts_late_never_overwrites_a_newer_one() {
        use std::sync::mpsc;
        use std::time::Duration;
        let f = Fixture::new();
        let state = f.state();
        state.open(&f.repo("a")).unwrap();
        let (b, c) = (f.repo("b"), f.repo("c"));
        let (entered, starting) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        // Settings number 2 (the open of b) is held before its save begins.
        let hook = move |seq| {
            if seq == 2 {
                let _ = entered.send(());
                let _ = held.lock().unwrap().recv();
            }
        };
        assert!(state.before_save.set(Box::new(hook)).is_ok());
        std::thread::scope(|s| {
            let opening = s.spawn(|| state.open(&b));
            starting
                .recv_timeout(Duration::from_secs(10))
                .expect("the older save is held");
            state.open(&c).unwrap();
            assert_eq!(settings::load(&f.config()).open_tabs.len(), 3);
            let file = f.config().join("settings.json");
            let newer = std::fs::read(&file).unwrap();
            drop(release);
            opening.join().unwrap().unwrap();
            assert_eq!(
                std::fs::read(&file).unwrap(),
                newer,
                "the newer settings stay"
            );
        });
        // Nothing is left unsaved: exit writes nothing.
        std::fs::remove_file(f.config().join("settings.json")).unwrap();
        state.save_at_exit();
        assert!(!f.config().join("settings.json").exists());
    }

    /// APP-6: exit waits for a save under way, then writes what it left unwritten (here a
    /// change of the active tab made meanwhile), so nothing is lost at quit.
    #[test]
    fn exit_waits_for_a_save_under_way_and_then_writes_what_is_left() {
        use std::sync::mpsc;
        use std::time::Duration;
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        let b = f.repo("b");
        let (entered, writing) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let hook = move || {
            let _ = entered.send(());
            let _ = held.lock().unwrap().recv();
        };
        assert!(state.on_settings_write.set(Box::new(hook)).is_ok());
        std::thread::scope(|s| {
            let opening = s.spawn(|| state.open(&b));
            writing
                .recv_timeout(Duration::from_secs(10))
                .expect("the save started");
            // The active tab alone: kept in memory, not written by itself.
            state.activate(a).unwrap();
            let (tx, exited) = mpsc::channel();
            let state = &state;
            s.spawn(move || {
                state.save_at_exit();
                let _ = tx.send(());
            });
            assert!(
                exited.recv_timeout(Duration::from_millis(300)).is_err(),
                "exit waits for the save under way"
            );
            drop(release);
            exited
                .recv_timeout(Duration::from_secs(10))
                .expect("exit finished");
            opening.join().unwrap().unwrap();
        });
        let saved = settings::load(&f.config());
        assert_eq!((saved.open_tabs.len(), saved.active_tab), (2, 0));
    }

    /// B130: quick theme changes reach the window in the order they were saved, so the
    /// window ends with the theme the settings hold.
    #[test]
    fn theme_changes_reach_the_window_in_the_order_they_are_saved() {
        let f = Fixture::new();
        let state = f.state();
        let applied = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for theme in [Theme::Dark, Theme::Light] {
                let (state, applied) = (&state, &applied);
                s.spawn(move || {
                    for _ in 0..40 {
                        for t in [theme, Theme::System] {
                            state
                                .set_theme_applied(t, |t| {
                                    // The window takes a moment, as the real one may.
                                    std::thread::sleep(std::time::Duration::from_millis(1));
                                    applied.lock().unwrap().push(t);
                                })
                                .unwrap();
                        }
                    }
                });
            }
        });
        let applied = applied.into_inner().unwrap();
        // Each change applied follows the one before it: never the same twice running.
        assert!(applied.windows(2).all(|w| w[0] != w[1]), "{applied:?}");
        assert_eq!(applied.last(), Some(&state.theme()));
    }

    #[test]
    fn whether_merges_fast_forward_is_saved_with_the_settings() {
        let f = Fixture::new();
        let state = f.state();
        assert!(!state.merge_fast_forward());
        assert_eq!(state.fast_forward(), FastForward::Never);
        state.set_merge_fast_forward(true).unwrap();
        assert!(state.merge_fast_forward());
        assert_eq!(state.fast_forward(), FastForward::WhenPossible);
        assert!(settings::load(&f.config()).merge_fast_forward);
        // The same value again saves nothing.
        std::fs::remove_file(f.config().join("settings.json")).unwrap();
        state.set_merge_fast_forward(true).unwrap();
        assert!(!f.config().join("settings.json").exists());
        // A later start uses the saved value.
        state.set_merge_fast_forward(false).unwrap();
        state.set_merge_fast_forward(true).unwrap();
        drop(state);
        assert!(f.state().merge_fast_forward());
    }

    #[test]
    fn the_pull_mode_is_saved_with_the_settings() {
        let f = Fixture::new();
        let state = f.state();
        assert_eq!(state.pull_mode(), PullMode::FfIfPossible);
        state.set_pull_mode(PullMode::Rebase).unwrap();
        assert_eq!(state.pull_mode(), PullMode::Rebase);
        assert_eq!(settings::load(&f.config()).pull_mode, PullMode::Rebase);
        // The same value again saves nothing.
        std::fs::remove_file(f.config().join("settings.json")).unwrap();
        state.set_pull_mode(PullMode::Rebase).unwrap();
        assert!(!f.config().join("settings.json").exists());
        // A later start uses the saved value.
        state.set_pull_mode(PullMode::FfOnly).unwrap();
        drop(state);
        assert_eq!(f.state().pull_mode(), PullMode::FfOnly);
    }

    #[test]
    fn the_auto_fetch_interval_is_saved_kept_in_range_and_0_is_off() {
        let f = Fixture::new();
        let state = f.state();
        assert_eq!(state.auto_fetch_seconds(), 60);
        assert_eq!(state.set_auto_fetch_seconds(0).unwrap(), 0);
        assert_eq!(settings::load(&f.config()).auto_fetch_seconds, 0);
        assert_eq!(state.set_auto_fetch_seconds(3).unwrap(), 10);
        assert_eq!(state.set_auto_fetch_seconds(7200).unwrap(), 3600);
        assert_eq!(state.set_auto_fetch_seconds(120).unwrap(), 120);
        drop(state);
        assert_eq!(f.state().auto_fetch_seconds(), 120);
    }

    /// `names` as owned strings.
    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn the_priority_list_is_kept_per_repository_and_survives_a_restart() {
        let f = Fixture::new();
        let (pa, pb) = (f.repo("a"), f.repo("b"));
        let state = f.state();
        let a = state.open(&pa).unwrap().id;
        let b = state.open(&pb).unwrap().id;
        assert_eq!(state.priority_branches(a).unwrap(), Vec::<String>::new());

        let tabs = state
            .set_priority_branches(a, names(&["main", "develop"]))
            .unwrap();
        assert_eq!(tabs, [a]);
        assert_eq!(state.priority_branches(a).unwrap(), ["main", "develop"]);
        assert_eq!(state.priority_branches(b).unwrap(), Vec::<String>::new());
        drop(state);

        let state = f.state();
        let tabs = state.restore().unwrap().tabs;
        let a = tabs.iter().find(|t| t.name == "a").unwrap().id;
        assert_eq!(state.priority_branches(a).unwrap(), ["main", "develop"]);
        // An empty list removes the repository's entry.
        state.set_priority_branches(a, Vec::new()).unwrap();
        assert!(settings::load(&f.config()).priority_branches.is_empty());
    }

    #[test]
    fn a_pattern_is_kept_on_the_list_and_survives_a_restart() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        let list = names(&["main", "release/*", "v?.*", "release/*"]);
        state.set_priority_branches(a, list).unwrap();
        assert_eq!(
            state.priority_branches(a).unwrap(),
            ["main", "release/*", "v?.*"]
        );
        assert_eq!(
            settings::load(&f.config())
                .priority_branches
                .into_values()
                .collect::<Vec<_>>(),
            [names(&["main", "release/*", "v?.*"])]
        );
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        assert_eq!(
            state.priority_branches(a).unwrap(),
            ["main", "release/*", "v?.*"]
        );
        // A rename follows a name only: the pattern is never rewritten.
        assert_eq!(
            state.rename_priority_branch(a, "release/*", "x").unwrap(),
            Vec::<RepoId>::new()
        );
        state.rename_priority_branch(a, "main", "trunk").unwrap();
        assert_eq!(
            state.priority_branches(a).unwrap(),
            ["trunk", "release/*", "v?.*"]
        );
    }

    #[test]
    fn a_branch_that_would_get_no_place_is_not_added() {
        let f = Fixture::new();
        let dir = f.repo("a");
        add_commits(&dir, 1);
        for i in 0..16 {
            let ok = test_git::git(&dir)
                .args(["branch", &format!("r/{i:02}")])
                .status()
                .unwrap()
                .success();
            assert!(ok);
        }
        let state = f.state();
        let a = state.open(&dir).unwrap().id;
        state.set_priority_branches(a, names(&["r/*"])).unwrap();
        let before = std::fs::read(f.config().join("settings.json")).unwrap();
        let main = state.repo(a).unwrap();
        let main = perseus_core::graph::priority_glob::local_branches(&main)
            .unwrap()
            .into_iter()
            .find(|n| !n.starts_with("r/"))
            .unwrap();
        let e = state
            .set_priority_branches(a, vec!["r/*".into(), main.clone()])
            .unwrap_err();
        assert_eq!(e.message, NO_PLACE);
        assert_eq!(state.priority_branches(a).unwrap(), ["r/*"]);
        assert_eq!(
            std::fs::read(f.config().join("settings.json")).unwrap(),
            before
        );
        // Before the pattern it takes a place; a name with no branch is still kept.
        state
            .set_priority_branches(a, vec![main.clone(), "r/*".into(), "gone".into()])
            .unwrap();
        // Already on the list, it may stay past the cut (moving it is no addition).
        state
            .set_priority_branches(a, vec!["r/*".into(), main.clone(), "gone".into()])
            .unwrap();
        // More than 16 entries is refused before any entry is looked at.
        let mut seventeen: Vec<String> = (0..16).map(|i| format!("b{i}")).collect();
        seventeen.push("a..b".into());
        let e = state.set_priority_branches(a, seventeen).unwrap_err();
        assert_eq!(e.message, "The priority list holds at most 16 branches.");
    }

    #[test]
    fn only_a_name_added_beside_a_pattern_reads_the_branches() {
        let f = Fixture::new();
        let dir = f.repo("a");
        add_commits(&dir, 1);
        let state = f.state();
        let a = state.open(&dir).unwrap().id;
        let reads = || BRANCH_READS.with(std::cell::Cell::get);
        let set = |list: &[&str]| state.set_priority_branches(a, names(list));
        let start = reads();
        // No pattern: never read.
        set(&["x", "y"]).unwrap();
        // A pattern added, a move, a removal, a pattern removed: never read.
        set(&["x", "y", "r/*"]).unwrap();
        set(&["r/*", "y", "x"]).unwrap();
        set(&["r/*", "x"]).unwrap();
        set(&["x"]).unwrap();
        assert_eq!(reads(), start);
        // A name added beside a pattern: read once.
        set(&["r/*", "x"]).unwrap();
        set(&["r/*", "x", "z"]).unwrap();
        assert_eq!(reads(), start + 1);
        // With the branches unreadable, a move and a removal still save; an added name
        // beside a pattern fails, and nothing changes.
        std::fs::remove_dir_all(dir.join(".git")).unwrap();
        set(&["z", "r/*", "x"]).unwrap();
        set(&["z", "r/*"]).unwrap();
        assert!(set(&["z", "r/*", "w"]).is_err());
        assert_eq!(state.priority_branches(a).unwrap(), ["z", "r/*"]);
    }

    #[test]
    fn a_bad_pattern_is_refused_with_a_sentence_that_does_not_repeat_it() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        state.set_priority_branches(a, names(&["main"])).unwrap();
        for (bad, why) in [
            (
                "*a*a*a*a*a*a*a*a*",
                "A pattern takes at most 8 wildcards (* or ?).",
            ),
            (
                "a..*",
                "A pattern has the form of a branch name with * or ? in it, like release/*.",
            ),
            (
                "-*",
                "A pattern has the form of a branch name with * or ? in it, like release/*.",
            ),
        ] {
            let e = state
                .set_priority_branches(a, names(&["main", bad]))
                .unwrap_err();
            assert_eq!(e.message, why);
            assert_eq!(check_priority_pattern(bad).unwrap_err().message, why);
        }
        assert_eq!(
            check_priority_pattern("main").unwrap_err().message,
            "A pattern has the form of a branch name with * or ? in it, like release/*."
        );
        assert!(check_priority_pattern("release/*").is_ok());
        assert_eq!(state.priority_branches(a).unwrap(), ["main"]);
    }

    #[test]
    fn a_bad_priority_list_is_refused_and_changes_nothing() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        state.set_priority_branches(a, names(&["main"])).unwrap();
        let before = std::fs::read(f.config().join("settings.json")).unwrap();

        let e = state
            .set_priority_branches(a, names(&["main", "a..b"]))
            .unwrap_err();
        assert_eq!(e.message, "That is not a branch name.");
        assert_eq!(e.kind, ErrorKind::Internal);
        let seventeen: Vec<String> = (0..17).map(|i| format!("b{i}")).collect();
        let e = state.set_priority_branches(a, seventeen).unwrap_err();
        assert_eq!(e.message, "The priority list holds at most 16 branches.");
        assert_eq!(state.priority_branches(a).unwrap(), ["main"]);
        assert_eq!(
            std::fs::read(f.config().join("settings.json")).unwrap(),
            before
        );

        // Repeats are dropped, the first kept.
        state
            .set_priority_branches(a, names(&["develop", "develop", "main"]))
            .unwrap();
        assert_eq!(state.priority_branches(a).unwrap(), ["develop", "main"]);
        state
            .set_priority_branches(a, names(&["main", "main"]))
            .unwrap();
        assert_eq!(state.priority_branches(a).unwrap(), ["main"]);
        assert_eq!(
            settings::load(&f.config())
                .priority_branches
                .into_values()
                .collect::<Vec<_>>(),
            [names(&["main"])]
        );

        // The same list again saves nothing and names no tab.
        std::fs::remove_file(f.config().join("settings.json")).unwrap();
        assert_eq!(
            state.set_priority_branches(a, names(&["main"])).unwrap(),
            Vec::<RepoId>::new()
        );
        assert!(!f.config().join("settings.json").exists());
    }

    #[test]
    fn setting_the_priority_list_replaces_the_graph_with_one_built_with_it() {
        let f = Fixture::new();
        let dir = f.repo("a");
        add_commits(&dir, 3);
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        assert_eq!(wait_for_graph(&state, id, 0).priority, Vec::<String>::new());

        let tabs = state.set_priority_branches(id, names(&["main"])).unwrap();
        assert_eq!(tabs, [id]);
        for tab in tabs {
            state.repo_changed(tab, &[ChangeScope::Refs]);
        }
        let graph = wait_for_graph(&state, id, 1);
        assert_eq!(graph.priority, ["main"]);
    }

    #[test]
    fn two_tabs_on_worktrees_of_one_repository_share_the_list() {
        let f = Fixture::new();
        let main = f.repo("a");
        add_commits(&main, 1);
        let linked = f.base().join("a-linked");
        let ok = test_git::git(&main)
            .args(["worktree", "add", "-q", "-b", "other"])
            .arg(&linked)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let other_repo = f.repo("b");
        let state = f.state();
        let first = state.open(&main).unwrap().id;
        let second = state.open(&linked).unwrap().id;
        let other = state.open(&other_repo).unwrap().id;

        let mut tabs = state
            .set_priority_branches(first, names(&["other", "main"]))
            .unwrap();
        tabs.sort_by_key(|id| id.0);
        let mut both = vec![first, second];
        both.sort_by_key(|id| id.0);
        assert_eq!(tabs, both);
        assert_eq!(state.priority_branches(second).unwrap(), ["other", "main"]);
        assert_eq!(
            state.priority_branches(other).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_rename_keeps_the_branchs_place() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        state
            .set_priority_branches(a, names(&["main", "develop"]))
            .unwrap();

        assert_eq!(
            state.rename_priority_branch(a, "develop", "dev").unwrap(),
            [a]
        );
        assert_eq!(state.priority_branches(a).unwrap(), ["main", "dev"]);
        assert_eq!(
            settings::load(&f.config())
                .priority_branches
                .into_values()
                .collect::<Vec<_>>(),
            [names(&["main", "dev"])]
        );

        // A branch not on the list: no tabs, nothing saved.
        std::fs::remove_file(f.config().join("settings.json")).unwrap();
        assert_eq!(
            state.rename_priority_branch(a, "topic", "topic2").unwrap(),
            Vec::<RepoId>::new()
        );
        assert!(!f.config().join("settings.json").exists());
        assert_eq!(state.priority_branches(a).unwrap(), ["main", "dev"]);
    }

    #[test]
    fn the_active_repository_and_every_session_change_are_told() {
        let f = Fixture::new();
        let state = f.state();
        let heard = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = heard.clone();
        state.on_session_changed(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let count = || heard.load(std::sync::atomic::Ordering::SeqCst);
        assert_eq!(state.active_repo(), None);
        let a = state.open(&f.repo("a")).unwrap().id;
        let b = state.open(&f.repo("b")).unwrap().id;
        assert_eq!(state.active_repo(), Some(b));
        assert_eq!(count(), 2);
        state.activate(a).unwrap();
        assert_eq!(state.active_repo(), Some(a));
        assert_eq!(count(), 3);
        state.mark_gone(a);
        assert_eq!(count(), 4);
        assert_eq!(state.active_repo(), None, "a gone tab is not fetched");
        state.close(a).unwrap();
        assert_eq!(count(), 5);
        assert_eq!(state.active_repo(), Some(b));
    }

    #[test]
    fn each_open_tab_has_a_graph_until_it_closes() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap();
        assert_eq!(state.graph(a.id).unwrap().generation, 0);
        assert_eq!(state.replace_graph(a.id).unwrap(), 1);
        assert_eq!(state.replace_graph(a.id).unwrap(), 2);
        assert_eq!(state.graph(a.id).unwrap().generation, 2);
        // Opening it again activates the tab and keeps its graph.
        state.open(&f.repo("a")).unwrap();
        assert_eq!(state.graph(a.id).unwrap().generation, 2);
        state.close(a.id).unwrap();
        assert!(matches!(state.graph(a.id), Err(e) if e.kind == ErrorKind::NotARepo));
        assert_eq!(
            state.replace_graph(a.id).unwrap_err().kind,
            ErrorKind::NotARepo
        );
    }

    #[test]
    fn restored_tabs_get_graphs_that_report_progress() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        {
            let state = f.state();
            state.open(&a).unwrap();
            state.open(&b).unwrap();
        }
        let state = f.state();
        let (tx, rx) = std::sync::mpsc::channel();
        state.on_graph_progress(move |id, generation, len, _| {
            let _ = tx.send((id, generation, len));
        });
        let tabs = state.restore().unwrap().tabs;
        let mut done: Vec<RepoId> = (0..2)
            .map(|_| {
                let (id, generation, len) =
                    rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
                assert_eq!(generation, 0);
                assert!(len.complete, "empty repositories complete at once");
                id
            })
            .collect();
        done.sort_by_key(|id| id.0);
        assert_eq!(done, [tabs[0].id, tabs[1].id]);
    }

    /// Runs `git args` in `dir` with a fixed identity and both dates at `seconds`.
    fn git_at(dir: &Path, args: &[&str], seconds: i64) {
        let date = format!("{seconds} +0000");
        let ok = test_git::git(dir)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn a_graph_that_needs_the_exact_order_is_replaced_once_and_stays_exact() {
        let f = Fixture::new();
        let dir = f.repo("skewed");
        // A tagged parent newer than its child: the streaming walk places it too early.
        let t = 1_600_000_000;
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "A"], t + 100);
        git_at(&dir, &["tag", "a"], t + 100);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "B"], t + 50);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "C"], t + 200);

        let state = f.state();
        let (tx, rx) = std::sync::mpsc::channel();
        state.on_graph_progress(move |_, generation, len, _| {
            if len.complete {
                let _ = tx.send(generation);
            }
        });
        let wait = || rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        let id = state.open(&dir).unwrap().id;
        assert_eq!(wait(), 0);
        assert!(state.graph(id).unwrap().store.needs_exact());

        state.graph_completed(id, 0);
        let graph = state.graph(id).unwrap();
        assert_eq!((graph.generation, graph.exact), (1, true));
        assert_eq!(wait(), 1);
        assert!(!graph.store.needs_exact());
        assert_eq!(graph.store.len().known, 3);
        // A complete exact graph is not replaced again.
        state.graph_completed(id, 1);
        assert_eq!(state.graph(id).unwrap().generation, 1);
        // Later replacements start exact directly.
        assert_eq!(state.replace_graph(id).unwrap(), 2);
        assert!(state.graph(id).unwrap().exact);
    }

    /// A state whose graphs report progress the way the app's do, through
    /// [`AppState::graph_progressed`], and a channel told after each report is handled.
    fn listening(f: &Fixture) -> (Arc<AppState>, std::sync::mpsc::Receiver<()>) {
        let state = Arc::new(f.state());
        let (tx, rx) = std::sync::mpsc::channel();
        let weak = Arc::downgrade(&state);
        state.on_graph_progress(move |id, generation, len, _| {
            if let Some(state) = weak.upgrade() {
                state.graph_progressed(id, generation, len);
            }
            let _ = tx.send(());
        });
        (state, rx)
    }

    /// Waits for `ready`, checking it again after each handled progress report. Every
    /// change to the graphs is made either by the caller or while handling a report.
    fn wait_until(rx: &std::sync::mpsc::Receiver<()>, what: &str, mut ready: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !ready() {
            let left = deadline
                .checked_duration_since(std::time::Instant::now())
                .unwrap_or_else(|| panic!("timed out waiting for {what}"));
            let _ = rx.recv_timeout(left);
        }
    }

    /// Whether `id`'s graph is generation `generation`, complete, its completion handled,
    /// and nothing under way.
    fn settled(state: &AppState, id: RepoId, generation: u32) -> bool {
        let graphs = state.lock_graphs();
        graphs.slots.get(&id).is_some_and(|slot| {
            slot.graph.generation == generation
                && slot.latest == generation
                && !slot.starting
                && !slot.completed_early
                && !slot.refresh.in_flight
                && !slot.refresh.queued
                && slot.graph.store.len().complete
        }) && !graphs.starting.contains_key(&id)
    }

    /// Completed graphs, as reported through [`AppState::graph_progressed`].
    #[derive(Default)]
    struct Reported {
        done: Mutex<Vec<(RepoId, u32)>>,
        changed: std::sync::Condvar,
    }

    /// A state whose graphs report progress the way the app's do, and are each put in
    /// place only after their completion has been reported and handled. `also` runs in
    /// the same place, after that wait.
    fn completing_before_install(
        f: &Fixture,
        also: impl Fn(&AppState, RepoId, u32) + Send + Sync + 'static,
    ) -> Arc<AppState> {
        let state = Arc::new(f.state());
        let reported = Arc::new(Reported::default());
        let (weak, done) = (Arc::downgrade(&state), reported.clone());
        state.on_graph_progress(move |id, generation, len, _| {
            if let Some(state) = weak.upgrade() {
                state.graph_progressed(id, generation, len);
            }
            if len.complete {
                done.done.lock().unwrap().push((id, generation));
                done.changed.notify_all();
            }
        });
        let weak = Arc::downgrade(&state);
        let hook = move |id, generation| {
            let done = reported.done.lock().unwrap();
            let (done, timeout) = reported
                .changed
                .wait_timeout_while(done, std::time::Duration::from_secs(30), |done| {
                    !done.contains(&(id, generation))
                })
                .unwrap();
            assert!(!timeout.timed_out(), "graph {generation} did not complete");
            drop(done);
            if let Some(state) = weak.upgrade() {
                also(&state, id, generation);
            }
        };
        assert!(state.before_install.set(Box::new(hook)).is_ok());
        state
    }

    /// B45: a reference change while a tab's first graph starts is not dropped: the graph
    /// is replaced once it is in place, whether it completed before that or not.
    #[test]
    fn a_reference_change_while_the_first_graph_starts_replaces_it() {
        let f = Fixture::new();
        let dir = f.repo("a");
        add_commits(&dir, 3);
        // Completed before it is put in place.
        let state = completing_before_install(&f, |state, id, generation| {
            if generation == 0 {
                state.refs_changed(id);
            }
        });
        let id = state.open(&dir).unwrap().id;
        assert!(settled(&state, id, 1), "replaced once, in `open`");

        // Still walking when it is put in place: replaced when it completes.
        let state = Arc::new(f.state());
        let weak = Arc::downgrade(&state);
        state.on_graph_progress(move |id, generation, len, _| {
            if let Some(state) = weak.upgrade() {
                state.graph_progressed(id, generation, len);
            }
        });
        let weak = Arc::downgrade(&state);
        let hook = move |id, generation| {
            if generation == 0
                && let Some(state) = weak.upgrade()
            {
                state.refs_changed(id);
            }
        };
        assert!(state.before_install.set(Box::new(hook)).is_ok());
        let id = state.open(&dir).unwrap().id;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !settled(&state, id, 1) {
            assert!(
                std::time::Instant::now() < deadline,
                "the change was dropped: generation {}",
                state.graph(id).unwrap().generation
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// B46: a tab opened while another sync of the graphs runs keeps its graph: the sync
    /// reads the tabs under the graphs lock.
    #[test]
    fn a_tab_opened_during_a_graph_sync_keeps_its_graph() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        let state = Arc::new(f.state());
        let (weak, once) = (
            Arc::downgrade(&state),
            std::sync::atomic::AtomicBool::new(false),
        );
        let hook = move || {
            if !once.swap(true, std::sync::atomic::Ordering::SeqCst)
                && let Some(state) = weak.upgrade()
            {
                state.open(&b).unwrap();
            }
        };
        assert!(state.before_graph_sync.set(Box::new(hook)).is_ok());
        state.open(&a).unwrap();
        // Read as they are: a session answer would sync the graphs again.
        let tabs: Vec<RepoId> = state.lock().tabs.iter().map(|(id, _)| *id).collect();
        assert_eq!(tabs.len(), 2);
        for id in tabs {
            assert!(state.graph(id).is_ok(), "{id:?} has no graph");
        }
    }

    #[test]
    fn a_first_graph_that_completes_before_it_is_put_in_place_is_replaced_by_an_exact_one() {
        let f = Fixture::new();
        let dir = f.repo("skewed");
        let t = 1_600_000_000;
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "A"], t + 100);
        git_at(&dir, &["tag", "a"], t + 100);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "B"], t + 50);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "C"], t + 200);
        let state = completing_before_install(&f, |_, _, _| {});
        let id = state.open(&dir).unwrap().id;
        // Each graph completed before it was put in place, so all of it ran in `open`.
        assert!(settled(&state, id, 1), "one exact replacement, handled");
        let graph = state.graph(id).unwrap();
        assert!(graph.exact);
        assert_eq!(graph.store.len().known, 3);
    }

    #[test]
    fn a_replacement_that_completes_before_it_is_put_in_place_is_handled() {
        let f = Fixture::new();
        let dir = f.repo("a");
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "one"],
            1_600_000_000,
        );
        let state = completing_before_install(&f, |_, _, _| {});
        let id = state.open(&dir).unwrap().id;
        assert!(settled(&state, id, 0));
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "two"],
            1_600_000_100,
        );
        state.repo_changed(id, &[ChangeScope::Refs]);
        assert!(settled(&state, id, 1), "the change is no longer in flight");
        assert_eq!(state.graph(id).unwrap().store.len().known, 2);
    }

    #[test]
    fn a_change_queued_behind_a_replacement_that_completes_early_is_applied() {
        let f = Fixture::new();
        let dir = f.repo("a");
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "one"],
            1_600_000_000,
        );
        // A second change arrives while the first replacement is starting.
        let state = completing_before_install(&f, |state, id, generation| {
            if generation == 1 {
                state.repo_changed(id, &[ChangeScope::Refs]);
            }
        });
        let id = state.open(&dir).unwrap().id;
        state.repo_changed(id, &[ChangeScope::Refs]);
        assert!(settled(&state, id, 2), "the queued change was applied once");
    }

    #[test]
    fn a_first_graph_started_before_the_limit_changed_is_replaced_with_the_new_limit() {
        let f = Fixture::new();
        let dir = f.repo("a");
        add_commits(&dir, 150);
        // The limit changes after the first graph started and before it is in place.
        let state = completing_before_install(&f, |state, _, generation| {
            if generation == 0 {
                state.set_graph_commit_limit(100).unwrap();
            }
        });
        let id = state.open(&dir).unwrap().id;
        assert!(settled(&state, id, 1), "replaced once, with the new limit");
        let graph = state.graph(id).unwrap();
        assert_eq!(graph.limit, 100);
        assert_eq!(graph.store.len().known, 100);
    }

    #[test]
    fn graphs_that_complete_at_once_follow_every_reference_change() {
        let f = Fixture::new();
        let empty = f.repo("empty");
        let one = f.repo("one");
        git_at(
            &one,
            &["commit", "-q", "--allow-empty", "-m", "one"],
            1_600_000_000,
        );
        for _ in 0..200 {
            let (state, rx) = listening(&f);
            let ids = [state.open(&empty).unwrap().id, state.open(&one).unwrap().id];
            for id in ids {
                wait_until(&rx, "the first graph", || settled(&state, id, 0));
                for generation in 1..=10 {
                    state.repo_changed(id, &[ChangeScope::Refs]);
                    wait_until(&rx, "the replacement", || settled(&state, id, generation));
                }
            }
        }
    }

    #[test]
    fn a_graph_skewed_at_its_newest_commits_becomes_exact_on_its_own() {
        let f = Fixture::new();
        let dir = f.repo("skewed");
        let t = 1_600_000_000;
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "A"], t + 100);
        git_at(&dir, &["tag", "a"], t + 100);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "B"], t + 50);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "C"], t + 200);
        for _ in 0..200 {
            let (state, rx) = listening(&f);
            let id = state.open(&dir).unwrap().id;
            wait_until(&rx, "the exact graph", || settled(&state, id, 1));
            let graph = state.graph(id).unwrap();
            assert!(graph.exact);
            assert_eq!(graph.store.len().known, 3);
        }
    }

    #[test]
    fn closing_a_tab_while_its_graph_is_replaced_leaves_nothing_behind() {
        let f = Fixture::new();
        let dir = f.repo("a");
        for _ in 0..200 {
            let state = Arc::new(f.state());
            let (tx, rx) = std::sync::mpsc::channel();
            let weak = Arc::downgrade(&state);
            // Closes the tab on the replacement's first report, which for an empty
            // repository is usually before the replacement is put in place.
            state.on_graph_progress(move |id, generation, len, _| {
                if let Some(state) = weak.upgrade() {
                    if generation == 1 {
                        let _ = state.close(id);
                    }
                    state.graph_progressed(id, generation, len);
                }
                let _ = tx.send(());
            });
            let id = state.open(&dir).unwrap().id;
            wait_until(&rx, "the first graph", || settled(&state, id, 0));
            state.repo_changed(id, &[ChangeScope::Refs]);
            wait_until(&rx, "the tab to close", || state.graph(id).is_err());
            let graphs = state.lock_graphs();
            assert!(graphs.slots.is_empty());
            assert!(graphs.starting.is_empty());
        }
    }

    /// Waits until repository `id`'s current graph is generation `generation` and complete.
    fn wait_for_graph(state: &AppState, id: RepoId, generation: u32) -> Arc<Graph> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let graph = state.graph(id).unwrap();
            if graph.generation == generation && graph.store.len().complete {
                return graph;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "graph {generation} did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn a_reference_change_replaces_the_graph_with_one_that_sees_it() {
        let f = Fixture::new();
        let dir = f.repo("a");
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "one"],
            1_600_000_000,
        );
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        assert_eq!(wait_for_graph(&state, id, 0).store.len().known, 1);

        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "two"],
            1_600_000_100,
        );
        state.repo_changed(id, &[ChangeScope::Refs, ChangeScope::Worktree]);
        let graph = wait_for_graph(&state, id, 1);
        assert_eq!(graph.store.len().known, 2);
        assert_eq!(graph.store.rows(0, 1)[0].summary, "two");
        state.graph_completed(id, 1);
        assert_eq!(state.graph(id).unwrap().generation, 1);
    }

    #[test]
    fn a_burst_of_reference_changes_starts_at_most_two_graphs() {
        let f = Fixture::new();
        let dir = f.repo("a");
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "one"],
            1_600_000_000,
        );
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        wait_for_graph(&state, id, 0);
        for _ in 0..10 {
            state.repo_changed(id, &[ChangeScope::Refs]);
        }
        assert_eq!(state.graph(id).unwrap().generation, 1);
        // The app reports each completion; the queued change then gets one more graph.
        wait_for_graph(&state, id, 1);
        state.graph_completed(id, 1);
        assert_eq!(state.graph(id).unwrap().generation, 2);
        wait_for_graph(&state, id, 2);
        state.graph_completed(id, 2);
        assert_eq!(state.graph(id).unwrap().generation, 2);
        // With nothing under way, the next change replaces at once.
        state.repo_changed(id, &[ChangeScope::Refs]);
        assert_eq!(state.graph(id).unwrap().generation, 3);
    }

    #[test]
    fn working_tree_and_index_changes_keep_the_graph() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        state.repo_changed(id, &[ChangeScope::Worktree]);
        state.repo_changed(id, &[ChangeScope::Index]);
        state.repo_changed(id, &[ChangeScope::Worktree, ChangeScope::Index]);
        assert_eq!(state.graph(id).unwrap().generation, 0);
    }

    #[test]
    fn closed_and_gone_tabs_get_no_graph_on_a_reference_change() {
        let f = Fixture::new();
        let state = f.state();
        let a = state.open(&f.repo("a")).unwrap().id;
        let b = state.open(&f.repo("b")).unwrap().id;
        state.mark_gone(a);
        state.repo_changed(a, &[ChangeScope::Refs]);
        assert_eq!(state.graph(a).unwrap().generation, 0);
        state.close(b).unwrap();
        state.repo_changed(b, &[ChangeScope::Refs]);
        assert!(state.graph(b).is_err());
    }

    #[test]
    fn an_exact_repository_stays_exact_across_a_reference_change() {
        let f = Fixture::new();
        let dir = f.repo("skewed");
        let t = 1_600_000_000;
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "A"], t + 100);
        git_at(&dir, &["tag", "a"], t + 100);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "B"], t + 50);
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "C"], t + 200);
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        wait_for_graph(&state, id, 0);
        state.graph_completed(id, 0);
        assert!(wait_for_graph(&state, id, 1).exact);
        // A late report for the replaced graph changes nothing.
        state.graph_completed(id, 0);
        assert_eq!(state.graph(id).unwrap().generation, 1);
        state.graph_completed(id, 1);

        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "D"], t + 300);
        state.repo_changed(id, &[ChangeScope::Refs]);
        let graph = wait_for_graph(&state, id, 2);
        assert!(graph.exact);
        assert_eq!(graph.store.len().known, 4);
    }

    #[test]
    fn an_ordinary_graph_is_not_replaced_on_completion() {
        let f = Fixture::new();
        let dir = f.repo("plain");
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "one"],
            1_600_000_000,
        );
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        while !state.graph(id).unwrap().store.len().complete {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        state.graph_completed(id, 0);
        let graph = state.graph(id).unwrap();
        assert_eq!((graph.generation, graph.exact), (0, false));
    }

    /// The full id `rev` names in the repository at `dir`.
    fn rev_parse(dir: &Path, rev: &str) -> String {
        let out = test_git::git(dir)
            .args(["rev-parse", rev])
            .output()
            .unwrap();
        assert!(out.status.success(), "git rev-parse {rev}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A repository `name` with two commits on the checked-out branch and a branch `side`
    /// holding one more; returns it and `side`'s commit.
    fn branched(f: &Fixture, name: &str) -> (PathBuf, String) {
        let dir = f.repo(name);
        let t = 1_600_000_000;
        git_at(&dir, &["commit", "-q", "--allow-empty", "-m", "one"], t);
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "two"],
            t + 10,
        );
        git_at(&dir, &["checkout", "-q", "-b", "side"], t + 10);
        git_at(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "three"],
            t + 20,
        );
        git_at(&dir, &["checkout", "-q", "-"], t + 20);
        let side = rev_parse(&dir, "side");
        (dir, side)
    }

    #[test]
    fn a_scope_change_replaces_the_graph_in_that_scope() {
        let f = Fixture::new();
        let (dir, side) = branched(&f, "a");
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        let first = complete_graph(&state, id);
        assert_eq!((first.generation, first.scope), (0, GraphScope::All));
        assert!(first.store.index_of(&side).is_some());

        let graph = state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        assert_eq!(
            (graph.generation, graph.scope),
            (1, GraphScope::CurrentBranch)
        );
        let graph = complete_graph(&state, id);
        assert_eq!(
            (graph.generation, graph.scope),
            (1, GraphScope::CurrentBranch)
        );
        assert_eq!(graph.store.len().known, 2);
        assert_eq!(graph.store.index_of(&side), None);
        assert!(graph.store.outside_scope(&side));
    }

    #[test]
    fn the_scope_last_asked_for_again_changes_nothing() {
        let f = Fixture::new();
        let (dir, _) = branched(&f, "a");
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        assert_eq!(
            state
                .set_graph_scope(id, GraphScope::All)
                .unwrap()
                .generation,
            0
        );
        let first = state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        let again = state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        assert_eq!((first.generation, again.generation), (1, 1));
        assert!(Arc::ptr_eq(&again, &state.graph(id).unwrap()));
    }

    #[test]
    fn all_mine_all_asked_quickly_ends_in_all() {
        let f = Fixture::new();
        let (dir, _) = branched(&f, "a");
        // Mine is chosen only with an e-mail; this repository's own, whatever the machine's.
        let ok = test_git::git(&dir)
            .args(["config", "user.email", "me@example.com"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let state = f.state();
        // Holds the Mine graph (generation 1) after its store started and before it is
        // put in place, until All has been asked for and answered.
        let (started_tx, started) = std::sync::mpsc::channel::<()>();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let released = Mutex::new(released);
        let hook = move |_, generation| {
            if generation == 1 {
                started_tx.send(()).unwrap();
                released.lock().unwrap().recv().unwrap();
            }
        };
        assert!(state.before_install.set(Box::new(hook)).is_ok());
        let id = state.open(&dir).unwrap().id;

        let (mine, all) = std::thread::scope(|s| {
            let mine = s.spawn(|| state.set_graph_scope(id, GraphScope::Mine).unwrap());
            started
                .recv_timeout(std::time::Duration::from_secs(30))
                .expect("the Mine graph started");
            let all = s
                .spawn(|| state.set_graph_scope(id, GraphScope::All).unwrap())
                .join()
                .unwrap();
            release.send(()).unwrap();
            (mine.join().unwrap(), all)
        });
        assert_eq!((all.generation, all.scope), (2, GraphScope::All));
        assert_eq!((mine.generation, mine.scope), (2, GraphScope::All));
        let graph = state.graph(id).unwrap();
        assert_eq!((graph.generation, graph.scope), (2, GraphScope::All));
        assert_eq!(complete_graph(&state, id).scope, GraphScope::All);
        state.refs_changed(id);
        let graph = complete_graph(&state, id);
        assert_eq!((graph.generation, graph.scope), (3, GraphScope::All));
    }

    #[test]
    fn every_later_graph_keeps_the_tabs_scope() {
        let f = Fixture::new();
        let (dir, _) = branched(&f, "a");
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        let scoped = |generation: u32| {
            let graph = complete_graph(&state, id);
            assert_eq!(
                (graph.generation, graph.scope),
                (generation, GraphScope::CurrentBranch)
            );
            graph
        };
        scoped(1);
        state.refs_changed(id);
        scoped(2);
        assert_eq!(state.replace_graph(id).unwrap(), 3);
        scoped(3);
        state.set_graph_commit_limit(100).unwrap();
        assert_eq!(scoped(4).limit, 100);

        // A merge whose second parent is the first parent's own parent, with a newer
        // commit time: the streaming walk of the checked-out branch places it too early,
        // so the graph is replaced by an exact one, in the tab's scope. The merge is made
        // after the scope is set, so the scope's first graph is a streaming one.
        let skewed = f.repo("skewed");
        let t = 1_600_000_000;
        git_at(
            &skewed,
            &["commit", "-q", "--allow-empty", "-m", "A"],
            t + 100,
        );
        git_at(
            &skewed,
            &["commit", "-q", "--allow-empty", "-m", "B"],
            t + 50,
        );
        let id = state.open(&skewed).unwrap().id;
        let first = complete_graph(&state, id);
        assert!(!first.store.needs_exact());
        let graph = state
            .set_graph_scope(id, GraphScope::CurrentBranch)
            .unwrap();
        assert_eq!((graph.generation, graph.exact), (1, false));

        let (a, b) = (rev_parse(&skewed, "HEAD~1"), rev_parse(&skewed, "HEAD"));
        let tree = rev_parse(&skewed, "HEAD^{tree}");
        let date = format!("{} +0000", t + 200);
        let out = test_git::git(&skewed)
            .args(["commit-tree", &tree, "-p", &b, "-p", &a, "-m", "M"])
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .unwrap();
        assert!(out.status.success());
        let merge = String::from_utf8(out.stdout).unwrap().trim().to_string();
        git_at(&skewed, &["reset", "-q", "--hard", &merge], t + 200);

        state.refs_changed(id);
        let graph = complete_graph(&state, id);
        assert_eq!(
            (graph.generation, graph.scope),
            (2, GraphScope::CurrentBranch)
        );
        assert!(
            !graph.exact && graph.store.needs_exact(),
            "the streaming walk needs help"
        );
        state.graph_completed(id, 2);
        let graph = complete_graph(&state, id);
        assert_eq!(
            (graph.generation, graph.exact, graph.scope),
            (3, true, GraphScope::CurrentBranch)
        );
        assert_eq!(graph.store.len().known, 3);
    }

    #[test]
    fn a_scope_belongs_to_its_tab() {
        let f = Fixture::new();
        let (a, _) = branched(&f, "a");
        let (b, _) = branched(&f, "b");
        let state = f.state();
        let a_id = state.open(&a).unwrap().id;
        let b_id = state.open(&b).unwrap().id;
        let b_graph = state.graph(b_id).unwrap();
        state
            .set_graph_scope(a_id, GraphScope::CurrentBranch)
            .unwrap();
        assert!(Arc::ptr_eq(&b_graph, &state.graph(b_id).unwrap()));
        assert_eq!((b_graph.generation, b_graph.scope), (0, GraphScope::All));

        state.close(a_id).unwrap();
        let a_id = state.open(&a).unwrap().id;
        let graph = state.graph(a_id).unwrap();
        assert_eq!((graph.generation, graph.scope), (0, GraphScope::All));
        assert_eq!(
            state
                .set_graph_scope(a_id, GraphScope::All)
                .unwrap()
                .generation,
            0,
            "a reopened tab's scope is All"
        );
    }

    #[test]
    fn a_graph_carries_the_email_it_started_with() {
        let f = Fixture::new();
        let (dir, _) = branched(&f, "a");
        let config = |email: &str| {
            let ok = test_git::git(&dir)
                .args(["config", "user.email", email])
                .status()
                .unwrap()
                .success();
            assert!(ok);
        };
        config("me@example.com");
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        assert_eq!(
            state.graph(id).unwrap().email.as_deref(),
            Some("me@example.com")
        );
        let mine = state.set_graph_scope(id, GraphScope::Mine).unwrap();
        assert_eq!(
            (mine.generation, mine.scope, mine.email.as_deref()),
            (1, GraphScope::Mine, Some("me@example.com"))
        );

        config("other@example.com");
        state.refs_changed(id);
        let graph = state.graph(id).unwrap();
        assert_eq!(
            (graph.generation, graph.scope, graph.email.as_deref()),
            (2, GraphScope::Mine, Some("other@example.com"))
        );
    }

    /// B73: `user.email` is read again when Mine is asked for, and when the graph in place
    /// has none (the interface asks for its scope again when the window comes back after
    /// the tip said to set it). Mine is never built without one.
    #[test]
    fn user_email_is_read_again_when_mine_is_asked_for_or_the_graph_has_none() {
        let f = Fixture::new();
        let (dir, _) = branched(&f, "a");
        let config = |email: &str| {
            let ok = test_git::git(&dir)
                .args(["config", "user.email", email])
                .status()
                .unwrap()
                .success();
            assert!(ok);
        };
        // An empty e-mail of the repository's own: none, whatever the machine's is.
        config("");
        let state = f.state();
        let id = state.open(&dir).unwrap().id;
        let shown = |g: &Graph| (g.generation, g.scope, g.email.clone());
        assert_eq!(shown(&state.graph(id).unwrap()), (0, GraphScope::All, None));
        // Mine without an e-mail: nothing starts, the scope stays.
        let g = state.set_graph_scope(id, GraphScope::Mine).unwrap();
        assert_eq!(shown(&g), (0, GraphScope::All, None));
        let g = state.set_graph_scope(id, GraphScope::All).unwrap();
        assert_eq!(shown(&g), (0, GraphScope::All, None), "nothing new to read");

        // Set meanwhile: the same scope asked again reads it, and the graph follows.
        config("me@example.com");
        let g = state.set_graph_scope(id, GraphScope::All).unwrap();
        assert_eq!(
            shown(&g),
            (1, GraphScope::All, Some("me@example.com".into()))
        );
        let g = state.set_graph_scope(id, GraphScope::All).unwrap();
        assert_eq!(
            g.generation, 1,
            "an e-mail in place is not read again for All"
        );
        let g = state.set_graph_scope(id, GraphScope::Mine).unwrap();
        assert_eq!(
            shown(&g),
            (2, GraphScope::Mine, Some("me@example.com".into()))
        );
        // Mine asked again reads it again.
        config("other@example.com");
        let g = state.set_graph_scope(id, GraphScope::Mine).unwrap();
        assert_eq!(
            shown(&g),
            (3, GraphScope::Mine, Some("other@example.com".into()))
        );
        let g = state.set_graph_scope(id, GraphScope::Mine).unwrap();
        assert_eq!(g.generation, 3, "the same e-mail starts nothing");
    }

    #[test]
    fn a_scope_for_a_closed_tab_is_the_closed_tab_error() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        state.close(id).unwrap();
        for id in [id, RepoId(999)] {
            let Err(e) = state.set_graph_scope(id, GraphScope::Mine) else {
                panic!("a closed tab has no scope");
            };
            assert_eq!(e.kind, ErrorKind::NotARepo);
            assert_eq!(e.message, "That repository is no longer open.");
        }
    }

    #[test]
    fn restore_keeps_an_unreachable_saved_tab_as_gone_and_drops_a_non_repository() {
        let f = Fixture::new();
        let (a, b, c, d) = (f.repo("a"), f.repo("b"), f.repo("c"), f.repo("d"));
        {
            let state = f.state();
            for p in [&a, &b, &c, &d] {
                state.open(p).unwrap();
            }
        }
        // `c` cannot be reached (as on a volume not mounted); `d` is a folder, no longer
        // a repository.
        std::fs::remove_dir_all(&c).unwrap();
        std::fs::remove_dir_all(d.join(".git")).unwrap();
        let (c_path, d_path) = (
            c.to_string_lossy().into_owned(),
            d.to_string_lossy().into_owned(),
        );

        let state = f.state();
        let s = state.restore().unwrap();
        let names: Vec<_> = s.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert_eq!(
            s.active, 2,
            "active tab was dropped: its left neighbour is active"
        );
        let gone = s.tabs[2].id;
        assert!(state.is_gone(gone).unwrap());
        assert!(s.tabs[2].head.is_none(), "HEAD was never read");
        assert_eq!(state.repo(gone).unwrap_err().kind, ErrorKind::NotARepo);
        assert!(state.writer(gone).is_err());
        assert!(state.graph(gone).is_err());
        assert_eq!(s.dropped, std::slice::from_ref(&d_path));
        assert_eq!(s.notices.len(), 1, "{:?}", s.notices);
        assert!(
            s.notices.iter().any(|n| n.starts_with(&c_path)
                && n.contains("cannot be found")
                && n.contains("not mounted")),
            "{:?}",
            s.notices
        );
        assert!(
            s.recent.contains(&c_path),
            "an unreachable path stays recent"
        );
        assert!(!s.recent.contains(&d_path));

        let saved = settings::load(&f.config());
        assert_eq!(saved.open_tabs.len(), 3);
        assert!(saved.recent.contains(&c_path));
        assert!(!saved.recent.contains(&d_path));

        // Later answers keep the gone tab and report nothing again.
        let again = state.restore().unwrap();
        assert_eq!(again.tabs.len(), 3);
        assert!(again.dropped.is_empty() && again.notices.is_empty());

        // The folder is back: opening it replaces the gone tab in its place.
        f.repo("c");
        let fresh = state.open(&c).unwrap().id;
        assert_ne!(fresh, gone);
        assert!(!state.is_gone(fresh).unwrap());
        let s = state.restore().unwrap();
        assert_eq!(s.tabs[2].id, fresh);
        assert!(s.tabs[2].head.is_some());
    }

    #[test]
    fn a_saved_tab_that_cannot_be_read_is_kept_as_gone() {
        let f = Fixture::new();
        let a = f.repo("a");
        f.state().open(&a).unwrap();
        // The folder is there, with a `.git` that cannot be opened.
        std::fs::remove_dir_all(a.join(".git")).unwrap();
        std::fs::write(a.join(".git"), "not a gitdir line\n").unwrap();

        let state = f.state();
        let s = state.restore().unwrap();
        assert_eq!(s.tabs.len(), 1);
        assert!(state.is_gone(s.tabs[0].id).unwrap());
        assert!(s.dropped.is_empty());
        assert!(
            s.notices[0].contains("could not be opened"),
            "{:?}",
            s.notices
        );
        assert!(s.recent.contains(&a.to_string_lossy().into_owned()));
    }

    /// B183: a saved tab that cannot be opened is told in the app's own words, never with
    /// an empty reason or the system's error text.
    #[cfg(unix)]
    #[test]
    fn a_saved_tab_that_cannot_be_opened_or_reached_is_told_in_words() {
        use std::os::unix::fs::PermissionsExt;
        let f = Fixture::new();
        let p = f.repo("p");
        let inner = p.join("inner");
        let locked = f.base().join("locked");
        std::fs::create_dir_all(&locked).unwrap();
        let hidden = locked.join("h");
        for dir in [&inner, &hidden] {
            std::fs::create_dir_all(dir).unwrap();
            let ok = test_git::git(dir)
                .args(["init", "-q"])
                .status()
                .unwrap()
                .success();
            assert!(ok);
        }
        {
            let state = f.state();
            state.open(&inner).unwrap();
            state.open(&hidden).unwrap();
        }
        // `inner` has a `.git` that is no repository, inside the repository `p`.
        std::fs::remove_dir_all(inner.join(".git")).unwrap();
        std::fs::create_dir(inner.join(".git")).unwrap();
        // `h` is in a folder GitPerseus may not look into.
        let mode = |m| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(m));
        mode(0o000).unwrap();
        let s = f.state().restore();
        mode(0o700).unwrap();
        let s = s.unwrap();
        assert_eq!(s.tabs.len(), 2);
        let inner = inner.to_string_lossy().into_owned();
        let hidden = hidden.to_string_lossy().into_owned();
        let said = |path: &str| {
            s.notices
                .iter()
                .find(|n| n.starts_with(&format!("{path} ")))
                .cloned()
                .unwrap_or_else(|| panic!("{path}: {:?}", s.notices))
        };
        assert_eq!(
            said(&inner),
            format!(
                "{inner} could not be opened as a Git repository. Its tab stays, unavailable, \
                 until you close it; open the folder again once it is back."
            )
        );
        assert_eq!(
            said(&hidden),
            format!(
                "{hidden} cannot be reached: GitPerseus is not allowed to look into its folder. \
                 Its tab stays, unavailable, until you close it; open the folder again once \
                 it is back."
            )
        );
    }

    /// A saved tab whose path holds a line break or a hidden character is told in one
    /// line with no raw hidden character: the path and the core's reason, which may hold
    /// the path too, are made one line.
    #[test]
    fn a_saved_tab_with_a_hidden_character_in_its_path_is_told_in_one_line() {
        let f = Fixture::new();
        let missing = f.repo("m\nn\u{202E}o");
        let broken = f.repo("b\nc\u{200B}d");
        {
            let state = f.state();
            state.open(&missing).unwrap();
            state.open(&broken).unwrap();
        }
        std::fs::remove_dir_all(&missing).unwrap();
        // A `.git` that is not a gitdir line: opening fails with the core's reason, which
        // names the path.
        std::fs::remove_dir_all(broken.join(".git")).unwrap();
        std::fs::write(broken.join(".git"), "not a gitdir line\n").unwrap();

        let s = f.state().restore().unwrap();
        assert_eq!(s.notices.len(), 2, "{:?}", s.notices);
        for n in &s.notices {
            assert!(
                !n.chars()
                    .any(|c| matches!(c, '\n' | '\r' | '\u{202E}' | '\u{200B}')),
                "{n:?}"
            );
        }
        let missing = perseus_core::one_line(&missing.to_string_lossy());
        assert!(missing.ends_with(r"/m\nn\u{202e}o"), "{missing}");
        assert_eq!(
            s.notices[0],
            format!(
                "{missing} cannot be found: it was moved or deleted, or it is on a volume \
                 that is not mounted. Its tab stays, unavailable, until you close it; open the \
                 folder again once it is back."
            )
        );
        let broken = perseus_core::one_line(&broken.to_string_lossy());
        assert!(
            s.notices[1].starts_with(&format!("{broken} could not be opened")),
            "{:?}",
            s.notices[1]
        );
    }

    /// An error that names a gone tab's folder raw (`The folder … is missing.`) still
    /// crosses to the interface as one line with no raw hidden character: the core's
    /// error makes its message one line when it is serialized.
    #[test]
    fn a_gone_tabs_error_crosses_to_the_interface_as_one_line() {
        let f = Fixture::new();
        let missing = f.repo("m\nn\u{202E}o\u{200B}");
        f.state().open(&missing).unwrap();
        std::fs::remove_dir_all(&missing).unwrap();
        let state = f.state();
        let s = state.restore().unwrap();
        let e = state.repo(s.tabs[0].id).unwrap_err();
        assert!(e.message.contains('\n'), "the core keeps its sentence");
        let sent = serde_json::to_value(&e).unwrap();
        let message = sent["message"].as_str().unwrap();
        assert!(
            !message
                .chars()
                .any(|c| matches!(c, '\n' | '\r' | '\u{202E}' | '\u{200B}')),
            "{message:?}"
        );
        assert!(message.starts_with("The folder ") && message.contains(r"m\nn\u{202e}o\u{200b}"));
    }

    /// B152: a saved tab whose folder is no longer a repository is told once: the
    /// interface words it from `dropped`, and the core adds no second sentence.
    #[test]
    fn a_dropped_saved_tab_is_told_only_through_dropped() {
        let f = Fixture::new();
        let d = f.repo("d");
        f.state().open(&d).unwrap();
        std::fs::remove_dir_all(d.join(".git")).unwrap();
        let s = f.state().restore().unwrap();
        assert_eq!(s.dropped, [d.to_string_lossy().into_owned()]);
        assert!(s.notices.is_empty(), "{:?}", s.notices);
    }

    /// B43: a tab a restore finds gone is marked once the change is in, its terminals are
    /// ended, and the interface is told, as a watcher's report does.
    #[test]
    fn a_tab_a_restore_finds_gone_is_told() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        let state = f.state();
        let a_id = state.open(&a).unwrap().id;
        let b_id = state.open(&b).unwrap().id;
        std::fs::remove_dir_all(&b).unwrap();
        let told = Mutex::new(Vec::new());
        state
            .restore_telling(|id| told.lock().unwrap().push(id))
            .unwrap();
        assert_eq!(*told.lock().unwrap(), [b_id]);
        assert!(state.is_gone(b_id).unwrap());
        assert!(!state.is_gone(a_id).unwrap());
        // Told once: the next answer reads nothing of it.
        state
            .restore_telling(|id| told.lock().unwrap().push(id))
            .unwrap();
        assert_eq!(told.lock().unwrap().len(), 1);
    }

    /// B44: of two overlapping restores, the one that read HEAD first never puts its older
    /// HEAD over the newer one, whichever applies last.
    #[test]
    fn an_older_head_read_never_replaces_a_newer_one() {
        let f = Fixture::new();
        let a = f.repo("a");
        add_commits(&a, 1);
        let state = Arc::new(f.state());
        let id = state.open(&a).unwrap().id;
        let once = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let inner = Arc::new(Mutex::new(None));
        {
            let (weak, once, inner, a) = (
                Arc::downgrade(&state),
                once.clone(),
                inner.clone(),
                a.clone(),
            );
            let _ = state.before_heads_apply.set(Box::new(move || {
                if once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    return;
                }
                // Between this restore's read and its change: HEAD moves, and another
                // restore reads and applies it.
                let ok = test_git::git(&a)
                    .args(["switch", "-q", "-c", "moved"])
                    .status()
                    .unwrap()
                    .success();
                assert!(ok);
                if let Some(state) = weak.upgrade() {
                    *inner.lock().unwrap() = Some(state.restore().unwrap());
                }
            }));
        }
        let outer = state.restore().unwrap();
        let inner = inner.lock().unwrap().take().unwrap();
        assert!(outer.seq > inner.seq);
        let branch = |s: &SessionState| format!("{:?}", s.tabs[0].head);
        assert!(branch(&inner).contains("moved"), "{}", branch(&inner));
        assert!(branch(&outer).contains("moved"), "{}", branch(&outer));
        let _ = id;
    }

    #[test]
    fn a_deleted_tab_folder_is_never_removed_by_a_later_restore() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        let state = f.state();
        let a_id = state.open(&a).unwrap().id;
        let b_id = state.open(&b).unwrap().id;
        let head = state.restore().unwrap().tabs[1].head.clone();
        assert!(head.is_some());

        // Truly deleted, and no watcher said so: the next restore finds it out.
        std::fs::remove_dir_all(&b).unwrap();
        state.writer(b_id).ok();
        let s = state.restore().unwrap();
        assert_eq!(
            s.tabs.iter().map(|t| t.id).collect::<Vec<_>>(),
            [a_id, b_id]
        );
        assert!(s.dropped.is_empty() && s.notices.is_empty());
        assert!(state.is_gone(b_id).unwrap());
        assert_eq!(s.tabs[1].head, head, "a gone tab keeps its last HEAD");

        // Every later answer keeps it; nothing reads it again.
        for _ in 0..3 {
            let s = state.restore().unwrap();
            assert_eq!(s.tabs.len(), 2);
            assert!(state.is_gone(b_id).unwrap());
        }
        assert_eq!(settings::load(&f.config()).open_tabs.len(), 2);

        // Only closing it removes it, with everything kept for it.
        state.close(b_id).unwrap();
        assert!(lock(&state.gone).is_empty());
        assert!(!state.writers.lock().unwrap().contains_key(&b_id));
        assert_eq!(state.restore().unwrap().tabs.len(), 1);
    }

    #[test]
    fn a_tab_whose_head_cannot_be_read_for_a_moment_is_kept_and_not_gone() {
        let f = Fixture::new();
        let a = f.repo("a");
        let state = f.state();
        let id = state.open(&a).unwrap().id;
        let head = state.restore().unwrap().tabs[0].head.clone();
        // HEAD names a branch whose reference cannot be parsed; the repository opens.
        std::fs::create_dir_all(a.join(".git/refs/heads")).unwrap();
        let branch = match &head {
            Some(HeadState::Unborn(name) | HeadState::Branch(name)) => name.clone(),
            other => panic!("{other:?}"),
        };
        std::fs::write(a.join(".git/refs/heads").join(&branch), "not an id\n").unwrap();
        assert!(
            Repo::open_isolated(&a).unwrap().head().is_err(),
            "the read must fail"
        );

        let s = state.restore().unwrap();
        assert_eq!(s.tabs.len(), 1);
        assert_eq!(s.tabs[0].id, id);
        assert_eq!(s.tabs[0].head, head);
        assert!(!state.is_gone(id).unwrap());
        state.repo(id).unwrap();
    }

    #[test]
    fn session_answers_are_numbered_in_the_order_of_the_states_they_describe() {
        let f = Fixture::new();
        let (a, b) = (f.repo("a"), f.repo("b"));
        let state = f.state();
        let first = state.restore().unwrap().seq;
        let a_id = state.open(&a).unwrap().id;
        state.open(&b).unwrap();
        let second = state.restore().unwrap();
        assert!(second.seq > first);
        state.activate(a_id).unwrap();
        let third = state.restore().unwrap();
        assert!(third.seq > second.seq);
        assert_eq!(third.active, 0);

        // From many threads at once: every answer has its own number.
        let mut seqs: Vec<u32> = std::thread::scope(|scope| {
            let runs: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| state.restore().unwrap().seq))
                .collect();
            runs.into_iter().map(|r| r.join().unwrap()).collect()
        });
        seqs.sort();
        seqs.dedup();
        assert_eq!(seqs.len(), 8);
        assert!(seqs[0] > third.seq);
    }

    const OP: &str = "3f2b8c1e-7a4d-4e9b-9c2a-1b5d6e7f8a90";

    #[test]
    fn op_ids_must_be_canonical_uuids() {
        let state = AppState::without_settings(Err(closed()));
        for bad in [
            "",
            "not-a-uuid",
            "3f2b8c1e7a4d4e9b9c2a1b5d6e7f8a90",
            "{3f2b8c1e-7a4d-4e9b-9c2a-1b5d6e7f8a90}",
            "3f2b8c1e-7a4d-4e9b-9c2a-1b5d6e7f8a9g",
            "3f2b8c1e-7a4d-4e9b-9c2a-1b5d6e7f8a90 ",
            "3f2b8c1e_7a4d-4e9b-9c2a-1b5d6e7f8a90",
        ] {
            assert!(state.op_begin(bad).is_err(), "{bad:?}");
        }
        assert!(state.op_begin(OP).is_ok());
        assert!(state.op_begin(&OP.to_uppercase()).is_ok());
        let running = state.op_begin(OP).unwrap();
        assert!(
            state.op_begin(&OP.to_uppercase()).is_err(),
            "same id, other case"
        );
        state.op_cancel(&OP.to_uppercase());
        assert!(running.cancel_token().is_cancelled());
    }

    /// A state with writes started and repository `a` open, whose `pre-commit` hook
    /// writes its process id to `hook.pid` and then hangs.
    fn hung_commit(f: &Fixture) -> (AppState, RepoId, PathBuf) {
        let a = f.repo("a");
        let pid = a.join("hook.pid");
        let hook = a.join(".git/hooks/pre-commit");
        std::fs::write(
            &hook,
            format!("#!/bin/sh\necho $$ > '{}'\nsleep 60\n", pid.display()),
        )
        .unwrap();
        let ok = Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
        assert!(ok.success());
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let env = test_git::git_env_with(&f.base(), Path::new("/dev/null"), &test_git::IDENTITY);
        state.start_writes(EnvSource::fixed(env), |_| {});
        let id = state.open(&a).unwrap().id;
        (state, id, pid)
    }

    /// Runs `commit --allow-empty` in `id` as operation `op_id`, calling `cancel` once
    /// the hook runs; returns the commit's result.
    fn commit_cancelled_by(
        state: &AppState,
        id: RepoId,
        pid: &Path,
        op_id: Option<&str>,
        cancel: impl FnOnce(),
    ) -> Result<String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let writer = state.writer(id).unwrap();
        rt.block_on(async {
            let (result, ()) = tokio::join!(
                state.run_as_op(op_id, writer.commit("held", false)),
                async {
                    while !pid.exists() {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                    cancel();
                }
            );
            result
        })
    }

    #[test]
    fn a_write_given_an_op_id_is_cancelled_by_op_cancel_and_its_id_freed() {
        let f = Fixture::new();
        let (state, id, pid) = hung_commit(&f);
        let err =
            commit_cancelled_by(&state, id, &pid, Some(OP), || state.op_cancel(OP)).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(state.running_ops(), 0, "the id is free again");
        let last = state.oplog_list().pop().unwrap();
        assert!(last.output.contains("cancelled"), "{}", last.output);
    }

    #[test]
    fn running_writes_are_cancelled_at_exit() {
        let f = Fixture::new();
        let (state, id, pid) = hung_commit(&f);
        let err =
            commit_cancelled_by(&state, id, &pid, Some(OP), || state.cancel_all_ops()).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
    }

    #[test]
    fn a_write_op_id_is_checked_like_a_remote_one() {
        let f = Fixture::new();
        let (state, id, _) = hung_commit(&f);
        let writer = state.writer(id).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt
            .block_on(state.run_as_op(Some("not-a-uuid"), writer.commit("x", false)))
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
        assert!(!pid_written(&f), "nothing ran");
    }

    use crate::commands::remote::{set_upstream_write, unset_upstream_write};
    use crate::commands::steps::undo_drop_write;

    /// The operation id of the commit that holds the write turn in the tests below.
    const HOLD: &str = "9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d";

    /// The longest the tests below wait for the held commit's hook, or for a write to be
    /// registered, before they fail.
    const WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

    /// A state with writes started and repository `a` open: one commit on its current
    /// branch (the name returned), a remote `origin` (an address never reached) with a
    /// fetched `origin/main`, and a `pre-commit` hook that writes its process id to
    /// `hook.pid` and then hangs.
    fn held_repo(f: &Fixture) -> (AppState, RepoId, PathBuf, String) {
        let a = f.repo("a");
        let env = test_git::git_env_with(&f.base(), Path::new("/dev/null"), &test_git::IDENTITY);
        let git = |args: &[&str]| {
            let out = test_git::git_with(&a, &env).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?}");
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        };
        git(&["commit", "--allow-empty", "-qm", "one"]);
        git(&["remote", "add", "origin", "/nowhere/origin.git"]);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let branch = git(&["symbolic-ref", "--short", "HEAD"]);
        let (state, id, pid) = {
            let pid = a.join("hook.pid");
            let hook = a.join(".git/hooks/pre-commit");
            std::fs::write(
                &hook,
                format!("#!/bin/sh\necho $$ > '{}'\nsleep 60\n", pid.display()),
            )
            .unwrap();
            let ok = Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
            assert!(ok.success());
            let state = AppState::without_settings(perseus_core::platform::locate_git());
            state.start_writes(EnvSource::fixed(env.clone()), |_| {});
            let id = state.open(&a).unwrap().id;
            (state, id, pid)
        };
        (state, id, pid, branch)
    }

    /// Runs `write` (a command's write, given operation id `OP`) while a hung commit
    /// (operation `HOLD`) holds the write turn, cancels `OP` once it is registered (failing
    /// after [`WAIT_LIMIT`] when `write` never registers it), then cancels the commit;
    /// returns `write`'s result.
    fn cancelled_while_waiting<T>(
        state: &AppState,
        id: RepoId,
        pid: &Path,
        write: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let writer = state.writer(id).unwrap();
        // Boxed: the writes' futures together are too large for a test thread's stack.
        rt.block_on(Box::pin(async {
            let held = Box::pin(state.run_as_op(Some(HOLD), writer.commit("held", false)));
            let waiting = async {
                let hook_ran = async {
                    while !pid.exists() {
                        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    }
                };
                if tokio::time::timeout(WAIT_LIMIT, hook_ran).await.is_err() {
                    state.op_cancel(HOLD);
                    panic!("the held commit's hook did not run within {WAIT_LIMIT:?}");
                }
                let cancel = async {
                    let registered = async {
                        while state.running_ops() < 2 {
                            tokio::task::yield_now().await;
                        }
                    };
                    if tokio::time::timeout(WAIT_LIMIT, registered).await.is_err() {
                        state.cancel_all_ops();
                        panic!("the write was not registered within {WAIT_LIMIT:?}");
                    }
                    state.op_cancel(OP);
                };
                let write = Box::pin(write);
                let (result, ()) = tokio::join!(write, cancel);
                state.op_cancel(HOLD);
                result
            };
            let (held, result) = tokio::join!(held, waiting);
            assert_eq!(held.unwrap_err().kind, ErrorKind::Cancelled);
            result
        }))
    }

    /// `branch.<branch>.remote` in repository `id`'s own configuration, if set.
    fn upstream_remote(state: &AppState, id: RepoId, branch: &str) -> Option<String> {
        let dir = state.writer(id).unwrap().repo().workdir().to_path_buf();
        let out = test_git::git(&dir)
            .args(["config", "--local", &format!("branch.{branch}.remote")])
            .output()
            .unwrap();
        out.status
            .success()
            .then(|| String::from_utf8(out.stdout).unwrap().trim().to_string())
    }

    /// Setting an upstream as an operation is cancelled while it waits for the write turn:
    /// nothing is written. The same write uncancelled sets it.
    #[test]
    fn setting_an_upstream_as_an_operation_can_be_cancelled() {
        let f = Fixture::new();
        let (state, id, pid, branch) = held_repo(&f);
        let writer = state.writer(id).unwrap();
        let err = cancelled_while_waiting(
            &state,
            id,
            &pid,
            set_upstream_write(&state, &writer, &branch, "origin", "main", Some(OP)),
        )
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(state.running_ops(), 0, "both ids are free again");
        assert_eq!(upstream_remote(&state, id, &branch), None);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(Box::pin(set_upstream_write(
            &state,
            &writer,
            &branch,
            "origin",
            "main",
            Some(OP),
        )))
        .unwrap();
        assert_eq!(
            upstream_remote(&state, id, &branch).as_deref(),
            Some("origin")
        );
    }

    /// Removing an upstream as an operation is cancelled while it waits for the write
    /// turn: the upstream stays.
    #[test]
    fn removing_an_upstream_as_an_operation_can_be_cancelled() {
        let f = Fixture::new();
        let (state, id, pid, branch) = held_repo(&f);
        let writer = state.writer(id).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(Box::pin(writer.set_upstream(&branch, "origin", "main")))
            .unwrap();
        drop(rt);
        let write = unset_upstream_write(&state, &writer, &branch, Some(OP));
        let err = cancelled_while_waiting(&state, id, &pid, write).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(state.running_ops(), 0, "both ids are free again");
        assert_eq!(
            upstream_remote(&state, id, &branch).as_deref(),
            Some("origin")
        );
    }

    /// Dropping an undo step as an operation is cancelled while it waits for the write
    /// turn: it ends as `Cancelled`, not with the drop's own answer (here a refusal: no
    /// step is stuck), which it gives uncancelled.
    #[test]
    fn dropping_an_undo_step_as_an_operation_can_be_cancelled_before_it_starts() {
        let f = Fixture::new();
        let (state, id, pid, _) = held_repo(&f);
        let writer = state.writer(id).unwrap();
        let write = undo_drop_write(&state, &writer, 1, &[], false, Some(OP));
        let err = cancelled_while_waiting(&state, id, &pid, write).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(state.running_ops(), 0, "both ids are free again");

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = rt
            .block_on(Box::pin(undo_drop_write(
                &state,
                &writer,
                1,
                &[],
                false,
                Some(OP),
            )))
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(err.message.contains("not stuck"), "{}", err.message);
    }

    fn pid_written(f: &Fixture) -> bool {
        f.base().join("a/hook.pid").exists()
    }

    #[test]
    fn a_live_op_id_cannot_be_reused_and_is_freed_when_its_operation_ends() {
        let state = AppState::without_settings(Err(closed()));
        let running = state.op_begin(OP).unwrap();
        assert_eq!(
            state.op_begin(OP).err().map(|e| e.kind),
            Some(ErrorKind::Busy)
        );
        assert!(!running.cancel_token().is_cancelled());
        state.op_cancel(OP);
        assert!(running.cancel_token().is_cancelled());
        drop(running);
        assert!(lock(&state.ops).is_empty());
        // Finished or unknown: cancelling does nothing.
        state.op_cancel(OP);
        state.op_cancel("anything");
        let again = state.op_begin(OP).unwrap();
        assert!(!again.cancel_token().is_cancelled());
    }

    /// Terminal tests start `/bin/sh` with a clean environment (never the person's own
    /// shell or startup files). Each shell writes its process id to a file; a session
    /// left open by a failed assertion is ended when the state is dropped.
    mod terminals {
        use super::*;
        use std::time::{Duration, Instant};

        const WITHIN: Duration = Duration::from_secs(10);

        /// Starts `/bin/sh` in `root` and returns once it has written its process id to
        /// `pid_file`.
        fn sh(root: &Path, pid_file: &Path) -> Result<TermSession> {
            let env = HashMap::from([
                ("PATH".to_string(), "/usr/bin:/bin".to_string()),
                ("HOME".to_string(), root.display().to_string()),
            ]);
            let session = TermSession::open_shell(
                Path::new("/bin/sh"),
                &[],
                root,
                &env,
                80,
                24,
                |_| {},
                || {},
            )?;
            session.write(format!("echo $$ > '{}'\n", pid_file.display()).as_bytes())?;
            pid(pid_file);
            Ok(session)
        }

        fn pid(file: &Path) -> u32 {
            let deadline = Instant::now() + WITHIN;
            loop {
                let read = std::fs::read_to_string(file).ok();
                if let Some(pid) = read.and_then(|s| s.trim().parse().ok()) {
                    return pid;
                }
                assert!(Instant::now() < deadline, "the shell never wrote its id");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// Waits until shell `pid` (this process's child) is gone, reaped included.
        fn gone_within(pid: u32) -> bool {
            let deadline = Instant::now() + WITHIN;
            loop {
                let out = Command::new("ps")
                    .args(["-o", "ppid=", "-p", &pid.to_string()])
                    .output()
                    .unwrap();
                let ppid = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if ppid != std::process::id().to_string() {
                    return true;
                }
                if Instant::now() >= deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        #[test]
        fn a_tab_has_one_terminal_in_its_root_and_closing_the_tab_ends_it() {
            let f = Fixture::new();
            let root = f.repo("a");
            let state = f.state();
            let id = state.open(&root).unwrap().id;
            let first = state
                .term_open(id, |cwd, _, _, _| {
                    assert_eq!(cwd, root.as_path());
                    sh(cwd, &f.base().join("first.pid"))
                })
                .unwrap();
            let first_pid = pid(&f.base().join("first.pid"));
            assert!(state.term(first).is_ok());
            assert!(state.term(first + 100).is_err(), "an unknown id is refused");

            // A second open replaces the first, which is ended.
            let second = state
                .term_open(id, |cwd, _, _, _| sh(cwd, &f.base().join("second.pid")))
                .unwrap();
            assert_ne!(first, second);
            assert!(state.term(first).is_err());
            assert!(gone_within(first_pid), "the replaced shell was left");
            let second_pid = pid(&f.base().join("second.pid"));

            state.close(id).unwrap();
            assert!(state.term(second).is_err());
            assert!(state.term_close(second).is_err(), "a closed id is refused");
            assert!(gone_within(second_pid), "closing the tab left its shell");
        }

        #[test]
        fn term_close_ends_the_session_and_refuses_it_after() {
            let f = Fixture::new();
            let root = f.repo("a");
            let state = f.state();
            let id = state.open(&root).unwrap().id;
            let term = state
                .term_open(id, |cwd, _, _, _| sh(cwd, &f.base().join("shell.pid")))
                .unwrap();
            let shell = pid(&f.base().join("shell.pid"));
            state.term_close(term).unwrap();
            assert!(gone_within(shell));
            assert!(state.term_close(term).is_err());
            assert!(state.term(term).is_err());
        }

        #[test]
        fn a_gone_tab_ends_its_terminal_and_refuses_a_new_one() {
            let f = Fixture::new();
            let root = f.repo("a");
            let state = f.state();
            let id = state.open(&root).unwrap().id;
            let term = state
                .term_open(id, |cwd, _, _, _| sh(cwd, &f.base().join("shell.pid")))
                .unwrap();
            let shell = pid(&f.base().join("shell.pid"));
            state.mark_gone(id);
            assert!(state.term(term).is_err());
            assert!(gone_within(shell));
            let again = state.term_open(id, |_, _, _, _| panic!("no session for a gone tab"));
            assert_eq!(again.err().map(|e| e.kind), Some(ErrorKind::NotARepo));
        }

        #[test]
        fn a_terminal_started_while_its_tab_closes_is_ended() {
            let f = Fixture::new();
            let root = f.repo("a");
            let state = f.state();
            let id = state.open(&root).unwrap().id;
            let opened = state.term_open(id, |cwd, _, _, _| {
                let session = sh(cwd, &f.base().join("shell.pid"));
                state.close(id).unwrap();
                session
            });
            assert_eq!(opened.err().map(|e| e.kind), Some(ErrorKind::NotARepo));
            assert!(gone_within(pid(&f.base().join("shell.pid"))));
        }

        #[test]
        fn term_ack_acts_only_on_an_open_session_and_its_window_closes_with_it() {
            let f = Fixture::new();
            let root = f.repo("a");
            let state = f.state();
            let id = state.open(&root).unwrap().id;
            let mut window = None;
            let term = state
                .term_open(id, |cwd, _, w, _| {
                    window = Some(w);
                    sh(cwd, &f.base().join("shell.pid"))
                })
                .unwrap();
            let window = window.unwrap();
            assert!(window.take(1000));
            state.term_ack(term, 400).unwrap();
            assert_eq!(window.outstanding(), 600);
            // More than is outstanding is clamped.
            state.term_ack(term, u32::MAX).unwrap();
            assert_eq!(window.outstanding(), 0);
            assert!(
                state.term_ack(term + 100, 1).is_err(),
                "an unknown id is refused"
            );

            state.term_close(term).unwrap();
            assert!(state.term_ack(term, 1).is_err(), "a closed id is refused");
            assert!(!window.take(1), "the window closes with the session");
        }

        #[test]
        fn a_shell_whose_exit_callback_ran_before_registration_is_ended_and_kept_until_closed() {
            let f = Fixture::new();
            let root = f.repo("a");
            let state = f.state();
            let id = state.open(&root).unwrap().id;
            let pid_file = f.base().join("shell.pid");
            let script = format!("echo $$ > '{}'; exit 0", pid_file.display());
            let term = state
                .term_open(id, |cwd, _, _, exit_seen| {
                    let env = HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]);
                    let mark = exit_seen.clone();
                    let session = TermSession::open_shell(
                        Path::new("/bin/sh"),
                        &["-c", &script],
                        cwd,
                        &env,
                        80,
                        24,
                        |_| {},
                        move || mark.mark(),
                    )?;
                    // The exit callback runs, and finds nothing registered.
                    let deadline = Instant::now() + WITHIN;
                    while !exit_seen.seen() {
                        assert!(Instant::now() < deadline, "the shell never exited");
                        std::thread::sleep(Duration::from_millis(20));
                    }
                    Ok(session)
                })
                .unwrap();
            // Ended, but registered until closed: its output and exit marker still
            // drain to the interface.
            let session = state.term(term).expect("the exited session was dropped");
            assert!(
                !session.write(b"x").unwrap(),
                "the exited session took input"
            );
            assert!(
                gone_within(pid(&pid_file)),
                "the exited shell was never reaped"
            );
            state.term_close(term).unwrap();
            assert!(state.term(term).is_err());
        }
    }

    #[test]
    fn a_writer_tells_the_steps_listener_its_tab() {
        let f = Fixture::new();
        let a = f.repo("a");
        std::fs::write(a.join("a.txt"), "a\n").unwrap();
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let into = heard.clone();
        state.on_steps_changed(move |id| into.lock().unwrap().push(id));
        let env = test_git::git_env(&f.base(), Path::new("/dev/null"));
        state.start_writes(EnvSource::fixed(env), |_| {});
        let id = state.open(&a).unwrap().id;

        let writer = state.writer(id).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(writer.stage(&["a.txt".to_string()])).unwrap();

        assert_eq!(*heard.lock().unwrap(), [id]);
    }
    /// The GitHub token is kept in the secret store only: not in the settings file, not
    /// in any file under the app's folder, not in the log, from which it is redacted.
    /// And nothing of GitHub's is made at launch.
    #[test]
    fn the_github_token_reaches_no_file_and_no_log() {
        use perseus_core::github::{MemoryStore, SecretStore};
        const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
        let f = Fixture::new();
        let state = f.state();
        state.start_writes(
            perseus_core::write::EnvSource::fixed(test_git::git_env(
                &f.base(),
                Path::new("/dev/null"),
            )),
            |_| {},
        );
        assert!(
            state.github.get().is_none(),
            "nothing of GitHub's at launch"
        );
        // Quitting before Settings was ever opened makes nothing of GitHub's either.
        state.end_github_connect();
        assert!(state.github.get().is_none());
        let store = MemoryStore::default();
        store
            .save(&format!("perseus-github-v1\noctocat\n{TOKEN}"))
            .unwrap();
        state.use_github_store(
            perseus_core::github::Endpoints::local(
                &perseus_core::github::test_server::closed_base(),
            ),
            "client",
            Box::new(store),
        );
        let status = state.github().status();
        assert!(status.connected);
        assert!(!serde_json::to_string(&status).unwrap().contains(TOKEN));
        state.set_theme(crate::settings::Theme::Dark).unwrap();
        state.open(&f.repo("a")).unwrap();
        let runner = state.runner().unwrap();
        assert_eq!(runner.redact(&format!("x {TOKEN} y")), "x [redacted] y");
        let mut files = vec![f.config()];
        let mut seen = 0;
        while let Some(path) = files.pop() {
            if path.is_dir() {
                files.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
            } else {
                seen += 1;
                let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                assert!(!text.contains(TOKEN), "{}", path.display());
            }
        }
        assert!(seen > 0, "the settings file was written");
        for entry in state.oplog_list() {
            assert!(!entry.command.contains(TOKEN) && !entry.output.contains(TOKEN));
        }
    }

    /// The token the prompt hub answers Git with comes from the sign-in, read when asked:
    /// there while connected, gone once disconnected (the Keychain here is a store in
    /// memory with a made-up token).
    #[test]
    fn the_sign_in_token_is_the_sign_ins_and_gone_after_disconnect() {
        use perseus_core::github::{MemoryStore, SecretStore};
        let f = Fixture::new();
        let state = f.state();
        let store = MemoryStore::default();
        store
            .save("perseus-github-v1\noctocat\ngho_madeUpStateToken0123456789")
            .unwrap();
        state.use_github_store(
            perseus_core::github::Endpoints::local(
                &perseus_core::github::test_server::closed_base(),
            ),
            "client",
            Box::new(store),
        );
        assert!(state.sign_in_token().is_some());
        state.github().disconnect().unwrap();
        assert!(state.sign_in_token().is_none());
    }
}

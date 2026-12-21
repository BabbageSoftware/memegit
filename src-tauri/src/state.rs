//! What the app holds between commands: the located Git, the settings, and the open tabs.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use memegit_core::graph::{GraphLen, GraphStore};
use memegit_core::oplog::{OpLog, OpLogEntry};
use memegit_core::platform::GitLocation;
use memegit_core::prompt::PromptHub;
use memegit_core::watch::Watcher;
use memegit_core::write::{EnvSource, GitRunner, RepoWriter};
use memegit_core::{CoreError, ErrorKind, HeadState, Repo, Result};
use serde::{Deserialize, Serialize};

use crate::settings::{self, Settings};

/// How many recent repositories the settings remember.
const RECENT_LIMIT: usize = 10;

/// The interface's handle for an open repository. Issued on open; never reused.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RepoId(pub u32);

/// An open repository as the tab bar shows it.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct RepoInfo {
    pub id: RepoId,
    pub name: String,
    pub path: String,
    pub head: HeadState,
}

/// The tabs restored at launch.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct SessionState {
    pub tabs: Vec<RepoInfo>,
    /// Index into `tabs`; 0 when there are none. `u32`: the bindings refuse `usize`.
    pub active: u32,
    pub recent: Vec<String>,
    /// Saved tab paths that no longer open; already removed from the settings.
    pub dropped: Vec<String>,
}

/// An open repository's commit graph. `generation` counts from 0 and goes up by one each
/// time the graph is replaced, so the interface can drop pages of a replaced graph.
pub struct Graph {
    pub generation: u32,
    pub store: GraphStore,
    /// Read with the exact walk: this repository's commit times are out of order enough
    /// that the streaming walk could not lay it out, so every later graph is exact too.
    pub exact: bool,
}

/// Receives graph progress: repository, graph generation, rows known.
type GraphListener = Box<dyn Fn(RepoId, u32, GraphLen) + Send + Sync>;

/// Shared state behind every command.
pub struct AppState {
    /// Where `settings.json` lives; `None` in measurement mode, which never reads
    /// or writes it.
    config_dir: Option<PathBuf>,
    git: Result<GitLocation>,
    session: Mutex<Session>,
    /// Starts the file watcher for a newly opened tab; unset in tests, which watch nothing.
    start_watch: OnceLock<StartWatch>,
    /// One watcher per open tab, dropped when the tab closes. Locked before `session`
    /// when both are needed.
    watchers: Mutex<HashMap<RepoId, Watcher>>,
    /// Tabs whose folder disappeared.
    gone: Mutex<HashSet<RepoId>>,
    /// Set once by [`AppState::start_writes`].
    writes: OnceLock<Writes>,
    /// One write queue per open repository, made on first use.
    writers: Mutex<HashMap<RepoId, Arc<RepoWriter>>>,
    /// Set once by [`AppState::use_prompts`]: the credential prompt hub and the
    /// askpass helper that talks to it.
    prompts: OnceLock<(Arc<PromptHub>, Option<PathBuf>)>,
    /// One graph per open tab. Locked before `session` (and `gone`) when both are
    /// needed, never while `watchers` or `writers` is held; readers clone the `Arc`
    /// and read without the lock.
    graphs: Mutex<HashMap<RepoId, Arc<Graph>>>,
    graph_listener: Arc<OnceLock<GraphListener>>,
}

/// What every write shares: the operation log and the runner (absent without Git).
struct Writes {
    oplog: Arc<OpLog>,
    runner: Result<Arc<GitRunner>>,
}

/// See [`AppState::set_watcher`].
type StartWatch = Box<dyn Fn(RepoId, &Repo) -> Result<Watcher> + Send + Sync>;

/// Tabs in order plus the settings they persist to. Cloned, changed, saved, then
/// swapped in, so a failed save leaves memory and disk agreeing.
#[derive(Clone)]
struct Session {
    settings: Settings,
    tabs: Vec<(RepoId, Repo)>,
    active: usize,
    next_id: u32,
    restored: bool,
}

impl AppState {
    /// Loads the settings from `config_dir`. `git` is the result of locating Git at launch.
    pub fn new(config_dir: PathBuf, git: Result<GitLocation>) -> Self {
        let settings = settings::load(&config_dir);
        Self::with(Some(config_dir), settings, git)
    }

    /// For measurement mode: default settings, nothing restored, nothing saved, so
    /// the person's session is untouched.
    pub fn without_settings(git: Result<GitLocation>) -> Self {
        Self::with(None, Settings::default(), git)
    }

    fn with(config_dir: Option<PathBuf>, settings: Settings, git: Result<GitLocation>) -> Self {
        Self {
            config_dir,
            git,
            session: Mutex::new(Session {
                settings,
                tabs: Vec::new(),
                active: 0,
                next_id: 1,
                restored: false,
            }),
            start_watch: OnceLock::new(),
            watchers: Mutex::new(HashMap::new()),
            gone: Mutex::new(HashSet::new()),
            writes: OnceLock::new(),
            writers: Mutex::new(HashMap::new()),
            prompts: OnceLock::new(),
            graphs: Mutex::new(HashMap::new()),
            graph_listener: Arc::new(OnceLock::new()),
        }
    }

    /// Lets Git commands ask for credentials through `hub`, run by the helper at
    /// `askpass`. Call before [`AppState::start_writes`]; later calls change nothing.
    pub fn use_prompts(&self, hub: Arc<PromptHub>, askpass: Option<PathBuf>) {
        let _ = self.prompts.set((hub, askpass));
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

    /// Records that tab `id`'s folder disappeared: its commands fail from now on.
    pub fn mark_gone(&self, id: RepoId) {
        lock(&self.gone).insert(id);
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
                Arc::new(GitRunner::new(git, env, oplog.clone(), askpass, hub))
            });
            Writes { oplog, runner }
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
        let writer = writers
            .entry(id)
            .or_insert_with(|| Arc::new(RepoWriter::new(repo, runner)));
        Ok(writer.clone())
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
        listener: impl Fn(RepoId, u32, GraphLen) + Send + Sync + 'static,
    ) {
        let _ = self.graph_listener.set(Box::new(listener));
    }

    /// The commit graph of open repository `id`; `NotARepo` once its tab is closed.
    pub fn graph(&self, id: RepoId) -> Result<Arc<Graph>> {
        self.lock_graphs().get(&id).cloned().ok_or_else(closed)
    }

    /// Replaces repository `id`'s graph with a new one read from the repository as it is
    /// now, one generation later; the old graph's walk stops. Returns the new generation.
    pub fn replace_graph(&self, id: RepoId) -> Result<u32> {
        let repo = self.repo(id)?;
        let mut graphs = self.lock_graphs();
        // The tab may have closed since `repo` was looked up.
        let current = graphs.get(&id).ok_or_else(closed)?;
        let generation = current.generation + 1;
        let exact = current.exact || current.store.needs_exact();
        graphs.insert(id, self.start_graph(id, generation, exact, &repo));
        Ok(generation)
    }

    /// Called when graph `generation` of repository `id` completes. If the streaming walk
    /// found commit times too far out of order, replaces it once with an exact graph.
    pub fn graph_completed(&self, id: RepoId, generation: u32) {
        let needs_exact = self
            .graph(id)
            .is_ok_and(|g| g.generation == generation && !g.exact && g.store.needs_exact());
        if needs_exact {
            // Fails only if the tab has closed meanwhile, which leaves nothing to replace.
            let _ = self.replace_graph(id);
        }
    }

    fn start_graph(&self, id: RepoId, generation: u32, exact: bool, repo: &Repo) -> Arc<Graph> {
        let listener = self.graph_listener.clone();
        let on_progress = move |len| {
            if let Some(listener) = listener.get() {
                listener(id, generation, len);
            }
        };
        let store = if exact {
            GraphStore::start_exact(repo, on_progress)
        } else {
            GraphStore::start(repo, on_progress)
        };
        Arc::new(Graph {
            generation,
            store,
            exact,
        })
    }

    /// Starts a graph for every tab that has none and drops the graphs of closed tabs.
    fn sync_graphs(&self) {
        let mut graphs = self.lock_graphs();
        let tabs = self.lock().tabs.clone();
        graphs.retain(|id, _| tabs.iter().any(|(tab, _)| tab == id));
        for (id, repo) in &tabs {
            if !graphs.contains_key(id) {
                let graph = self.start_graph(*id, 0, false, repo);
                graphs.insert(*id, graph);
            }
        }
    }

    fn lock_graphs(&self) -> MutexGuard<'_, HashMap<RepoId, Arc<Graph>>> {
        self.graphs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The Git found at launch, or why there is none.
    pub fn git(&self) -> Result<GitLocation> {
        self.git.clone()
    }

    /// The open repository `id`; `NotARepo` once its tab is closed or its folder is gone.
    pub fn repo(&self, id: RepoId) -> Result<Repo> {
        let repo = {
            let session = self.lock();
            session
                .tabs
                .iter()
                .find(|(tab, _)| *tab == id)
                .map(|(_, repo)| repo.clone())
                .ok_or_else(closed)?
        };
        if lock(&self.gone).contains(&id) {
            return Err(CoreError::new(
                ErrorKind::NotARepo,
                format!(
                    "The folder {} is missing. Close its tab, or restore the folder and open it again.",
                    repo.workdir().display()
                ),
            ));
        }
        Ok(repo)
    }

    /// Opens the repository at `path` in a tab and activates it. A repository that is
    /// already open is activated instead of opened twice.
    pub fn open(&self, path: &Path) -> Result<RepoInfo> {
        let repo = Repo::open(path)?;
        let head = repo.head()?;
        self.change(|s| {
            let index = match s
                .tabs
                .iter()
                .position(|(_, r)| r.workdir() == repo.workdir())
            {
                Some(index) => index,
                None => {
                    s.tabs.push((RepoId(s.next_id), repo.clone()));
                    s.next_id += 1;
                    s.tabs.len() - 1
                }
            };
            s.active = index;
            let workdir = path_string(repo.workdir());
            s.settings.recent.retain(|p| *p != workdir);
            s.settings.recent.insert(0, workdir);
            s.settings.recent.truncate(RECENT_LIMIT);
            Ok(info(s.tabs[index].0, &s.tabs[index].1, head))
        })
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
        // A command still running keeps its queue alive until it finishes.
        self.writers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
        Ok(())
    }

    /// Makes tab `id` the active one.
    pub fn activate(&self, id: RepoId) -> Result<()> {
        self.change(|s| {
            s.active = s.index_of(id)?;
            Ok(())
        })
    }

    /// Reopens the tabs saved in the settings. Paths that no longer open are dropped
    /// from the tabs and the recent list. Later calls (a reloaded window) return the
    /// tabs already open.
    pub fn restore(&self) -> Result<SessionState> {
        self.change(|s| {
            let mut dropped = Vec::new();
            if !s.restored {
                let saved_active = s.settings.active_tab;
                s.active = 0;
                for (i, path) in std::mem::take(&mut s.settings.open_tabs)
                    .into_iter()
                    .enumerate()
                {
                    match Repo::open(Path::new(&path)) {
                        Ok(repo) => {
                            // The saved active tab, or the nearest survivor to its left.
                            if i <= saved_active {
                                s.active = s.tabs.len();
                            }
                            s.tabs.push((RepoId(s.next_id), repo));
                            s.next_id += 1;
                        }
                        Err(_) => dropped.push(path),
                    }
                }
            }
            // Read every HEAD now; a repository that cannot be read is dropped too.
            let (mut tabs, mut kept, mut active) = (Vec::new(), Vec::new(), 0);
            for (i, (id, repo)) in s.tabs.iter().enumerate() {
                if kept
                    .iter()
                    .any(|(_, r): &(RepoId, Repo)| r.workdir() == repo.workdir())
                {
                    continue;
                }
                match repo.head() {
                    Ok(head) => {
                        if i <= s.active {
                            active = kept.len();
                        }
                        tabs.push(info(*id, repo, head));
                        kept.push((*id, repo.clone()));
                    }
                    Err(_) => dropped.push(path_string(repo.workdir())),
                }
            }
            s.tabs = kept;
            s.active = active;
            s.settings.recent.retain(|p| !dropped.contains(p));
            Ok(SessionState {
                tabs,
                active: active as u32,
                recent: s.settings.recent.clone(),
                dropped,
            })
        })
    }

    fn lock(&self) -> MutexGuard<'_, Session> {
        // A panic while holding the lock leaves the session usable: every change is
        // applied to a copy and swapped in whole.
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a watcher for each open tab that has none and drops those of closed tabs.
    fn sync_watchers(&self) {
        let Some(start) = self.start_watch.get() else {
            return;
        };
        let mut watchers = lock(&self.watchers);
        let tabs = self.lock().tabs.clone();
        watchers.retain(|id, _| tabs.iter().any(|(tab, _)| tab == id));
        for (id, repo) in tabs {
            if watchers.contains_key(&id) {
                continue;
            }
            match start(id, &repo) {
                Ok(watcher) => {
                    watchers.insert(id, watcher);
                }
                // The tab still works; it only misses changes made outside memegit.
                Err(e) => eprintln!("memegit: {}", e.message),
            }
        }
    }

    /// Applies `f` to a copy of the session, saves the settings it implies, and keeps
    /// the copy only if both succeed.
    fn change<T>(&self, f: impl FnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut session = self.lock();
        let mut next = session.clone();
        let out = f(&mut next)?;
        next.settings.open_tabs = next
            .tabs
            .iter()
            .map(|(_, r)| path_string(r.workdir()))
            .collect();
        next.settings.active_tab = next.active;
        // Saved tabs are reopened only if restoring is the first change.
        next.restored = true;
        if let Some(dir) = &self.config_dir
            && next.settings != session.settings
        {
            settings::save(dir, &next.settings)?;
        }
        *session = next;
        drop(session);
        self.sync_watchers();
        self.sync_graphs();
        Ok(out)
    }
}

impl Session {
    fn index_of(&self, id: RepoId) -> Result<usize> {
        self.tabs
            .iter()
            .position(|(tab, _)| *tab == id)
            .ok_or_else(closed)
    }
}

fn info(id: RepoId, repo: &Repo, head: HeadState) -> RepoInfo {
    RepoInfo {
        id,
        name: repo.name(),
        path: path_string(repo.workdir()),
        head,
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Locks `mutex`, recovering it after a panic elsewhere: what it guards stays consistent.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn closed() -> CoreError {
    CoreError::new(ErrorKind::NotARepo, "That repository is no longer open.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// A temp folder holding a config dir and real repositories made with `git init`.
    struct Fixture {
        root: tempfile::TempDir,
    }

    impl Fixture {
        fn new() -> Self {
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
        fn repo(&self, name: &str) -> PathBuf {
            let dir = self.base().join(name);
            std::fs::create_dir_all(&dir).unwrap();
            let ok = Command::new("git")
                .args(["init", "-q"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success();
            assert!(ok);
            dir
        }
        fn state(&self) -> AppState {
            AppState::new(self.config(), memegit_core::platform::locate_git())
        }
    }

    #[test]
    fn without_settings_neither_reads_nor_writes_the_settings_file() {
        let f = Fixture::new();
        let a = f.repo("a");
        f.state().open(&f.repo("saved")).unwrap();
        let before = std::fs::read(f.config().join("settings.json")).unwrap();

        let state = AppState::without_settings(memegit_core::platform::locate_git());
        state.open(&a).unwrap();
        let s = state.restore().unwrap();
        let names: Vec<_> = s.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a"], "saved tabs are not restored");
        assert!(s.recent.iter().all(|p| !p.ends_with("saved")));
        state.close(s.tabs[0].id).unwrap();

        let after = std::fs::read(f.config().join("settings.json")).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn both_constructors_give_a_working_writer_per_open_repository() {
        let f = Fixture::new();
        let a = f.repo("a");
        for state in [
            f.state(),
            AppState::without_settings(memegit_core::platform::locate_git()),
        ] {
            let id = state.open(&a).unwrap().id;
            assert_eq!(
                state.writer(id).err().map(|e| e.kind),
                Some(ErrorKind::Internal),
                "no writes before start_writes"
            );
            let env: std::collections::HashMap<String, String> = std::env::vars().collect();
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
            let cmd = memegit_core::write::GitCmd::new(["rev-parse", "--git-dir"]);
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
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        let env: std::collections::HashMap<String, String> = std::env::vars().collect();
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
        state.set_watcher(|_, repo| memegit_core::watch::watch(repo, |_| {}));
        assert_eq!(watched(&state), [a], "tabs already open are watched");
        let b = state.open(&f.repo("b")).unwrap().id;
        assert_eq!(watched(&state), [a, b]);
        state.close(a).unwrap();
        assert_eq!(watched(&state), [b]);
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
        state.on_graph_progress(move |id, generation, len| {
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
        let ok = Command::new("git")
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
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
        state.on_graph_progress(move |_, generation, len| {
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

    #[test]
    fn restore_reopens_saved_tabs_and_drops_missing_ones() {
        let f = Fixture::new();
        let (a, b, c) = (f.repo("a"), f.repo("b"), f.repo("c"));
        {
            let state = f.state();
            for p in [&a, &b, &c] {
                state.open(p).unwrap();
            }
        }
        std::fs::remove_dir_all(&c).unwrap();

        let state = f.state();
        let s = state.restore().unwrap();
        let names: Vec<_> = s.tabs.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(
            s.active, 1,
            "active tab was dropped: its left neighbour is active"
        );
        assert_eq!(s.dropped, [c.to_string_lossy()]);
        assert!(!s.recent.contains(&c.to_string_lossy().into_owned()));

        let saved = settings::load(&f.config());
        assert_eq!(saved.open_tabs.len(), 2);
        assert!(!saved.recent.contains(&c.to_string_lossy().into_owned()));

        let again = state.restore().unwrap();
        assert_eq!(again.tabs.len(), 2);
        assert!(again.dropped.is_empty());
    }
}

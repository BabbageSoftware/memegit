//! Change detection: one file system watcher per open repository, turning a stream of
//! file events into a few callbacks that say which views need a refresh.
//!
//! Events are sorted by [`classify`] into working tree, index and references. Events in
//! ignored folders are dropped: a path is ignored if it, or one of its folders, matches
//! the repository's ignore rules (`.gitignore` files, `.git/info/exclude`, `core.excludesFile`),
//! and the answer for each folder is remembered, so a burst inside `node_modules/` costs
//! one lookup per event after the first. The remembered answers are forgotten when an
//! ignore file changes. As in `git status`, a change to a tracked file inside an ignored
//! folder still counts: a dropped path is looked up in the index (read once, again after
//! the index changes).
//!
//! A linked worktree keeps its branches, tags and `packed-refs` in the main repository's
//! git directory (the common directory), so that is watched as well; only `refs/`,
//! `packed-refs` and `config` there count, decided from the first path component, and
//! `info/exclude`, whose rules apply to every worktree.
//!
//! The records of the repository's worktrees (`worktrees/` in the common directory) count
//! as references: a worktree added, removed, locked, or its HEAD moved. The files of
//! another worktree that lies inside this one's working folder are not this one's
//! working tree, and are not reported.
//!
//! A burst of events produces one callback after [`QUIET`] without events, and a
//! continuous storm at most one every [`MAX_WAIT`].

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use notify::Watcher as _;
use serde::Serialize;

use crate::{CoreError, ErrorKind, Repo, Result};

/// Which views a change affects.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum ChangeScope {
    /// Files in the working tree: the status.
    Worktree,
    /// The index: the status.
    Index,
    /// Branches, tags, HEAD, and operations in progress: the graph and the branch list.
    Refs,
}

/// How long the file system must stay quiet before a burst is reported.
pub const QUIET: Duration = Duration::from_millis(100);
/// The longest a continuous storm of events waits to be reported.
pub const MAX_WAIT: Duration = Duration::from_millis(500);

/// Watches one repository until dropped. Dropping it stops the file system stream and
/// the thread that reports changes.
pub struct Watcher {
    /// The file system stream; dropped first on drop, before `Stop` is sent, so the stream
    /// ends before the thread.
    events: Option<notify::RecommendedWatcher>,
    /// Sends `Stop` to the reporting thread on drop.
    stop: mpsc::Sender<Message>,
    /// The reporting thread, joined on drop unless the drop runs on that thread itself
    /// (from a callback).
    thread: Option<JoinHandle<()>>,
}

/// What the reporting thread receives: one message per file system event (access events
/// are dropped first), so the thread does all classifying and the stream's callback only
/// forwards.
enum Message {
    /// Paths that changed; `rescan` when the system lost track and everything may have.
    Changed {
        /// The event's paths, absolute; empty when the stream reported a failure.
        paths: Vec<PathBuf>,
        /// Every scope is reported, whatever `paths` holds.
        rescan: bool,
    },
    /// The watcher or feed was dropped: the thread returns without a last callback.
    Stop,
}

/// Starts watching `repo`'s working tree and git directory. `on_change` receives each
/// coalesced burst's scopes, sorted and without repeats, on the watcher's own thread.
pub fn watch(
    repo: &Repo,
    on_change: impl Fn(Vec<ChangeScope>) + Send + 'static,
) -> Result<Watcher> {
    watch_with_gone(repo, on_change, || {})
}

/// Like [`watch`], and calls `on_gone` once if the working tree or git directory
/// disappears (deleted, renamed or unmounted). After that the watcher reports nothing.
pub fn watch_with_gone(
    repo: &Repo,
    on_change: impl Fn(Vec<ChangeScope>) + Send + 'static,
    on_gone: impl FnOnce() + Send + 'static,
) -> Result<Watcher> {
    let (tx, rx) = mpsc::channel();
    let events_tx = tx.clone();
    let mut events = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let message = match event {
            Ok(event) if event.kind.is_access() => return,
            Ok(event) => Message::Changed {
                rescan: event.need_rescan(),
                paths: event.paths,
            },
            // The stream failed; the thread checks whether the folder is still there.
            Err(_) => Message::Changed {
                paths: Vec::new(),
                rescan: false,
            },
        };
        let _ = events_tx.send(message);
    })
    .map_err(|e| watch_error(repo.workdir(), e))?;
    let common = common_dir(repo)?;
    // The working tree, then each git directory not already inside a watched folder:
    // the common directory first, which holds a linked worktree's git directory.
    let mut roots = vec![repo.workdir().to_path_buf()];
    for dir in common.iter().map(PathBuf::as_path).chain([repo.git_dir()]) {
        if !roots.iter().any(|root| dir.starts_with(root)) {
            roots.push(dir.to_path_buf());
        }
    }
    for root in &roots {
        events
            .watch(root, notify::RecursiveMode::Recursive)
            .map_err(|e| watch_error(root, e))?;
    }
    let thread = spawn_report(repo, common, rx, on_change, on_gone)?;
    Ok(Watcher {
        events: Some(events),
        stop: tx,
        thread: Some(thread),
    })
}

/// Starts the thread that turns `rx`'s messages into callbacks for `repo`.
fn spawn_report(
    repo: &Repo,
    common: Option<PathBuf>,
    rx: mpsc::Receiver<Message>,
    on_change: impl Fn(Vec<ChangeScope>) + Send + 'static,
    on_gone: impl FnOnce() + Send + 'static,
) -> Result<JoinHandle<()>> {
    let repo = repo.clone();
    std::thread::Builder::new()
        .name("memegit-watch".into())
        .spawn(move || report(&repo, common.as_deref(), &rx, on_change, on_gone))
        .map_err(|e| watch_error(Path::new(""), e))
}

/// Tests and benches: the watcher's reporting thread on `repo` with no file system
/// stream; [`Feed::send`] hands it events as the stream would. `on_change` is called as
/// [`watch`] calls it, on the reporting thread (where [`excluded_calls`] counts).
#[cfg(any(test, feature = "test-support"))]
pub fn feed(repo: &Repo, on_change: impl Fn(Vec<ChangeScope>) + Send + 'static) -> Result<Feed> {
    let (tx, rx) = mpsc::channel();
    let thread = spawn_report(repo, common_dir(repo)?, rx, on_change, || {})?;
    Ok(Feed {
        tx,
        thread: Some(thread),
    })
}

/// Tests and benches: see [`feed`]. Dropping it stops the thread.
#[cfg(any(test, feature = "test-support"))]
pub struct Feed {
    /// Where `Feed::send` puts its events, as the file system stream would.
    tx: mpsc::Sender<Message>,
    /// The reporting thread, joined on drop.
    thread: Option<JoinHandle<()>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Feed {
    /// One event naming `paths`; `rescan` when the system lost track.
    pub fn send(&self, paths: Vec<PathBuf>, rescan: bool) {
        let _ = self.tx.send(Message::Changed { paths, rescan });
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for Feed {
    fn drop(&mut self) {
        let _ = self.tx.send(Message::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// How many ignore matches ([`Ignores::excluded`]) this thread made.
    static EXCLUDED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Tests and benches: how many ignore matches the calling reporting thread has made;
/// call it from `on_change`.
#[cfg(any(test, feature = "test-support"))]
pub fn excluded_calls() -> u64 {
    EXCLUDED.with(std::cell::Cell::get)
}

impl Drop for Watcher {
    fn drop(&mut self) {
        // Stop the stream first so no more events arrive, then the thread.
        self.events.take();
        let _ = self.stop.send(Message::Stop);
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != std::thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

/// The watcher's thread: coalesces events into callbacks until stopped or gone. Blocks
/// without waking while nothing happens.
fn report(
    repo: &Repo,
    common: Option<&Path>,
    rx: &mpsc::Receiver<Message>,
    on_change: impl Fn(Vec<ChangeScope>),
    on_gone: impl FnOnce(),
) {
    // Kept while watching. Ignore rules come from files only, so it never maps a pack.
    let gix = repo.gix_for_read().ok();
    let mut ignores = Ignores::new(gix.as_ref());
    let mut tracked = Tracked::new(gix.as_ref());
    let mut nested = nested_worktrees(gix.as_ref(), repo);
    let mut pending: Vec<ChangeScope> = Vec::new();
    // `pending` holds `Worktree`: the burst's callback no longer depends on whether
    // another working-tree path is ignored, so that is not looked up.
    let mut worktree_pending = false;
    // When the current burst started and when its last event arrived.
    let mut burst: Option<(Instant, Instant)> = None;
    loop {
        let message = match burst {
            None => rx.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some((first, last)) => {
                let due = (last + QUIET).min(first + MAX_WAIT);
                rx.recv_timeout(due.saturating_duration_since(Instant::now()))
            }
        };
        match message {
            Ok(Message::Changed { paths, rescan }) => {
                if rescan {
                    pending.extend([ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs]);
                    worktree_pending = true;
                }
                for path in &paths {
                    let scope = classify(repo.git_dir(), repo.workdir(), path)
                        .or_else(|| common.and_then(|common| classify_common(common, path)));
                    // A worktree was added or removed: one may now sit inside this one.
                    if scope == Some(ChangeScope::Refs) && is_worktree_record(repo, common, path) {
                        nested = nested_worktrees(gix.as_ref(), repo);
                    }
                    if scope == Some(ChangeScope::Index) {
                        tracked.forget();
                    }
                    let ignore_file = path.file_name().is_some_and(|n| n == ".gitignore")
                        || path.ends_with("info/exclude");
                    if worktree_pending && scope == Some(ChangeScope::Worktree) {
                        // Not looked up, so any ignore file is forgotten: too much at
                        // worst, never too little.
                        if ignore_file {
                            ignores.forget();
                        }
                        continue;
                    }
                    let scope = match scope {
                        Some(ChangeScope::Worktree)
                            if nested.iter().any(|folder| path.starts_with(folder))
                                || (ignores.is_ignored(repo.workdir(), path)
                                    && !tracked.holds(repo.workdir(), path)) =>
                        {
                            None
                        }
                        scope => scope,
                    };
                    // An ignore file that matters changed (one inside an ignored folder,
                    // such as a package's, does not).
                    if scope.is_some() && ignore_file {
                        ignores.forget();
                    }
                    worktree_pending |= scope == Some(ChangeScope::Worktree);
                    pending.extend(scope);
                }
                // Any event, even an ignored one, may mean the folder went away: look soon.
                let now = Instant::now();
                burst = Some(burst.map_or((now, now), |(first, _)| (first, now)));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                burst = None;
                if !repo.workdir().is_dir() || !repo.git_dir().is_dir() {
                    on_gone();
                    return;
                }
                if !pending.is_empty() {
                    pending.sort();
                    pending.dedup();
                    worktree_pending = false;
                    on_change(std::mem::take(&mut pending));
                }
            }
            Ok(Message::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Whether `path` is in the common git directory's `worktrees` folder.
fn is_worktree_record(repo: &Repo, common: Option<&Path>, path: &Path) -> bool {
    let common = common.unwrap_or(repo.git_dir());
    path.strip_prefix(common)
        .is_ok_and(|rel| rel.starts_with("worktrees"))
}

/// Sorts a changed path into the view it affects; `None` for paths that affect none
/// (objects, lock files, logs, hooks, other repositories' `.git`) or lie outside the
/// repository. Pure: looks only at the paths.
pub fn classify(git_dir: &Path, workdir: &Path, changed: &Path) -> Option<ChangeScope> {
    if let Ok(rel) = changed.strip_prefix(git_dir) {
        return classify_git(rel);
    }
    let rel = changed.strip_prefix(workdir).ok()?;
    // A nested repository's or submodule's own git data.
    if rel
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
    {
        return None;
    }
    Some(ChangeScope::Worktree)
}

/// The common git directory when it differs from the repository's own (a linked
/// worktree), canonical.
fn common_dir(repo: &Repo) -> Result<Option<PathBuf>> {
    let common = repo.gix_for_read()?.common_dir().to_path_buf();
    let common = common.canonicalize().unwrap_or(common);
    Ok((common != repo.git_dir()).then_some(common))
}

/// A path in the common directory of a linked worktree: only shared references count.
/// Everything else there (objects, other worktrees, logs) is decided by the first path
/// component alone.
fn classify_common(common: &Path, changed: &Path) -> Option<ChangeScope> {
    let rel = changed.strip_prefix(common).ok()?;
    if rel.extension().is_some_and(|e| e == "lock") {
        return None;
    }
    let mut parts = rel.components();
    let first = parts.next()?.as_os_str();
    if first == "worktrees" {
        return worktree_record(rel);
    }
    // Its ignore rules apply to every worktree.
    if rel == Path::new("info/exclude") {
        return Some(ChangeScope::Worktree);
    }
    let only = parts.next().is_none();
    (first == "refs" || only && (first == "packed-refs" || first == "config"))
        .then_some(ChangeScope::Refs)
}

/// `rel` (relative to the common git directory) starts with `worktrees`: the list of
/// worktrees (a record added or removed) and each one's `HEAD`, `locked` and `gitdir` are
/// the references read's business; another worktree's index and logs are not.
fn worktree_record(rel: &Path) -> Option<ChangeScope> {
    if rel.extension().is_some_and(|e| e == "lock") {
        return None;
    }
    let parts: Vec<_> = rel.components().map(Component::as_os_str).collect();
    match parts.as_slice() {
        [_] | [_, _] => Some(ChangeScope::Refs),
        [_, _, file] if *file == "HEAD" || *file == "locked" || *file == "gitdir" => {
            Some(ChangeScope::Refs)
        }
        _ => None,
    }
}

/// The folders of the repository's other worktrees that lie inside `repo`'s working
/// folder (made outside the app): their files are not this tab's working tree.
fn nested_worktrees(gix: Option<&gix::Repository>, repo: &Repo) -> Vec<PathBuf> {
    let Some(gix) = gix else { return Vec::new() };
    crate::read::worktrees::list(gix)
        .into_iter()
        .filter(|w| !w.is_current)
        .map(|w| PathBuf::from(w.path))
        .filter(|folder| folder.starts_with(repo.workdir()) && folder != repo.workdir())
        .collect()
}

/// `rel` is relative to the git directory.
fn classify_git(rel: &Path) -> Option<ChangeScope> {
    // A lock file is renamed onto its target when the write completes; that rename is
    // the event that matters.
    if rel.extension().is_some_and(|e| e == "lock") {
        return None;
    }
    let mut parts = rel.components().filter_map(|c| match c {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });
    let first = parts.next()?;
    let only = parts.next().is_none();
    match first {
        "index" if only => Some(ChangeScope::Index),
        // Rewritten by every fetch, even one that brought nothing (a background fetch
        // every minute); nothing memegit shows reads it, and a fetch that changed a
        // reference changes `refs/` or `packed-refs` too.
        "FETCH_HEAD" if only => None,
        // HEAD, ORIG_HEAD, MERGE_HEAD, CHERRY_PICK_HEAD, REVERT_HEAD.
        name if only && name.ends_with("HEAD") => Some(ChangeScope::Refs),
        "packed-refs" | "config" if only => Some(ChangeScope::Refs),
        "refs" | "rebase-merge" | "rebase-apply" | "sequencer" => Some(ChangeScope::Refs),
        "worktrees" => worktree_record(rel),
        "info" if rel.ends_with("info/exclude") => Some(ChangeScope::Worktree),
        _ => None,
    }
}

/// Answers "is this working tree path ignored?" with the repository's ignore rules,
/// remembering the answer for each folder.
struct Ignores<'repo> {
    /// `None` when the repository could not be opened: then nothing counts as ignored.
    gix: Option<&'repo gix::Repository>,
    /// Ignore rules as of the last [`Ignores::forget`]; `None` until first needed, or
    /// when they could not be read (then nothing counts as ignored).
    stack: Option<gix::AttributeStack<'repo>>,
    /// Each folder looked up (relative to the working tree) and whether it is ignored;
    /// files are never kept here. Cleared by `Ignores::forget`, and grows with the folders
    /// events name until then.
    folders: HashMap<PathBuf, bool>,
}

impl<'repo> Ignores<'repo> {
    /// Nothing read yet: the rules are read on the first lookup.
    fn new(gix: Option<&'repo gix::Repository>) -> Self {
        Self {
            gix,
            stack: None,
            folders: HashMap::new(),
        }
    }

    /// Drops what is remembered, after an ignore file changed.
    fn forget(&mut self) {
        self.stack = None;
        self.folders.clear();
    }

    /// Whether `path` (absolute) or one of its folders matches the ignore rules. Folders
    /// are looked up from the top and remembered, so a burst inside one ignored folder
    /// costs one map lookup per event after the first; the file itself is not remembered.
    /// False for a path outside `workdir`.
    fn is_ignored(&mut self, workdir: &Path, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(workdir) else {
            return false;
        };
        let mut folder = PathBuf::new();
        let mut parts = rel.components().peekable();
        while let Some(part) = parts.next() {
            folder.push(part);
            let leaf = parts.peek().is_none();
            if leaf {
                // Not remembered: a file is usually seen once per burst.
                return self.excluded(&folder, path.is_dir());
            }
            if let Some(&ignored) = self.folders.get(&folder) {
                if ignored {
                    return true;
                }
                continue;
            }
            let ignored = self.excluded(&folder, true);
            self.folders.insert(folder.clone(), ignored);
            if ignored {
                return true;
            }
        }
        false
    }

    /// One match of `rel` against the ignore rules, reading the rules first when they are
    /// not held. The only place a match is made, and counted for tests.
    fn excluded(&mut self, rel: &Path, is_dir: bool) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        EXCLUDED.with(|n| n.set(n.get() + 1));
        if let (None, Some(gix)) = (&self.stack, self.gix) {
            // Ignore rules only: no index is needed to tell whether a path is ignored.
            let empty = gix::index::State::new(gix.object_hash());
            self.stack = gix
                .excludes(
                    &empty,
                    None,
                    gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
                )
                .ok();
        }
        let Some(stack) = self.stack.as_mut() else {
            return false;
        };
        let mode = is_dir.then_some(gix::index::entry::Mode::DIR);
        stack
            .at_path(rel, mode)
            .is_ok_and(|platform| platform.is_excluded())
    }
}

/// Answers "does the index track this working tree path, or a file inside it?" for a path
/// the ignore rules drop: Git still shows a change to a tracked file there. The index is
/// read on the first question and kept until [`Tracked::forget`].
struct Tracked<'repo> {
    /// `None` when the repository could not be opened: then nothing counts as tracked.
    gix: Option<&'repo gix::Repository>,
    /// The index as read on the first question since the last `Tracked::forget`; `None`
    /// before that, or when it could not be read (then nothing counts as tracked).
    index: Option<gix::worktree::Index>,
}

impl<'repo> Tracked<'repo> {
    /// Nothing read yet: the index is read on the first question.
    fn new(gix: Option<&'repo gix::Repository>) -> Self {
        Self { gix, index: None }
    }

    /// Drops the index read, after the index changed.
    fn forget(&mut self) {
        self.index = None;
    }

    /// Whether the index holds `path` (absolute) as a file, or holds a file inside it as a
    /// folder. False for a path outside `workdir`, the working tree itself, or a path that
    /// is not UTF-8.
    fn holds(&mut self, workdir: &Path, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(workdir) else {
            return false;
        };
        let Some(rel) = rel.to_str().filter(|r| !r.is_empty()) else {
            return false;
        };
        if self.index.is_none() {
            self.index = self.gix.and_then(|gix| gix.index_or_empty().ok());
        }
        let Some(index) = &self.index else {
            return false;
        };
        use gix::bstr::ByteSlice;
        index.entry_by_path(rel.as_bytes().as_bstr()).is_some()
            || index
                .prefixed_entries_range(format!("{rel}/").as_bytes().as_bstr())
                .is_some_and(|range| !range.is_empty())
    }
}

/// An `Io` error saying `path` could not be watched, with the reason as its detail.
fn watch_error(path: &Path, e: impl std::fmt::Display) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not watch {} for changes.", path.display()),
        detail: Some(e.to_string()),
        log_entry: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CORE-1: once a burst holds a working-tree change, the rest of its working-tree
    /// paths are not matched against the ignore rules; the callback is the same.
    #[test]
    fn a_burst_matches_one_worktree_path_against_the_ignore_rules() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("HOME", &dir)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::write(dir.join(".gitignore"), "*.log\n").unwrap();
        let repo = Repo::open_isolated(&dir).unwrap();
        let (tx, rx) = mpsc::channel();
        let feed = feed(&repo, move |scopes| {
            let _ = tx.send((scopes, excluded_calls()));
        })
        .unwrap();
        let paths = (0..1_000).map(|i| dir.join(format!("f{i}.txt"))).collect();
        feed.send(paths, false);
        let (scopes, matches) = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(scopes, [ChangeScope::Worktree]);
        assert_eq!(matches, 1);
    }
}

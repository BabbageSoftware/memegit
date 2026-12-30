//! Auto fetch: one timer for the app that fetches the active tab's repository in the
//! background every `auto_fetch_seconds` (0: off), invisible until it has something to
//! say. The interface does not run it; it only says whether the window is visible.
//!
//! - Only the active tab's repository is fetched. A tab's interval is measured from its
//!   last fetch: `FETCH_HEAD`'s modification time the first time the timer sees the tab
//!   (one `stat`, no Git process), then the timer's own. A tab made active whose last
//!   fetch is older than the interval (or that was never fetched) is fetched at once.
//! - Nothing runs until the window is first shown ([`AutoFetch::set_visible`]), so the
//!   launch never waits for a fetch. Paused while the window is hidden; when it is shown
//!   again and a fetch is overdue, one runs at once.
//! - A fetch still running when its tab stops being the active tab, or when the window is
//!   hidden, is stopped; that is no failure. The core stops one that prints nothing for
//!   [`memegit_core::write::background_fetch::SILENCE_LIMIT`] or runs past
//!   [`memegit_core::write::background_fetch::LIMIT`], which is a failure.
//! - A fetch by hand (Fetch, Fetch all, Pull, Push) restarts the interval
//!   ([`AutoFetch::by_hand`]); one that succeeded (a push that reached the remote too)
//!   ends a failure streak. So does every background fetch, whatever its end; one
//!   skipped because a write held the turn, or stopped by a tab switch or a hidden window,
//!   is tried again after [`BUSY_RETRY`] (once its tab is active and the window shown).
//! - A new interval takes effect at once ([`AutoFetch::set_seconds`]); turned on from 0,
//!   a tab whose last fetch is older than the interval is fetched at once.
//! - A fetch that brought something in updates the window as a fetch by hand does
//!   (`Host::changed`); one that brought nothing does nothing. In the app the update
//!   is sent from here only when no file watcher runs for the tab (`refresh_after_fetch`);
//!   otherwise the watcher sees the fetch's reference writes and reports them.
//! - Failures: the first of a streak is reported ([`Host::failed`]) and the status says
//!   failing; the rest of the streak is quiet, each one's log line replacing the last,
//!   except a failure that carries an access finding (a GitHub remote the sign-in cannot
//!   reach, see `crate::access`): the app tells each finding once per remote.
//!   The status names the streak's current line, so the notification's link opens it.
//!   The first success clears the status, and so does finding no remote left.
//! - A tab closed or gone while its fetch runs has the fetch cancelled, and nothing is
//!   reported for it.
//!
//! The fetch itself is [`RepoWriter::background_fetch`](memegit_core::write::RepoWriter):
//! no step, no prompt, and it gives way to any write. The app passes it no progress
//! callback, so it sends no `OpProgress`; what reaches the interface is
//! `FetchStatusChanged`, `AutoFetchFailed`, the operation log lines the fetch writes
//! (`OpLogAdded`) and, without a watcher, `RepoChanged`.

use std::collections::HashMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use memegit_core::CoreError;
use memegit_core::write::CancelToken;
use memegit_core::write::background_fetch::BackgroundFetch;
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;
use tokio::sync::Notify;
use tokio::time::{Duration, Instant};

use crate::state::{AppState, RepoId};

/// How soon a background fetch skipped because a write held or waited for the turn is
/// tried again.
pub const BUSY_RETRY: Duration = Duration::from_secs(10);

/// A background fetch on its way.
pub type FetchFuture = Pin<Box<dyn Future<Output = BackgroundFetch> + Send>>;

/// What the timer needs from the app: [`AppHost`] in the app, a stand-in in tests.
pub trait Host: Send + Sync + 'static {
    /// The active tab, when it is an open repository.
    fn active(&self) -> Option<RepoId>;
    /// Whether tab `id` is open, and its folder there.
    fn is_open(&self, id: RepoId) -> bool;
    /// How long ago `id` was last fetched, by anyone; `None` when never (or unknown).
    fn since_fetched(&self, id: RepoId) -> Option<Duration>;
    /// A background fetch of `id`, replacing log line `replaces`; `cancel` stops it.
    fn fetch(&self, id: RepoId, replaces: Option<u64>, cancel: CancelToken) -> FetchFuture;
    /// `id`'s references changed: the window updates as after a fetch by hand.
    fn changed(&self, id: RepoId);
    /// `id`'s fetch status changed.
    fn status(&self, id: RepoId, status: FetchStatus);
    /// The first failure of a streak for `id`, or a later one that carries an access
    /// finding (`CoreError::access`), which the host tells only once per finding and
    /// remote (`crate::access::Access::tell`).
    fn failed(&self, id: RepoId, error: CoreError);
}

/// What the interface shows of a repository's fetches.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FetchStatus {
    /// The last background fetch failed (and so did every one since the first failure).
    pub failing: bool,
    /// When the last fetch that succeeded ended, by hand or automatically: milliseconds
    /// since the Unix epoch. A plain TypeScript `number`: never near 2^53.
    #[specta(type = Option<i32>)]
    pub last_fetched_ms: Option<i64>,
    /// While failing: the operation log line of the streak's last failure, which the
    /// streak's notification opens.
    #[specta(type = Option<u32>)]
    pub log_entry: Option<u64>,
}

/// A fetch or push by hand, as the timer counts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByHand {
    /// It failed: the interval restarts, the streak goes on.
    Failed,
    /// A push that reached the remote: the streak ends.
    Pushed,
    /// A fetch (Fetch, Fetch all, Pull) that succeeded: the streak ends, and this is the
    /// last fetch.
    Fetched,
}

impl ByHand {
    /// A fetch by hand that succeeded (`ok`) or failed.
    pub fn fetch(ok: bool) -> ByHand {
        if ok { ByHand::Fetched } else { ByHand::Failed }
    }

    /// A push by hand that reached the remote (`ok`) or failed.
    pub fn push(ok: bool) -> ByHand {
        if ok { ByHand::Pushed } else { ByHand::Failed }
    }
}

/// One repository's fetch status as the timer keeps it.
/// Its `status.log_entry` is the log line of the streak's last failure, which the next
/// one replaces.
#[derive(Clone, Copy, Default)]
struct Streak {
    /// The repository's fetch status, as `AutoFetch::status` answers it.
    status: FetchStatus,
}

/// The timer's state, behind one lock that is never held across an `await` or a call
/// to the `Host`.
#[derive(Default)]
struct Inner {
    /// The interval in seconds; 0 turns the timer off.
    seconds: u32,
    /// Whether the window is shown; false until the interface first says it is.
    visible: bool,
    /// When each tab's interval started.
    started: HashMap<RepoId, Instant>,
    /// Each tab's fetch status; dropped once the timer finds the tab no longer open.
    streaks: HashMap<RepoId, Streak>,
}

/// What the timer does next.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Nothing until woken: off, hidden, or no active repository.
    Idle,
    /// Wait until then, or until woken.
    At(Instant),
    /// Fetch this repository now.
    Now(RepoId),
}

/// The app's one auto fetch timer.
pub struct AutoFetch {
    /// The interval, visibility, interval starts and streaks.
    inner: Mutex<Inner>,
    /// Woken by `poke` (and so by every setter and `by_hand`): the running loop looks
    /// again, and a fetch in flight checks whether it should stop.
    wake: Notify,
}

impl AutoFetch {
    /// A timer fetching every `seconds` (0: off), idle until the window says it is shown.
    pub fn new(seconds: u32) -> Self {
        AutoFetch {
            inner: Mutex::new(Inner {
                seconds,
                visible: false,
                ..Inner::default()
            }),
            wake: Notify::new(),
        }
    }

    /// A new interval, in effect at once: a tab whose last fetch is older is fetched now.
    pub fn set_seconds(&self, seconds: u32) {
        self.lock().seconds = seconds;
        self.poke();
    }

    /// The window was shown or hidden (or minimised).
    pub fn set_visible(&self, visible: bool) {
        self.lock().visible = visible;
        self.poke();
    }

    /// Something the timer depends on changed (the active tab, a tab closed or gone):
    /// it looks again.
    pub fn poke(&self) {
        self.wake.notify_one();
    }

    /// Repository `id` was fetched by hand, or pushed to: its interval starts again. A
    /// success ends a failure streak; a fetch that succeeded is now its last fetch.
    /// Returns the status to tell the interface when it changed.
    pub fn by_hand(&self, id: RepoId, by_hand: ByHand) -> Option<FetchStatus> {
        let status = {
            let mut inner = self.lock();
            inner.started.insert(id, Instant::now());
            let streak = inner.streaks.entry(id).or_default();
            let was_failing = streak.status.failing;
            if by_hand != ByHand::Failed {
                streak.status.failing = false;
                streak.status.log_entry = None;
            }
            if by_hand == ByHand::Fetched {
                streak.status.last_fetched_ms = Some(epoch_ms());
            }
            (by_hand == ByHand::Fetched || (by_hand == ByHand::Pushed && was_failing))
                .then_some(streak.status)
        };
        self.poke();
        status
    }

    /// Repository `id`'s fetch status now.
    pub fn status(&self, id: RepoId) -> FetchStatus {
        self.lock()
            .streaks
            .get(&id)
            .map(|s| s.status)
            .unwrap_or_default()
    }

    /// Runs the timer for as long as the app runs.
    pub async fn run<H: Host>(self: Arc<Self>, host: Arc<H>) {
        loop {
            self.forget_closed(&*host);
            let active = host.active();
            // A tab the timer has not seen yet: its last fetch, asked with no lock held.
            let seed = active
                .filter(|id| !self.lock().started.contains_key(id))
                .map(|id| host.since_fetched(id));
            match self.next(active, seed, Instant::now()) {
                Next::Idle => self.wake.notified().await,
                Next::At(due) => {
                    tokio::select! {
                        _ = tokio::time::sleep_until(due) => {}
                        _ = self.wake.notified() => {}
                    }
                }
                Next::Now(id) => self.fetch(&*host, id).await,
            }
        }
    }

    /// `seed`: for a tab not seen yet, how long ago it was last fetched (`Some(None)`:
    /// never), which is when its interval started.
    fn next(&self, active: Option<RepoId>, seed: Option<Option<Duration>>, now: Instant) -> Next {
        let mut inner = self.lock();
        let (Some(id), true, seconds @ 1..) = (active, inner.visible, inner.seconds) else {
            return Next::Idle;
        };
        let interval = Duration::from_secs(seconds.into());
        let start = match (inner.started.get(&id), seed) {
            (Some(start), _) => *start,
            (None, Some(Some(age))) if age < interval => now.checked_sub(age).unwrap_or(now),
            // Never fetched, or not since the interval: at once.
            (None, Some(_)) => return Next::Now(id),
            // Not asked (it was seen a moment ago): the interval starts now.
            (None, None) => now,
        };
        let due = *inner.started.entry(id).or_insert(start) + interval;
        if due <= now {
            Next::Now(id)
        } else {
            Next::At(due)
        }
    }

    /// One background fetch of `id`, and what follows from it.
    async fn fetch(&self, host: &impl Host, id: RepoId) {
        let replaces = self
            .lock()
            .streaks
            .get(&id)
            .and_then(|s| s.status.log_entry);
        let cancel = CancelToken::new();
        let mut fetch = host.fetch(id, replaces, cancel.clone());
        let outcome = loop {
            tokio::select! {
                outcome = &mut fetch => break outcome,
                // Woken while it runs: its tab may have closed or be in the background, or
                // the window hidden. Stopped then, which is no failure.
                _ = self.wake.notified() => {
                    if !host.is_open(id) || host.active() != Some(id) || !self.lock().visible {
                        cancel.cancel();
                    }
                }
            }
        };
        if !host.is_open(id) {
            let mut inner = self.lock();
            inner.started.remove(&id);
            inner.streaks.remove(&id);
            return;
        }
        let now = Instant::now();
        let report = {
            let mut inner = self.lock();
            let seconds = Duration::from_secs(inner.seconds.into());
            // Skipped, or stopped by a tab switch or a hidden window: tried again soon
            // (once the tab is active and the window shown), not an interval later.
            let start = match outcome {
                BackgroundFetch::Busy | BackgroundFetch::Cancelled if seconds > BUSY_RETRY => {
                    now.checked_sub(seconds - BUSY_RETRY).unwrap_or(now)
                }
                _ => now,
            };
            inner.started.insert(id, start);
            let streak = inner.streaks.entry(id).or_default();
            match outcome {
                BackgroundFetch::Changed { .. } | BackgroundFetch::Unchanged => {
                    streak.status = FetchStatus {
                        failing: false,
                        last_fetched_ms: Some(epoch_ms()),
                        log_entry: None,
                    };
                    Report::Fetched {
                        changed: matches!(outcome, BackgroundFetch::Changed { .. }),
                        status: streak.status,
                    }
                }
                BackgroundFetch::Failed(error) => {
                    // The first of a streak is told; so is a later one that carries an
                    // access finding, which the host tells once per finding and remote.
                    let first = !streak.status.failing || error.access.is_some();
                    streak.status.failing = true;
                    streak.status.log_entry = error.log_entry;
                    Report::Failure {
                        first: first.then_some(error),
                        status: streak.status,
                    }
                }
                // No remote left: nothing can be failing any more.
                BackgroundFetch::NoRemote if streak.status.failing => {
                    streak.status.failing = false;
                    streak.status.log_entry = None;
                    Report::Status(streak.status)
                }
                BackgroundFetch::Busy | BackgroundFetch::NoRemote | BackgroundFetch::Cancelled => {
                    Report::Nothing
                }
            }
        };
        match report {
            Report::Fetched { changed, status } => {
                if changed {
                    host.changed(id);
                }
                host.status(id, status);
            }
            Report::Failure { first, status } => {
                if let Some(error) = first {
                    host.failed(id, error);
                }
                host.status(id, status);
            }
            Report::Status(status) => host.status(id, status),
            Report::Nothing => {}
        }
    }

    /// Drops what is kept for tabs no longer open. The ids are checked with no lock of
    /// the timer held.
    fn forget_closed(&self, host: &impl Host) {
        let ids: Vec<RepoId> = self.lock().started.keys().copied().collect();
        let closed: Vec<RepoId> = ids.into_iter().filter(|id| !host.is_open(*id)).collect();
        if closed.is_empty() {
            return;
        }
        let mut inner = self.lock();
        for id in closed {
            inner.started.remove(&id);
            inner.streaks.remove(&id);
        }
    }

    /// The timer's state; a lock poisoned by a panic is taken over, not passed on.
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What one background fetch has to tell, worked out under the lock and told after it.
enum Report {
    /// Nothing is told: a fetch skipped, stopped, or with no remote while not failing.
    Nothing,
    /// The status changed, and nothing else is told.
    Status(FetchStatus),
    /// The fetch succeeded: the status is told, and the change when there was one.
    Fetched {
        /// Whether the fetch changed a reference.
        changed: bool,
        /// The new status: not failing, fetched just now.
        status: FetchStatus,
    },
    /// A failure: `first` holds the error of a streak's first one, which is notified.
    Failure {
        /// The error, for the first failure of a streak only.
        first: Option<CoreError>,
        /// The status: failing, naming this failure's log line when it has one.
        status: FetchStatus,
    },
}

/// When the repository whose Git directory is `git_dir` was last fetched, by anyone:
/// `FETCH_HEAD`'s modification time (Git rewrites it on every fetch). One `stat`, no Git
/// process. `None` when it was never fetched.
pub fn fetch_head_modified(git_dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(git_dir.join("FETCH_HEAD"))
        .and_then(|m| m.modified())
        .ok()
}

/// `at` in milliseconds since the Unix epoch.
pub fn epoch_ms_of(at: SystemTime) -> Option<i64> {
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

/// Now, in milliseconds since the Unix epoch; 0 when the clock is before the epoch.
fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Repository `id`'s fetch status changed: re-show the Fetch button's tip and the status
/// bar's words.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug, PartialEq)]
pub struct FetchStatusChanged {
    /// The tab whose repository's status changed.
    pub id: RepoId,
    /// The status as it is now.
    pub status: FetchStatus,
    /// The change comes from a fetch or push the person started (true), or from the
    /// automatic fetch (false).
    pub by_hand: bool,
}

impl FetchStatusChanged {
    /// The status after a fetch or push the person started.
    pub fn after_hand(id: RepoId, status: FetchStatus) -> Self {
        FetchStatusChanged {
            id,
            status,
            by_hand: true,
        }
    }

    /// The status after the automatic fetch.
    pub fn after_auto(id: RepoId, status: FetchStatus) -> Self {
        FetchStatusChanged {
            id,
            status,
            by_hand: false,
        }
    }
}

/// A background fetch of repository `id` failed after one that succeeded (or after none):
/// notify once, with `error` (`Auto fetch failed for REPOSITORY`, Git's output, its log
/// line). Later failures in the same streak send nothing.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct AutoFetchFailed {
    /// The tab whose repository's fetch failed.
    pub id: RepoId,
    /// The fetch's error with its message replaced by `Auto fetch failed for NAME`, the
    /// repository's name; the detail and log line are the core's.
    pub error: CoreError,
}

/// Tells the timer of repository `id` fetched by hand or pushed to, and the interface of
/// its new status.
pub fn by_hand(app: &AppHandle, id: RepoId, by_hand: ByHand) {
    let Some(timer) = app.try_state::<Arc<AutoFetch>>() else {
        return;
    };
    if let Some(status) = timer.by_hand(id, by_hand)
        && let Err(e) = FetchStatusChanged::after_hand(id, status).emit(app)
    {
        eprintln!("memegit: could not send FetchStatusChanged: {e}");
    }
}

/// A background fetch with `writer`. Without one (the tab closed or gone, or no Git found)
/// nothing can run, now or in 10 s: it counts as a repository with nothing to fetch, which
/// waits the whole interval, not as a fetch stopped part-way, which is tried again soon.
fn fetch_with(
    writer: Option<Arc<memegit_core::write::RepoWriter>>,
    replaces: Option<u64>,
    cancel: CancelToken,
) -> FetchFuture {
    Box::pin(async move {
        match writer {
            Some(writer) => writer.background_fetch(replaces, &cancel).await,
            None => BackgroundFetch::NoRemote,
        }
    })
}

/// Whether a background fetch that changed tab `id`'s references sends the change
/// itself: only when no file watcher runs for the tab. Otherwise the watcher reports the
/// same change (the fetch writes `refs/` and `packed-refs`), and a second report would
/// read the references and replace the graph twice.
fn refresh_after_fetch(state: &AppState, id: RepoId) -> bool {
    !state.is_watched(id)
}

/// The body of [`AppHost::changed`]: `send` (the references refresh) runs only when no
/// watcher reports the change for tab `id` ([`refresh_after_fetch`]).
fn report_fetch_change(state: Option<&AppState>, id: RepoId, send: impl FnOnce()) {
    if state.is_some_and(|state| refresh_after_fetch(state, id)) {
        send();
    }
}

/// The app as the timer's [`Host`].
pub struct AppHost(pub AppHandle);

impl Host for AppHost {
    fn active(&self) -> Option<RepoId> {
        self.0.try_state::<AppState>()?.active_repo()
    }

    fn is_open(&self, id: RepoId) -> bool {
        self.0
            .try_state::<AppState>()
            .is_some_and(|state| state.repo(id).is_ok())
    }

    fn since_fetched(&self, id: RepoId) -> Option<Duration> {
        let repo = self.0.try_state::<AppState>()?.repo(id).ok()?;
        let at = fetch_head_modified(repo.git_dir())?;
        // A time in the future (a clock moved back): just now.
        Some(SystemTime::now().duration_since(at).unwrap_or_default())
    }

    fn fetch(&self, id: RepoId, replaces: Option<u64>, cancel: CancelToken) -> FetchFuture {
        let writer = self
            .0
            .try_state::<AppState>()
            .and_then(|state| state.writer(id).ok());
        let app = self.0.clone();
        Box::pin(async move {
            let outcome = fetch_with(writer.clone(), replaces, cancel.clone()).await;
            // The runs' remotes: a success clears its access mark; a failure on a GitHub
            // remote may find why (see `crate::access`), within the check's limit and
            // stopped by the fetch's own cancel.
            match writer {
                Some(writer) => {
                    crate::access::settle_background(&app, id, &writer, &cancel, outcome).await
                }
                None => outcome,
            }
        })
    }

    fn changed(&self, id: RepoId) {
        let state = self.0.try_state::<AppState>();
        report_fetch_change(state.as_deref(), id, || {
            crate::events::repo_changed(&self.0, id, vec![memegit_core::watch::ChangeScope::Refs]);
        });
    }

    fn status(&self, id: RepoId, status: FetchStatus) {
        if let Err(e) = FetchStatusChanged::after_auto(id, status).emit(&self.0) {
            eprintln!("memegit: could not send FetchStatusChanged: {e}");
        }
    }

    fn failed(&self, id: RepoId, error: CoreError) {
        let Some(state) = self.0.try_state::<AppState>() else {
            return;
        };
        // Each access finding is told once per remote, until it changes or clears: only
        // the findings not told yet stay on the notice, and a failure whose findings were
        // all told is not told again.
        let mut error = error;
        if let Some(notes) = error.access.take() {
            let untold: Vec<_> = notes
                .into_iter()
                .filter(|note| state.access().tell(id, &note.remote))
                .collect();
            if untold.is_empty() {
                return;
            }
            error.access = Some(untold);
        }
        let Some(name) = state.repo(id).ok().map(|repo| repo.name()) else {
            return;
        };
        let error = CoreError {
            message: failed_message(&name),
            ..error
        };
        if let Err(e) = (AutoFetchFailed { id, error }).emit(&self.0) {
            eprintln!("memegit: could not send AutoFetchFailed: {e}");
        }
    }
}

/// The sentence of a failed auto fetch of the repository named `name` (its folder's
/// name, which may hold a line break; the message crosses to the interface as one line).
fn failed_message(name: &str) -> String {
    format!("Auto fetch failed for {name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use memegit_core::ErrorKind;
    use std::collections::{HashSet, VecDeque};

    /// A repository name with a line feed and U+202E crosses to the interface in one line,
    /// those characters escaped.
    #[test]
    fn a_repository_name_with_hidden_characters_is_named_in_one_line() {
        assert_eq!(failed_message("work"), "Auto fetch failed for work");
        let error = CoreError::new(ErrorKind::GitFailed, failed_message("a\nb\u{202E}c"));
        let crossed = serde_json::to_value(&error).unwrap();
        assert_eq!(crossed["message"], r"Auto fetch failed for a\nb\u{202e}c");
    }

    /// What the stand-in host saw, with the time since the test started.
    #[derive(Debug, Clone, PartialEq)]
    enum Seen {
        Fetch(RepoId, Option<u64>, u64),
        Changed(RepoId),
        /// Failing, and the streak's current log line.
        Status(RepoId, bool, Option<u64>),
        Failed(RepoId, Option<u64>),
    }

    /// How a scripted fetch ends.
    enum Script {
        Ends(BackgroundFetch),
        /// Runs until cancelled.
        Hangs,
    }

    struct Fake {
        start: Instant,
        active: Mutex<Option<RepoId>>,
        open: Mutex<HashSet<RepoId>>,
        script: Mutex<VecDeque<Script>>,
        seen: Mutex<Vec<Seen>>,
        /// When each repository was last fetched (`FETCH_HEAD`); absent: never.
        fetched: Mutex<HashMap<RepoId, Instant>>,
    }

    impl Fake {
        fn new(open: &[u32]) -> Arc<Fake> {
            Arc::new(Fake {
                start: Instant::now(),
                active: Mutex::new(open.first().map(|id| RepoId(*id))),
                open: Mutex::new(open.iter().map(|id| RepoId(*id)).collect()),
                script: Mutex::new(VecDeque::new()),
                seen: Mutex::new(Vec::new()),
                // Fetched just now, unless a test says otherwise.
                fetched: Mutex::new(
                    open.iter()
                        .map(|id| (RepoId(*id), Instant::now()))
                        .collect(),
                ),
            })
        }
        fn never_fetched(&self, id: u32) {
            self.fetched.lock().unwrap().remove(&RepoId(id));
        }
        fn then(&self, script: Script) {
            self.script.lock().unwrap().push_back(script);
        }
        fn seen(&self) -> Vec<Seen> {
            self.seen.lock().unwrap().clone()
        }
        /// When each fetch started, in whole seconds since the test started.
        fn fetches(&self) -> Vec<(u32, u64)> {
            self.seen()
                .into_iter()
                .filter_map(|s| match s {
                    Seen::Fetch(id, _, at) => Some((id.0, at)),
                    _ => None,
                })
                .collect()
        }
        fn activate(&self, id: u32) {
            *self.active.lock().unwrap() = Some(RepoId(id));
        }
        fn record(&self, seen: Seen) {
            self.seen.lock().unwrap().push(seen);
        }
    }

    impl Host for Fake {
        fn active(&self) -> Option<RepoId> {
            let active = *self.active.lock().unwrap();
            active.filter(|id| self.open.lock().unwrap().contains(id))
        }
        fn is_open(&self, id: RepoId) -> bool {
            self.open.lock().unwrap().contains(&id)
        }
        fn since_fetched(&self, id: RepoId) -> Option<Duration> {
            let at = self.fetched.lock().unwrap().get(&id).copied()?;
            Some(Instant::now() - at)
        }
        fn fetch(&self, id: RepoId, replaces: Option<u64>, cancel: CancelToken) -> FetchFuture {
            let at = (Instant::now() - self.start).as_secs();
            self.record(Seen::Fetch(id, replaces, at));
            let script = self
                .script
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Script::Ends(BackgroundFetch::Unchanged));
            match script {
                Script::Ends(outcome) => Box::pin(async move { outcome }),
                Script::Hangs => Box::pin(async move {
                    cancel.cancelled().await;
                    BackgroundFetch::Cancelled
                }),
            }
        }
        fn changed(&self, id: RepoId) {
            self.record(Seen::Changed(id));
        }
        fn status(&self, id: RepoId, status: FetchStatus) {
            self.record(Seen::Status(id, status.failing, status.log_entry));
        }
        fn failed(&self, id: RepoId, error: CoreError) {
            self.record(Seen::Failed(id, error.log_entry));
        }
    }

    /// A timer of `seconds` running against `host`.
    fn start(seconds: u32, host: &Arc<Fake>) -> Arc<AutoFetch> {
        let timer = Arc::new(AutoFetch::new(seconds));
        tokio::spawn(timer.clone().run(host.clone()));
        timer.set_visible(true);
        timer
    }

    /// Lets `secs` seconds pass on the paused clock, the timer running meanwhile.
    async fn pass(secs: u64) {
        tokio::time::sleep(Duration::from_secs(secs)).await;
        settle().await;
    }

    /// Lets the timer act on what just changed, with no time passing.
    async fn settle() {
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
    }

    fn failure(entry: u64) -> Script {
        Script::Ends(BackgroundFetch::Failed(CoreError {
            kind: ErrorKind::GitFailed,
            message: "git fetch failed".into(),
            detail: Some("fatal: could not read".into()),
            log_entry: Some(entry),
            access: None,
        }))
    }

    #[tokio::test(start_paused = true)]
    async fn fetches_the_active_tab_once_per_interval() {
        let host = Fake::new(&[1, 2]);
        let _timer = start(60, &host);
        pass(59).await;
        assert!(host.fetches().is_empty(), "nothing on launch");
        pass(2).await;
        assert_eq!(host.fetches(), [(1, 60)]);
        pass(60).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 120)]);
    }

    #[tokio::test(start_paused = true)]
    async fn off_at_0_and_a_new_interval_takes_effect_at_once() {
        let host = Fake::new(&[1]);
        let timer = start(0, &host);
        pass(600).await;
        assert!(host.fetches().is_empty());
        // Turned on: last fetched 600 s ago, so at once.
        timer.set_seconds(60);
        settle().await;
        assert_eq!(host.fetches(), [(1, 600)]);
        pass(30).await;
        assert_eq!(host.fetches().len(), 1);
        // Shorter than the time since the interval started: a fetch at once.
        timer.set_seconds(10);
        settle().await;
        assert_eq!(host.fetches(), [(1, 600), (1, 630)]);
        pass(11).await;
        assert_eq!(host.fetches(), [(1, 600), (1, 630), (1, 640)]);
        timer.set_seconds(0);
        pass(600).await;
        assert_eq!(host.fetches().len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn paused_while_hidden_and_one_catch_up_when_shown() {
        let host = Fake::new(&[1]);
        let timer = start(60, &host);
        pass(30).await;
        timer.set_visible(false);
        pass(600).await;
        assert!(host.fetches().is_empty());
        timer.set_visible(true);
        settle().await;
        assert_eq!(host.fetches(), [(1, 630)]);
        pass(59).await;
        assert_eq!(host.fetches().len(), 1);
        pass(2).await;
        assert_eq!(host.fetches(), [(1, 630), (1, 690)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fetch_by_hand_restarts_the_interval() {
        let host = Fake::new(&[1]);
        let timer = start(60, &host);
        pass(50).await;
        assert_eq!(
            timer
                .by_hand(RepoId(1), ByHand::fetch(true))
                .map(|s| s.failing),
            Some(false)
        );
        assert!(timer.status(RepoId(1)).last_fetched_ms.is_some());
        pass(50).await;
        assert!(host.fetches().is_empty());
        pass(11).await;
        assert_eq!(host.fetches(), [(1, 110)]);
        // A push restarts it too, but is no fetch.
        pass(30).await;
        assert_eq!(timer.by_hand(RepoId(1), ByHand::push(true)), None);
        pass(59).await;
        assert_eq!(host.fetches().len(), 1);
        pass(2).await;
        assert_eq!(host.fetches(), [(1, 110), (1, 201)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_made_active_is_fetched_at_once_when_overdue() {
        let host = Fake::new(&[1, 2, 3]);
        host.never_fetched(3);
        let timer = start(60, &host);
        pass(30).await;
        // Tab 2, fetched 30 s ago: it waits the rest of its interval.
        host.activate(2);
        timer.poke();
        pass(29).await;
        assert!(host.fetches().is_empty());
        pass(2).await;
        assert_eq!(host.fetches(), [(2, 60)]);
        // Tab 3, never fetched: at once.
        host.activate(3);
        timer.poke();
        settle().await;
        assert_eq!(host.fetches(), [(2, 60), (3, 61)]);
        // Tab 1, whose last fetch is older than the interval: at once.
        pass(10).await;
        host.activate(1);
        timer.poke();
        settle().await;
        assert_eq!(host.fetches(), [(2, 60), (3, 61), (1, 71)]);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_fetched_before_the_window_is_up() {
        let host = Fake::new(&[1]);
        host.never_fetched(1);
        let timer = Arc::new(AutoFetch::new(60));
        tokio::spawn(timer.clone().run(host.clone()));
        pass(600).await;
        assert!(host.fetches().is_empty());
        timer.set_visible(true);
        settle().await;
        assert_eq!(host.fetches(), [(1, 600)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_fetch_still_running_is_stopped_by_a_tab_switch_or_a_hide() {
        let host = Fake::new(&[1, 2]);
        host.then(Script::Hangs);
        host.then(Script::Hangs);
        let timer = start(60, &host);
        pass(61).await;
        assert_eq!(host.fetches(), [(1, 60)]);
        // Tab 2 shown: tab 1's fetch stops, and tab 2 (fetched 61 s ago) is fetched.
        host.activate(2);
        timer.poke();
        settle().await;
        assert_eq!(host.fetches(), [(1, 60), (2, 61)]);
        // Hidden: tab 2's fetch stops, and nothing runs while hidden.
        timer.set_visible(false);
        settle().await;
        pass(600).await;
        assert_eq!(host.fetches().len(), 2);
        // Neither counts as a failure.
        assert!(!timer.status(RepoId(1)).failing);
        assert!(!timer.status(RepoId(2)).failing);
        assert!(host.seen().iter().all(|s| matches!(s, Seen::Fetch(..))));
    }

    #[tokio::test(start_paused = true)]
    async fn changes_are_reported_and_nothing_new_only_updates_the_status() {
        let host = Fake::new(&[1]);
        host.then(Script::Ends(BackgroundFetch::Unchanged));
        host.then(Script::Ends(BackgroundFetch::Changed { log_entry: 4 }));
        let _timer = start(60, &host);
        pass(121).await;
        let id = RepoId(1);
        assert_eq!(
            host.seen(),
            [
                Seen::Fetch(id, None, 60),
                Seen::Status(id, false, None),
                Seen::Fetch(id, None, 120),
                Seen::Changed(id),
                Seen::Status(id, false, None),
            ]
        );
    }

    /// A failure of `entry` that carries an access finding about remote `origin`.
    fn access_failure(entry: u64) -> Script {
        let Script::Ends(BackgroundFetch::Failed(mut error)) = failure(entry) else {
            unreachable!()
        };
        error.access = Some(vec![memegit_core::github::access::AccessNote {
            tab: 1,
            remote: "origin".into(),
            owner: "acme".into(),
            name: "app".into(),
            login: None,
            finding: memegit_core::github::access::Finding::OrgNotApproved,
        }]);
        Script::Ends(BackgroundFetch::Failed(error))
    }

    /// A later failure of a streak that carries an access finding goes to the host (which
    /// tells each finding once); one without stays quiet.
    #[tokio::test(start_paused = true)]
    async fn a_later_failure_with_an_access_finding_goes_to_the_host() {
        let host = Fake::new(&[1]);
        host.then(failure(7));
        host.then(access_failure(9));
        host.then(failure(11));
        let _timer = start(60, &host);
        let id = RepoId(1);
        pass(181).await;
        let failed: Vec<Seen> = host
            .seen()
            .into_iter()
            .filter(|s| matches!(s, Seen::Failed(..)))
            .collect();
        assert_eq!(
            failed,
            [Seen::Failed(id, Some(7)), Seen::Failed(id, Some(9))]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_streak_is_reported_once_and_cleared_by_a_success() {
        let host = Fake::new(&[1]);
        host.then(failure(7));
        host.then(failure(9));
        host.then(failure(11));
        host.then(Script::Ends(BackgroundFetch::Unchanged));
        host.then(failure(20));
        let timer = start(60, &host);
        let id = RepoId(1);
        pass(181).await;
        assert_eq!(
            host.seen(),
            [
                Seen::Fetch(id, None, 60),
                Seen::Failed(id, Some(7)),
                Seen::Status(id, true, Some(7)),
                // Quiet, each replacing the line before; no faster after a failure. The
                // status names the streak's current line, which the notification opens.
                Seen::Fetch(id, Some(7), 120),
                Seen::Status(id, true, Some(9)),
                Seen::Fetch(id, Some(9), 180),
                Seen::Status(id, true, Some(11)),
            ]
        );
        assert!(timer.status(id).failing);
        pass(120).await;
        assert_eq!(
            host.seen()[7..],
            [
                Seen::Fetch(id, Some(11), 240),
                Seen::Status(id, false, None),
                // A new streak: reported again, and its line replaces nothing.
                Seen::Fetch(id, None, 300),
                Seen::Failed(id, Some(20)),
                Seen::Status(id, true, Some(20)),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_success_by_hand_ends_the_streak() {
        let host = Fake::new(&[1]);
        host.then(failure(7));
        host.then(failure(9));
        let timer = start(60, &host);
        let id = RepoId(1);
        pass(61).await;
        assert!(timer.status(id).failing);
        // A fetch that failed by hand changes nothing.
        assert_eq!(timer.by_hand(id, ByHand::fetch(false)), None);
        assert!(timer.status(id).failing);
        // A push that reached the remote ends it, but is no fetch.
        let status = timer.by_hand(id, ByHand::push(true)).unwrap();
        assert!(!status.failing);
        assert_eq!(status.log_entry, None);
        assert_eq!(status.last_fetched_ms, None);
        // The next failure starts a new streak: reported, replacing nothing.
        pass(61).await;
        assert_eq!(
            host.seen()[3..],
            [
                Seen::Fetch(id, None, 121),
                Seen::Failed(id, Some(9)),
                Seen::Status(id, true, Some(9)),
            ]
        );
        // A fetch that succeeded by hand ends it too, and is the last fetch.
        let status = timer.by_hand(id, ByHand::fetch(true)).unwrap();
        assert!(!status.failing);
        assert!(status.last_fetched_ms.is_some());
    }

    /// A fetch stopped (by a tab switch or a hidden window) is tried again as soon
    /// as a skipped one, not a whole interval later.
    #[tokio::test(start_paused = true)]
    async fn a_skipped_or_stopped_fetch_is_tried_again_soon() {
        let host = Fake::new(&[1]);
        host.then(Script::Ends(BackgroundFetch::Busy));
        host.then(Script::Ends(BackgroundFetch::Cancelled));
        let _timer = start(60, &host);
        pass(71).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 70)]);
        pass(10).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 70), (1, 80)]);
        pass(60).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 70), (1, 80), (1, 140)]);
        // Neither reports anything.
        assert!(
            host.seen()
                .iter()
                .all(|s| matches!(s, Seen::Fetch(..) | Seen::Status(_, false, None)))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn closing_the_tab_cancels_its_fetch_and_nothing_is_reported() {
        let host = Fake::new(&[1, 2]);
        host.then(Script::Hangs);
        let timer = start(60, &host);
        pass(61).await;
        assert_eq!(host.fetches(), [(1, 60)]);
        host.open.lock().unwrap().remove(&RepoId(1));
        timer.poke();
        settle().await;
        // Ended (the script's fetch returns once cancelled) and nothing was told.
        assert_eq!(host.seen(), [Seen::Fetch(RepoId(1), None, 60)]);
        assert_eq!(timer.status(RepoId(1)), FetchStatus::default());
        // The timer goes on: no active repository now, so nothing more.
        pass(300).await;
        assert_eq!(host.fetches().len(), 1);
    }

    /// Every command that fetches or pushes by hand restarts the interval: the toolbar's
    /// Fetch, Fetch all, Pull and Push, `Fetch NAME` (`fetch_remote`), a branch's own
    /// `Pull NAME` and `Push NAME` (`pull_branch`, and `push_branch` with a branch), the
    /// delete of a remote branch (`delete_remote_branch`), and `Push tag NAME` (`push_tag`).
    /// Each tells the timer through [`by_hand`], a fetch saying whether it succeeded, a push
    /// (through `after_push`, which every push shares) that it fetched nothing.
    #[test]
    fn every_remote_command_by_hand_restarts_the_interval() {
        let remote = include_str!("commands/remote.rs");
        let flow = include_str!("commands/flow.rs");
        let fetched = "crate::auto_fetch::by_hand(&app, id, ByHand::fetch(result.is_ok()))";
        let pushed = "after_push(&app, id, result.is_ok())";
        for (source, command, call) in [
            (remote, "pub async fn fetch_all(", fetched),
            (remote, "pub async fn fetch_remote(", fetched),
            (remote, "pub async fn pull(", fetched),
            (remote, "pub async fn pull_branch(", fetched),
            (remote, "pub async fn push_branch(", pushed),
            (remote, "pub async fn delete_remote_branch(", pushed),
            (flow, "pub async fn push_tag(", pushed),
            (
                remote,
                "pub(crate) fn after_push(",
                "crate::auto_fetch::by_hand(app, id, ByHand::push(ok))",
            ),
        ] {
            let start = source
                .find(command)
                .unwrap_or_else(|| panic!("no function {command}"));
            let body = &source[start..];
            let end = body.find("\n}\n").expect("the function's end");
            assert!(
                body[..end].contains(&format!("{call};")),
                "{command} does not restart the auto fetch interval"
            );
        }
    }

    /// Review minor 1: with no writer (a gone tab, or no Git found) nothing could run in
    /// 10 s either: it waits the whole interval, as a repository with no remote does.
    #[tokio::test]
    async fn no_writer_waits_the_whole_interval() {
        let outcome = fetch_with(None, None, CancelToken::new()).await;
        assert!(matches!(outcome, BackgroundFetch::NoRemote), "{outcome:?}");
    }

    #[test]
    fn the_last_fetch_is_fetch_heads_modification_time() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(fetch_head_modified(dir.path()), None);
        std::fs::write(dir.path().join("FETCH_HEAD"), "").unwrap();
        let at = fetch_head_modified(dir.path()).unwrap();
        assert!(at.elapsed().unwrap_or_default() < Duration::from_secs(60));
    }

    /// A fetch stopped by hiding the window is caught up soon after the window is
    /// shown again.
    #[tokio::test(start_paused = true)]
    async fn a_fetch_stopped_by_a_hide_is_caught_up_on_return() {
        let host = Fake::new(&[1]);
        host.then(Script::Hangs);
        let timer = start(60, &host);
        pass(61).await;
        timer.set_visible(false);
        settle().await;
        pass(4).await;
        timer.set_visible(true);
        settle().await;
        assert_eq!(host.fetches(), [(1, 60)]);
        pass(6).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 71)]);
    }

    /// A failure streak ends when the repository has no remote left: `Auto fetch
    /// failing` does not stay.
    #[tokio::test(start_paused = true)]
    async fn a_streak_ends_when_no_remote_is_left() {
        let host = Fake::new(&[1]);
        host.then(failure(7));
        host.then(Script::Ends(BackgroundFetch::NoRemote));
        let timer = start(60, &host);
        let id = RepoId(1);
        pass(121).await;
        assert_eq!(
            host.seen(),
            [
                Seen::Fetch(id, None, 60),
                Seen::Failed(id, Some(7)),
                Seen::Status(id, true, Some(7)),
                Seen::Fetch(id, Some(7), 120),
                Seen::Status(id, false, None),
            ]
        );
        assert!(!timer.status(id).failing);
        assert_eq!(timer.status(id).log_entry, None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_repository_with_no_remote_is_skipped_quietly() {
        let host = Fake::new(&[1]);
        host.then(Script::Ends(BackgroundFetch::NoRemote));
        let timer = start(60, &host);
        pass(61).await;
        assert_eq!(host.seen(), [Seen::Fetch(RepoId(1), None, 60)]);
        assert_eq!(timer.status(RepoId(1)), FetchStatus::default());
    }

    #[test]
    fn the_status_event_says_whether_the_person_started_it() {
        let status = FetchStatus {
            failing: false,
            last_fetched_ms: Some(5),
            log_entry: None,
        };
        let hand = FetchStatusChanged::after_hand(RepoId(3), status);
        let auto = FetchStatusChanged::after_auto(RepoId(3), status);
        assert!(hand.by_hand && !auto.by_hand);
        assert_eq!((hand.id, hand.status), (auto.id, auto.status));
        let sent = serde_json::to_value(&hand).unwrap();
        assert_eq!(sent["by_hand"], serde_json::Value::Bool(true));
    }

    /// A background fetch that changed the references is refreshed exactly once: by the
    /// tab's watcher when it has one (the fetch's own report sends nothing), by the fetch's
    /// report when it has none (never zero times).
    #[test]
    fn a_changed_background_fetch_is_reported_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let root = base.join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let git = |args: &[&str]| {
            let ok = crate::test_git::git_with(
                &root,
                &crate::test_git::git_env(&base, Path::new("/dev/null")),
            )
            .args(args)
            .env("GIT_AUTHOR_NAME", "T")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "T")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .status()
            .unwrap()
            .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q"]);
        git(&["commit", "-q", "--allow-empty", "-m", "one"]);
        let state = AppState::new(base.join("config"), memegit_core::platform::locate_git());
        let id = state.open(&root).unwrap().id;
        let refreshes = Arc::new(AtomicUsize::new(0));
        let count = || {
            let refreshes = refreshes.clone();
            move || {
                refreshes.fetch_add(1, Ordering::SeqCst);
            }
        };

        // No watcher: the fetch's report refreshes, once.
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        report_fetch_change(Some(&state), id, count());
        assert_eq!(
            refreshes.load(Ordering::SeqCst),
            1,
            "not zero times unwatched"
        );

        // Watched: the watcher's report is the one refresh; the fetch's sends nothing.
        let seen = refreshes.clone();
        state.set_watcher(move |_, repo| {
            let seen = seen.clone();
            memegit_core::watch::watch(repo, move |scopes| {
                if scopes.contains(&memegit_core::watch::ChangeScope::Refs) {
                    seen.fetch_add(1, Ordering::SeqCst);
                }
            })
        });
        assert!(state.is_watched(id));
        std::thread::sleep(Duration::from_millis(300));
        refreshes.store(0, Ordering::SeqCst);
        git(&["update-ref", "refs/remotes/origin/other", "HEAD"]);
        report_fetch_change(Some(&state), id, count());
        let deadline = Instant::now() + Duration::from_secs(10);
        while refreshes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        // Past the watcher's quiet time: nothing more comes.
        std::thread::sleep(Duration::from_millis(800));
        assert_eq!(refreshes.load(Ordering::SeqCst), 1, "exactly once watched");
    }
}

//! Auto fetch: one timer for the app that fetches the active tab's repository in the
//! background every `auto_fetch_seconds` (0: off), invisible until it has something to
//! say. The interface does not run it; it only says whether the window is visible.
//!
//! - Only the active tab's repository is fetched. A tab's interval starts when it is
//!   first active; a tab made active whose last fetch is older than the interval is
//!   fetched at once.
//! - Paused while the window is hidden; when it is shown again and a fetch is overdue,
//!   one runs at once.
//! - A fetch by hand (Fetch, Fetch all, Pull, Push) restarts the interval
//!   ([`AutoFetch::by_hand`]). So does every background fetch, whatever its end; one
//!   skipped because a write held the turn is tried again after [`BUSY_RETRY`].
//! - A new interval takes effect at once ([`AutoFetch::set_seconds`]); turned on from 0,
//!   the interval starts then.
//! - A fetch that brought something in updates the window as a fetch by hand does
//!   ([`Host::changed`]); one that brought nothing does nothing.
//! - Failures: the first of a streak is reported ([`Host::failed`]) and the status says
//!   failing; the rest of the streak is quiet, each one's log line replacing the last;
//!   the first success clears the status.
//! - A tab closed or gone while its fetch runs has the fetch cancelled, and nothing is
//!   reported for it.
//!
//! The fetch itself is [`RepoWriter::background_fetch`](memegit_core::write::RepoWriter):
//! no step, no prompt, and it gives way to any write.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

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
    /// A background fetch of `id`, replacing log line `replaces`; `cancel` stops it.
    fn fetch(&self, id: RepoId, replaces: Option<u64>, cancel: CancelToken) -> FetchFuture;
    /// `id`'s references changed: the window updates as after a fetch by hand.
    fn changed(&self, id: RepoId);
    /// `id`'s fetch status changed.
    fn status(&self, id: RepoId, status: FetchStatus);
    /// The first failure of a streak for `id`.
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
}

/// One repository's fetch status as the timer keeps it.
#[derive(Clone, Copy, Default)]
struct Streak {
    status: FetchStatus,
    /// The log line of the streak's last failure, which the next one replaces.
    failed_entry: Option<u64>,
}

#[derive(Default)]
struct Inner {
    seconds: u32,
    visible: bool,
    /// When each tab's interval started.
    started: HashMap<RepoId, Instant>,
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
    inner: Mutex<Inner>,
    wake: Notify,
}

impl AutoFetch {
    /// A timer fetching every `seconds` (0: off), the window visible.
    pub fn new(seconds: u32) -> Self {
        AutoFetch {
            inner: Mutex::new(Inner {
                seconds,
                visible: true,
                ..Inner::default()
            }),
            wake: Notify::new(),
        }
    }

    /// A new interval, in effect at once: a tab whose last fetch is older is fetched now.
    pub fn set_seconds(&self, seconds: u32) {
        {
            let mut inner = self.lock();
            // Turned on: every interval starts now.
            if inner.seconds == 0 {
                inner.started.clear();
            }
            inner.seconds = seconds;
        }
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

    /// Repository `id` was fetched by hand, or pushed to: its interval starts again.
    /// `fetched`: a fetch that succeeded, which is now its last fetch. Returns the status
    /// to tell the interface when it changed.
    pub fn by_hand(&self, id: RepoId, fetched: bool) -> Option<FetchStatus> {
        let status = {
            let mut inner = self.lock();
            inner.started.insert(id, Instant::now());
            let streak = inner.streaks.entry(id).or_default();
            fetched.then(|| {
                streak.status.last_fetched_ms = Some(epoch_ms());
                streak.status
            })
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
            match self.next(host.active(), Instant::now()) {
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

    fn next(&self, active: Option<RepoId>, now: Instant) -> Next {
        let mut inner = self.lock();
        let (Some(id), true, seconds @ 1..) = (active, inner.visible, inner.seconds) else {
            return Next::Idle;
        };
        let due = *inner.started.entry(id).or_insert(now) + Duration::from_secs(seconds.into());
        if due <= now {
            Next::Now(id)
        } else {
            Next::At(due)
        }
    }

    /// One background fetch of `id`, and what follows from it.
    async fn fetch(&self, host: &impl Host, id: RepoId) {
        let replaces = self.lock().streaks.get(&id).and_then(|s| s.failed_entry);
        let cancel = CancelToken::new();
        let mut fetch = host.fetch(id, replaces, cancel.clone());
        let outcome = loop {
            tokio::select! {
                outcome = &mut fetch => break outcome,
                // Woken while it runs: its tab may have closed.
                _ = self.wake.notified() => {
                    if !host.is_open(id) {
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
            let start = match outcome {
                BackgroundFetch::Busy if seconds > BUSY_RETRY => {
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
                    };
                    streak.failed_entry = None;
                    Report::Fetched {
                        changed: matches!(outcome, BackgroundFetch::Changed { .. }),
                        status: streak.status,
                    }
                }
                BackgroundFetch::Failed(error) => {
                    let first = !streak.status.failing;
                    streak.status.failing = true;
                    streak.failed_entry = error.log_entry;
                    if first {
                        Report::FirstFailure(error, streak.status)
                    } else {
                        Report::Nothing
                    }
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
            Report::FirstFailure(error, status) => {
                host.failed(id, error);
                host.status(id, status);
            }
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

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What one background fetch has to tell, worked out under the lock and told after it.
enum Report {
    Nothing,
    Fetched { changed: bool, status: FetchStatus },
    FirstFailure(CoreError, FetchStatus),
}

fn epoch_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Repository `id`'s fetch status changed: re-show the Fetch button's tip and the status
/// bar's words.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct FetchStatusChanged {
    pub id: RepoId,
    pub status: FetchStatus,
}

/// A background fetch of repository `id` failed after one that succeeded (or after none):
/// notify once, with `error` (`Auto fetch failed for REPOSITORY`, Git's output, its log
/// line). Later failures in the same streak send nothing.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct AutoFetchFailed {
    pub id: RepoId,
    pub error: CoreError,
}

/// Tells the timer of repository `id` fetched by hand or pushed to (`fetched`: a fetch
/// that succeeded), and the interface of its new status.
pub fn by_hand(app: &AppHandle, id: RepoId, fetched: bool) {
    let Some(timer) = app.try_state::<Arc<AutoFetch>>() else {
        return;
    };
    if let Some(status) = timer.by_hand(id, fetched)
        && let Err(e) = (FetchStatusChanged { id, status }).emit(app)
    {
        eprintln!("memegit: could not send FetchStatusChanged: {e}");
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

    fn fetch(&self, id: RepoId, replaces: Option<u64>, cancel: CancelToken) -> FetchFuture {
        let writer = self
            .0
            .try_state::<AppState>()
            .and_then(|state| state.writer(id).ok());
        Box::pin(async move {
            match writer {
                Some(writer) => writer.background_fetch(replaces, &cancel).await,
                // Closed, or Git commands not ready yet.
                None => BackgroundFetch::Cancelled,
            }
        })
    }

    fn changed(&self, id: RepoId) {
        crate::events::repo_changed(&self.0, id, vec![memegit_core::watch::ChangeScope::Refs]);
    }

    fn status(&self, id: RepoId, status: FetchStatus) {
        if let Err(e) = (FetchStatusChanged { id, status }).emit(&self.0) {
            eprintln!("memegit: could not send FetchStatusChanged: {e}");
        }
    }

    fn failed(&self, id: RepoId, error: CoreError) {
        let Some(name) = self
            .0
            .try_state::<AppState>()
            .and_then(|state| state.repo(id).ok())
            .map(|repo| repo.name())
        else {
            return;
        };
        let error = CoreError {
            message: format!("Auto fetch failed for {name}"),
            ..error
        };
        if let Err(e) = (AutoFetchFailed { id, error }).emit(&self.0) {
            eprintln!("memegit: could not send AutoFetchFailed: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memegit_core::ErrorKind;
    use std::collections::{HashSet, VecDeque};

    /// What the stand-in host saw, with the time since the test started.
    #[derive(Debug, Clone, PartialEq)]
    enum Seen {
        Fetch(RepoId, Option<u64>, u64),
        Changed(RepoId),
        Status(RepoId, bool),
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
    }

    impl Fake {
        fn new(open: &[u32]) -> Arc<Fake> {
            Arc::new(Fake {
                start: Instant::now(),
                active: Mutex::new(open.first().map(|id| RepoId(*id))),
                open: Mutex::new(open.iter().map(|id| RepoId(*id)).collect()),
                script: Mutex::new(VecDeque::new()),
                seen: Mutex::new(Vec::new()),
            })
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
            self.record(Seen::Status(id, status.failing));
        }
        fn failed(&self, id: RepoId, error: CoreError) {
            self.record(Seen::Failed(id, error.log_entry));
        }
    }

    /// A timer of `seconds` running against `host`.
    fn start(seconds: u32, host: &Arc<Fake>) -> Arc<AutoFetch> {
        let timer = Arc::new(AutoFetch::new(seconds));
        tokio::spawn(timer.clone().run(host.clone()));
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
        // Turned on: the interval starts now.
        timer.set_seconds(60);
        pass(30).await;
        assert!(host.fetches().is_empty());
        // Shorter than the time since the interval started: a fetch at once.
        timer.set_seconds(10);
        settle().await;
        assert_eq!(host.fetches(), [(1, 630)]);
        pass(11).await;
        assert_eq!(host.fetches(), [(1, 630), (1, 640)]);
        timer.set_seconds(0);
        pass(600).await;
        assert_eq!(host.fetches().len(), 2);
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
            timer.by_hand(RepoId(1), true).map(|s| s.failing),
            Some(false)
        );
        assert!(timer.status(RepoId(1)).last_fetched_ms.is_some());
        pass(50).await;
        assert!(host.fetches().is_empty());
        pass(11).await;
        assert_eq!(host.fetches(), [(1, 110)]);
        // A push restarts it too, but is no fetch.
        pass(30).await;
        assert_eq!(timer.by_hand(RepoId(1), false), None);
        pass(59).await;
        assert_eq!(host.fetches().len(), 1);
        pass(2).await;
        assert_eq!(host.fetches(), [(1, 110), (1, 201)]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_made_active_is_fetched_at_once_when_overdue() {
        let host = Fake::new(&[1, 2]);
        let timer = start(60, &host);
        settle().await;
        host.activate(2);
        timer.poke();
        pass(1).await;
        // Tab 2 was never active: its interval starts now, no fetch yet.
        assert!(host.fetches().is_empty());
        host.activate(1);
        timer.poke();
        pass(150).await;
        // Only the active tab: 1 at 60 and 120.
        assert_eq!(host.fetches(), [(1, 60), (1, 120)]);
        host.activate(2);
        timer.poke();
        settle().await;
        assert_eq!(host.fetches(), [(1, 60), (1, 120), (2, 151)]);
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
                Seen::Status(id, false),
                Seen::Fetch(id, None, 120),
                Seen::Changed(id),
                Seen::Status(id, false),
            ]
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
                Seen::Status(id, true),
                // Quiet, each replacing the line before; no faster after a failure.
                Seen::Fetch(id, Some(7), 120),
                Seen::Fetch(id, Some(9), 180),
            ]
        );
        assert!(timer.status(id).failing);
        pass(120).await;
        assert_eq!(
            host.seen()[5..],
            [
                Seen::Fetch(id, Some(11), 240),
                Seen::Status(id, false),
                // A new streak: reported again, and its line replaces nothing.
                Seen::Fetch(id, None, 300),
                Seen::Failed(id, Some(20)),
                Seen::Status(id, true),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_skipped_fetch_is_tried_again_soon_and_a_stopped_one_restarts_the_interval() {
        let host = Fake::new(&[1]);
        host.then(Script::Ends(BackgroundFetch::Busy));
        host.then(Script::Ends(BackgroundFetch::Cancelled));
        let _timer = start(60, &host);
        pass(71).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 70)]);
        pass(60).await;
        assert_eq!(host.fetches(), [(1, 60), (1, 70), (1, 130)]);
        // Neither reports anything.
        assert!(
            host.seen()
                .iter()
                .all(|s| matches!(s, Seen::Fetch(..) | Seen::Status(_, false)))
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
    /// Fetch, Fetch all, Pull and Push, and a branch's own `Pull NAME` and `Push NAME`
    /// (`pull_branch`, and `push` with a branch). Each tells the timer through
    /// [`by_hand`], a fetch saying whether it succeeded, a push that it fetched nothing.
    #[test]
    fn every_remote_command_by_hand_restarts_the_interval() {
        let source = include_str!("commands/remote.rs");
        for (command, call) in [
            ("fetch", "by_hand(&app, id, result.is_ok())"),
            ("fetch_all", "by_hand(&app, id, result.is_ok())"),
            ("pull", "by_hand(&app, id, result.is_ok())"),
            ("pull_branch", "by_hand(&app, id, result.is_ok())"),
            ("push", "by_hand(&app, id, false)"),
        ] {
            let start = source
                .find(&format!("pub async fn {command}("))
                .unwrap_or_else(|| panic!("no command {command}"));
            let body = &source[start..];
            let end = body.find("\n}\n").expect("the command's end");
            assert!(
                body[..end].contains(&format!("crate::auto_fetch::{call};")),
                "{command} does not restart the auto fetch interval"
            );
        }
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
}

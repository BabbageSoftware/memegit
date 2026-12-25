//! Reading Git's progress lines (`Receiving objects:  45% (450/1000)`) and pacing the
//! updates that reach the interface.
//!
//! Git prints progress to standard error, one update per `\r`, when given `--progress`.
//! A line becomes a [`Progress`] only when its phase is one Git itself prints; the
//! phase in the result is this module's own text, never the line's, so nothing a
//! server sends (`remote: …`) reaches the interface unparsed.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::Serialize;

/// One progress update: what Git is doing and, when it says, how far it is.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct Progress {
    /// Git's name for the phase, e.g. "Receiving objects".
    pub phase: String,
    /// 0 to 100; `None` when Git only counts (`Counting objects: 3, done.`).
    pub percent: Option<u8>,
}

/// The phases Git prints progress for during clone, fetch, pull and push, on either
/// side of the connection.
const PHASES: [&str; 11] = [
    "Enumerating objects",
    "Counting objects",
    "Compressing objects",
    "Writing objects",
    "Receiving objects",
    "Resolving deltas",
    "Unpacking objects",
    "Checking connectivity",
    "Updating files",
    "Checking out files",
    "Updating index flags",
];

/// What a server's progress lines start with.
const REMOTE_PREFIX: &str = "remote: ";

/// The progress update in `line`, one line of Git's standard error without its `\r` or
/// `\n`; `None` for anything else. Lines from the server (`remote: …`) are read the
/// same way. Only the start of the line is examined, so a huge line costs nothing.
pub fn parse_line(line: &str) -> Option<Progress> {
    let line = line.strip_prefix(REMOTE_PREFIX).unwrap_or(line);
    let phase = PHASES.iter().find(|p| {
        line.strip_prefix(**p)
            .is_some_and(|rest| rest.starts_with(':'))
    })?;
    let rest = line[phase.len() + 1..].trim_start_matches(' ');
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    // A count or a percentage, then nothing, `,` or ` `: anything else is not progress.
    if digits == 0 || digits > 20 {
        return None;
    }
    let after = &rest[digits..];
    let ends_well = |s: &str| s.is_empty() || s.starts_with(',') || s.starts_with(' ');
    let percent = match after.strip_prefix('%') {
        Some(tail) if ends_well(tail) => {
            Some(rest[..digits].parse().ok().filter(|v: &u8| *v <= 100)?)
        }
        None if ends_well(after) => None,
        _ => return None,
    };
    Some(Progress {
        phase: (*phase).to_string(),
        percent,
    })
}

/// Paces progress updates: at most one per [`Throttle::INTERVAL`], and the newest held
/// back is delivered by [`Throttle::flush`], so the last update is never lost. Made with
/// [`Throttle::trailing`], it also delivers the newest held back once the interval has
/// passed when no other update came, so a quiet stretch never shows a stale value: one
/// timer thread per throttle, started at the first update held back and ended when the
/// throttle is dropped.
pub struct Throttle<F: Fn(Progress)> {
    /// The pacing state, shared with the timer thread when there is one.
    paced: Shared<F>,
    /// Starts the timer thread; `None` without one.
    arm: Option<StartTimer<F>>,
    /// The timer thread, once started.
    timer: Option<std::thread::JoinHandle<()>>,
}

/// Starts a throttle's timer thread ([`start_timer`]).
type StartTimer<F> = fn(&Shared<F>) -> Option<std::thread::JoinHandle<()>>;

/// A throttle's state as it and its timer hold it; the condition variable wakes the timer
/// when an update is held back or the throttle is dropped.
type Shared<F> = Arc<(Mutex<Paced<F>>, Condvar)>;

/// A throttle's state, shared with its timer.
struct Paced<F> {
    /// Hands an update on to the interface; called with the state locked, so two
    /// deliveries never overlap.
    deliver: F,
    /// When the last update was delivered; `None` before the first, which goes at once.
    last_sent: Option<Instant>,
    /// The newest update held back, replacing any older one: only the latest counts.
    pending: Option<Progress>,
    /// The throttle was dropped: the timer ends.
    closed: bool,
    /// Timer threads started: at most one.
    timers_started: usize,
}

impl<F: Fn(Progress)> Throttle<F> {
    /// The shortest time between two deliveries: at most 10 per second.
    pub const INTERVAL: Duration = Duration::from_millis(100);

    /// A throttle that calls `deliver` with each update it lets through, and with no
    /// timer: an update held back waits for the next one or for [`Throttle::flush`].
    pub fn new(deliver: F) -> Self {
        Self {
            paced: Arc::new((
                Mutex::new(Paced {
                    deliver,
                    last_sent: None,
                    pending: None,
                    closed: false,
                    timers_started: 0,
                }),
                Condvar::new(),
            )),
            arm: None,
            timer: None,
        }
    }

    /// Delivers `update` now if [`Throttle::INTERVAL`] has passed since the last
    /// delivery; otherwise keeps it (replacing any kept before) for later.
    pub fn push(&mut self, update: Progress) {
        self.push_at(update, Instant::now());
    }

    /// [`Throttle::push`] at time `now`.
    pub fn push_at(&mut self, update: Progress, now: Instant) {
        let (state, wake) = &*self.paced;
        let mut paced = lock(state);
        let due = paced
            .last_sent
            .is_none_or(|sent| now.saturating_duration_since(sent) >= Self::INTERVAL);
        if due {
            paced.pending = None;
            paced.last_sent = Some(now);
            (paced.deliver)(update);
            return;
        }
        let was_empty = paced.pending.replace(update).is_none();
        let Some(arm) = self.arm else {
            return;
        };
        if paced.timers_started == 0 {
            paced.timers_started = 1;
            drop(paced);
            self.timer = arm(&self.paced);
        } else if was_empty {
            wake.notify_one();
        }
    }

    /// Delivers the update held back, if any. Called when the command ends.
    pub fn flush(&mut self) {
        let mut paced = lock(&self.paced.0);
        if let Some(update) = paced.pending.take() {
            paced.last_sent = Some(Instant::now());
            (paced.deliver)(update);
        }
    }

    /// How many timer threads this throttle has started: 0 or 1.
    #[doc(hidden)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn timers_started(&self) -> usize {
        lock(&self.paced.0).timers_started
    }
}

impl<F: Fn(Progress)> Drop for Throttle<F> {
    fn drop(&mut self) {
        lock(&self.paced.0).closed = true;
        self.paced.1.notify_all();
        if let Some(timer) = self.timer.take() {
            let _ = timer.join();
        }
    }
}

impl<F: Fn(Progress) + Send + 'static> Throttle<F> {
    /// [`Throttle::new`] that also delivers the update held back once the interval has
    /// passed, from a timer thread of its own, when no other update came first.
    pub fn trailing(deliver: F) -> Self {
        let mut throttle = Self::new(deliver);
        throttle.arm = Some(start_timer::<F>);
        throttle
    }
}

/// Starts the timer thread of `paced`: until the throttle is dropped, it waits for an
/// update held back and delivers it once its interval has passed, unless it was replaced
/// by a delivery first. Never wakes while nothing is held back. `None` when no thread
/// could start: an update then waits for the next one or for `flush`.
fn start_timer<F: Fn(Progress) + Send + 'static>(
    paced: &Shared<F>,
) -> Option<std::thread::JoinHandle<()>> {
    let shared = paced.clone();
    std::thread::Builder::new()
        .name("memegit-progress".into())
        .spawn(move || {
            let (state, wake) = &*shared;
            let mut paced = lock(state);
            loop {
                if paced.closed {
                    return;
                }
                if paced.pending.is_none() {
                    paced = wake.wait(paced).unwrap_or_else(|e| e.into_inner());
                    continue;
                }
                let now = Instant::now();
                let due = paced
                    .last_sent
                    .map_or(now, |sent| sent + Throttle::<F>::INTERVAL);
                if now < due {
                    paced = wake
                        .wait_timeout(paced, due - now)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                    continue;
                }
                if let Some(update) = paced.pending.take() {
                    paced.last_sent = Some(now);
                    (paced.deliver)(update);
                }
            }
        })
        .ok()
}

/// `mutex` locked, also when a panic poisoned it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every change leaves the state consistent, so one left by a panic is usable.
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

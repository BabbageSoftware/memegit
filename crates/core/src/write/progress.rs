//! Reading Git's progress lines (`Receiving objects:  45% (450/1000)`) and pacing the
//! updates that reach the interface.
//!
//! Git prints progress to standard error, one update per `\r`, when given `--progress`.
//! A line becomes a [`Progress`] only when its phase is one Git itself prints; the
//! phase in the result is this module's own text, never the line's, so nothing a
//! server sends (`remote: …`) reaches the interface unparsed.

use std::sync::{Arc, Mutex, MutexGuard};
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
/// passed when no other update came, so a quiet stretch never shows a stale value.
pub struct Throttle<F: Fn(Progress)> {
    paced: Shared<F>,
    /// Starts the timer that delivers what is held back; `None` without one.
    arm: Option<fn(&Shared<F>)>,
}

/// A throttle's state as it and its timer hold it.
type Shared<F> = Arc<Mutex<Paced<F>>>;

/// A throttle's state, shared with its timer.
struct Paced<F> {
    deliver: F,
    last_sent: Option<Instant>,
    pending: Option<Progress>,
    /// A timer is waiting to deliver `pending`.
    armed: bool,
}

impl<F: Fn(Progress)> Throttle<F> {
    /// The shortest time between two deliveries: at most 10 per second.
    pub const INTERVAL: Duration = Duration::from_millis(100);

    pub fn new(deliver: F) -> Self {
        Self {
            paced: Arc::new(Mutex::new(Paced {
                deliver,
                last_sent: None,
                pending: None,
                armed: false,
            })),
            arm: None,
        }
    }

    /// Delivers `update` now if [`Throttle::INTERVAL`] has passed since the last
    /// delivery; otherwise keeps it (replacing any kept before) for later.
    pub fn push(&mut self, update: Progress) {
        self.push_at(update, Instant::now());
    }

    /// [`Throttle::push`] at time `now`.
    pub fn push_at(&mut self, update: Progress, now: Instant) {
        let mut paced = lock(&self.paced);
        let due = paced
            .last_sent
            .is_none_or(|sent| now.saturating_duration_since(sent) >= Self::INTERVAL);
        if due {
            paced.pending = None;
            paced.last_sent = Some(now);
            (paced.deliver)(update);
            return;
        }
        paced.pending = Some(update);
        if let Some(arm) = self.arm
            && !paced.armed
        {
            paced.armed = true;
            drop(paced);
            arm(&self.paced);
        }
    }

    /// Delivers the update held back, if any. Called when the command ends.
    pub fn flush(&mut self) {
        let mut paced = lock(&self.paced);
        if let Some(update) = paced.pending.take() {
            paced.last_sent = Some(Instant::now());
            (paced.deliver)(update);
        }
    }
}

impl<F: Fn(Progress) + Send + 'static> Throttle<F> {
    /// [`Throttle::new`] that also delivers the update held back once the interval has
    /// passed, on a short-lived thread, when no other update came first.
    pub fn trailing(deliver: F) -> Self {
        Self {
            arm: Some(arm_timer::<F>),
            ..Self::new(deliver)
        }
    }
}

/// Starts a thread that delivers what `paced` holds back once its interval has passed.
fn arm_timer<F: Fn(Progress) + Send + 'static>(paced: &Shared<F>) {
    let paced_for_timer = paced.clone();
    let started = std::thread::Builder::new()
        .name("memegit-progress".into())
        .spawn(move || {
            loop {
                let mut paced = lock(&paced_for_timer);
                let due = paced
                    .last_sent
                    .map_or_else(Instant::now, |sent| sent + Throttle::<F>::INTERVAL);
                let now = Instant::now();
                if now < due {
                    drop(paced);
                    std::thread::sleep(due - now);
                    continue;
                }
                if let Some(update) = paced.pending.take() {
                    paced.last_sent = Some(now);
                    (paced.deliver)(update);
                }
                paced.armed = false;
                return;
            }
        });
    // No thread: the update waits for the next one or for `flush`, as without a timer.
    if started.is_err() {
        lock(paced).armed = false;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every change leaves the state consistent, so one left by a panic is usable.
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

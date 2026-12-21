//! Reading Git's progress lines (`Receiving objects:  45% (450/1000)`) and pacing the
//! updates that reach the interface.
//!
//! Git prints progress to standard error, one update per `\r`, when given `--progress`.
//! A line becomes a [`Progress`] only when its phase is one Git itself prints; the
//! phase in the result is this module's own text, never the line's, so nothing a
//! server sends (`remote: …`) reaches the interface unparsed.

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
/// back is delivered by [`Throttle::flush`], so the last update is never lost.
pub struct Throttle<F: Fn(Progress)> {
    deliver: F,
    last_sent: Option<Instant>,
    pending: Option<Progress>,
}

impl<F: Fn(Progress)> Throttle<F> {
    /// The shortest time between two deliveries: at most 10 per second.
    pub const INTERVAL: Duration = Duration::from_millis(100);

    pub fn new(deliver: F) -> Self {
        Self {
            deliver,
            last_sent: None,
            pending: None,
        }
    }

    /// Delivers `update` now if [`Throttle::INTERVAL`] has passed since the last
    /// delivery; otherwise keeps it (replacing any kept before) for later.
    pub fn push(&mut self, update: Progress) {
        self.push_at(update, Instant::now());
    }

    /// [`Throttle::push`] at time `now`.
    pub fn push_at(&mut self, update: Progress, now: Instant) {
        let due = self
            .last_sent
            .is_none_or(|sent| now.saturating_duration_since(sent) >= Self::INTERVAL);
        if due {
            self.pending = None;
            self.last_sent = Some(now);
            (self.deliver)(update);
        } else {
            self.pending = Some(update);
        }
    }

    /// Delivers the update held back, if any. Called when the command ends.
    pub fn flush(&mut self) {
        if let Some(update) = self.pending.take() {
            self.last_sent = Some(Instant::now());
            (self.deliver)(update);
        }
    }
}

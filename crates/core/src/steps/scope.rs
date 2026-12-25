//! The step a call runs in, carried as a task-local value, so every log entry the call
//! makes (Git commands and in-process lines alike) is tagged with its step, and the
//! step's main command is the first entry its rule accepts.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::oplog::EntryTag;
use crate::write::preview::{self, PreviewKey};

tokio::task_local! {
    static SCOPE: Arc<StepScope>;
}

/// Which entry of a step is its main command.
pub(crate) enum MainRule {
    /// The first Git command that matches one of these templates: the method's
    /// `preview::OPERATIONS` list.
    Keys(Vec<PreviewKey>),
    /// The first entry an undo action records, Git or in-process.
    FirstAction,
}

/// The main command's log entry, as logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MainEntry {
    /// The log entry's number.
    pub seq: u64,
    /// The command as logged, redacted.
    pub command: String,
    /// Its exit code; `None` when the entry has none.
    pub exit_code: Option<i32>,
}

/// One call of a step.
pub(crate) struct StepScope {
    /// The step's number: every log entry of the call is tagged with it.
    pub step: u32,
    /// Which entry becomes the main command.
    rule: MainRule,
    /// Set once an entry has become the main command.
    claimed: AtomicBool,
    /// Set when an undo starts its actions.
    acting: AtomicBool,
    /// Set when an undo stopped before it changed anything.
    unchanged: AtomicBool,
    /// The main command, once noted.
    main: Mutex<Option<MainEntry>>,
    /// A hard reset's read of the changed tracked paths, made by its record in this turn,
    /// for its check to take once, so the turn reads the status once.
    tracked: Mutex<Option<std::collections::BTreeSet<String>>>,
    /// Whether HEAD was on a branch with no commits when the step's record read it, if
    /// the record was made: an unstage uses it in place of reading HEAD again.
    unborn: Mutex<Option<bool>>,
}

impl StepScope {
    /// A call of step `step` whose main command `rule` picks.
    pub(crate) fn new(step: u32, rule: MainRule) -> StepScope {
        StepScope {
            step,
            rule,
            claimed: AtomicBool::new(false),
            acting: AtomicBool::new(false),
            unchanged: AtomicBool::new(false),
            main: Mutex::new(None),
            tracked: Mutex::new(None),
            unborn: Mutex::new(None),
        }
    }

    /// Keeps whether HEAD was unborn when the record read it, in this turn.
    pub(crate) fn keep_unborn(&self, unborn: Option<bool>) {
        *self.unborn.lock().unwrap_or_else(|e| e.into_inner()) = unborn;
    }

    /// Whether HEAD was unborn when the step's record read it, in this turn.
    pub(crate) fn unborn(&self) -> Option<bool> {
        *self.unborn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Keeps the record's read of the changed tracked paths for the call's check.
    pub(crate) fn keep_tracked(&self, tracked: Option<std::collections::BTreeSet<String>>) {
        *self.tracked.lock().unwrap_or_else(|e| e.into_inner()) = tracked;
    }

    /// The record's read of the changed tracked paths, once.
    pub(crate) fn take_tracked(&self) -> Option<std::collections::BTreeSet<String>> {
        self.tracked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    /// A call that joins step `step`, whose main command was chosen already.
    pub(crate) fn joined(step: u32) -> StepScope {
        let scope = StepScope::new(step, MainRule::FirstAction);
        scope.claimed.store(true, Ordering::SeqCst);
        scope
    }

    /// The undo's actions start: under [`MainRule::FirstAction`], the next entry an
    /// action records is the main command.
    pub(crate) fn start_actions(&self) {
        self.acting.store(true, Ordering::SeqCst);
    }

    /// The undo stopped before it changed anything: refused by its checks, or its first
    /// action failed before its first change.
    pub(crate) fn mark_unchanged(&self) {
        self.unchanged.store(true, Ordering::SeqCst);
    }

    /// Whether [`StepScope::mark_unchanged`] was called.
    pub(crate) fn unchanged(&self) -> bool {
        self.unchanged.load(Ordering::SeqCst)
    }

    /// The main command, once there is one.
    pub(crate) fn main(&self) -> Option<MainEntry> {
        self.main.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Claims the main command for the entry being recorded when `eligible`.
    fn claim(&self, eligible: bool) -> bool {
        eligible && !self.claimed.swap(true, Ordering::SeqCst)
    }
}

/// Runs `call` as one call of the step `scope` describes.
pub(crate) async fn with<F: Future>(scope: Arc<StepScope>, call: F) -> F::Output {
    SCOPE.scope(scope, call).await
}

/// The scope of the running call, if it is in one.
pub(crate) fn current() -> Option<Arc<StepScope>> {
    SCOPE.try_with(Arc::clone).ok()
}

/// The tag of a Git command logged as `display` in repository `repo`.
pub(crate) fn tag_command(repo: Option<u32>, display: &str) -> EntryTag {
    tag(repo, |scope| match scope.rule {
        MainRule::Keys(ref keys) => keys
            .iter()
            .any(|key| preview::matches(key.template(), display)),
        MainRule::FirstAction => scope.acting.load(Ordering::SeqCst),
    })
}

/// The tag of an in-process line in repository `repo`; `action`: one of an undo's
/// actions.
pub(crate) fn tag_line(repo: Option<u32>, action: bool) -> EntryTag {
    tag(repo, |scope| {
        action && matches!(scope.rule, MainRule::FirstAction) && scope.acting.load(Ordering::SeqCst)
    })
}

/// The tag of an entry in repository `repo`: the running call's step, if any, and whether
/// the entry is its main command (`eligible` says whether it may be; the first that may
/// is).
fn tag(repo: Option<u32>, eligible: impl FnOnce(&StepScope) -> bool) -> EntryTag {
    SCOPE
        .try_with(|scope| EntryTag {
            repo,
            step: Some(scope.step),
            main: scope.claim(eligible(scope)),
        })
        .unwrap_or(EntryTag {
            repo,
            step: None,
            main: false,
        })
}

/// Notes the entry just recorded as the main command of the running call's step.
pub(crate) fn note_main(seq: u64, command: String, exit_code: Option<i32>) {
    let _ = SCOPE.try_with(|scope| {
        *scope.main.lock().unwrap_or_else(|e| e.into_inner()) = Some(MainEntry {
            seq,
            command,
            exit_code,
        });
    });
}

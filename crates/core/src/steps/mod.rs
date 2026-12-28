//! Steps: every write the person starts is one step in the repository's timeline of the
//! newest [`MAX_STEPS`], and the newest step that can be undone is what Cmd+Z means.
//!
//! The types here are sent to the interface. The timeline itself lives in the
//! repository's [`RepoWriter`](crate::write::RepoWriter), which exists once per open tab,
//! so the steps end with the tab. Every public write method goes through one wrapper
//! (`RepoWriter::step`, in `wrap.rs`) that records what the kind can change, runs the
//! method, records again and files the step; undo is a generic engine (`engine.rs`) that
//! runs a per-kind planner (`refs.rs`, `files.rs`, `mixed.rs`).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::read::status::OpKind;

pub(crate) mod engine;
#[doc(hidden)]
pub mod files;
#[doc(hidden)]
pub mod mixed;
pub(crate) mod record;
#[doc(hidden)]
pub mod refs;
pub(crate) mod remotes;
pub(crate) mod scope;
pub(crate) mod spec;
pub(crate) mod submodules;
mod upstreams;
mod worktrees;
mod wrap;

#[cfg(any(test, feature = "test-support"))]
pub use engine::kinds_with_a_planner;
#[cfg(any(test, feature = "test-support"))]
pub use spec::step_lists;

use engine::Remaining;
use record::{Record, UndoStore};
use scope::MainEntry;
use spec::StepSpec;

/// How many steps a repository keeps; older ones are dropped.
pub const MAX_STEPS: usize = 30;
/// The most file content one step copies, in bytes; above it the step cannot be undone.
pub const MAX_COPY_BYTES: u64 = 256 * 1024 * 1024;
/// The most files one step copies; above it the step cannot be undone.
pub const MAX_COPY_FILES: u32 = 5_000;
/// Where undo keeps its index copies, relative to the worktree's git directory.
pub const UNDO_DIR: &str = "perseus/undo";
/// Where the app kept them before its rename (memegit, up to 0.2.2): only swept of what
/// ended processes left (`UndoStore::sweep`), never written.
pub(crate) const OLD_UNDO_DIR: &str = "memegit/undo";
/// Who ended an open operation the app did not see end.
pub(crate) const ANOTHER_PROGRAM: &str = "another program";

/// What kind of write a step is.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq, Hash)]
// For the test that every kind is listed once, which reads kinds by their index.
#[cfg_attr(test, derive(serde::Deserialize))]
pub enum StepKind {
    /// Paths staged (`stage`); undone by putting the index copy back.
    Stage,
    /// Paths unstaged (`unstage`); undone by putting the index copy back.
    Unstage,
    /// Lines of one file staged (`stage_lines`); undone by putting the index copy back.
    StageLines,
    /// Lines of one file unstaged (`unstage_lines`); undone by putting the index copy back.
    UnstageLines,
    /// A new commit (`commit`); undone by moving the branch back, the changes staged.
    Commit,
    /// The last commit amended (`commit` with amend); undone by moving the branch back.
    Amend,
    /// A branch created, and switched to when asked (`branch_create`).
    BranchCreate,
    /// HEAD switched to a branch (`branch_switch`, `remote_branch_switch`).
    Switch,
    /// HEAD detached at a commit (`checkout_detached`).
    CheckoutDetached,
    /// A local branch renamed (`branch_rename`).
    BranchRename,
    /// A local branch deleted (`branch_delete`, `flow_delete`). Refused when what undo
    /// needs could not be kept: its confirmation may promise undo.
    BranchDelete,
    /// A branch's upstream set (`set_upstream`).
    SetUpstream,
    /// A branch's upstream removed (`unset_upstream`).
    UnsetUpstream,
    /// The first remote's branches made the upstreams of the same-named local branches
    /// that had none (`match_upstreams`).
    MatchUpstreams,
    /// A merge into HEAD's branch (`merge`, `flow_merge`); may stop and leave the merge
    /// open.
    Merge,
    /// A pull of HEAD's branch (`pull`); may stop and leave a merge or rebase open.
    Pull,
    // A fast-forward of a branch that is not checked out (`pull_branch`).
    /// A fast-forward of a branch that is not checked out (`pull_branch`); what was
    /// fetched stays when it is undone.
    PullBranch,
    /// A rebase of HEAD's branch, plain or interactive (`rebase`, `rebase_interactive`).
    Rebase,
    /// One commit or a run of commits cherry-picked (`cherry_pick`, `cherry_pick_run`).
    CherryPick,
    /// A commit reverted (`revert`).
    Revert,
    /// A soft reset (`reset`): only the branch moves.
    ResetSoft,
    /// A mixed reset (`reset`): the branch and the staging area move.
    ResetMixed,
    /// A hard reset (`reset`): the branch, the staging area and the files move. Its
    /// confirmation may promise undo, so the write is refused when recording fails (an
    /// I/O error, or a copy that outgrew the confirmation's promise); a copy over the limit
    /// without a promise only makes the step not undoable.
    ResetHard,
    /// Changes discarded (`discard`); the content it overwrites or removes is copied first.
    /// Refused when that copy could not be kept, only when its confirmation promised undo.
    Discard,
    /// Changes stashed (`stash_save`).
    StashSave,
    /// A stash entry applied (`stash_apply`).
    StashApply,
    /// A stash entry applied and dropped (`stash_pop`).
    StashPop,
    /// A stash entry dropped (`stash_drop`); undone by storing it again as the newest.
    /// Refused when what undo needs could not be kept: its confirmation may promise undo.
    StashDrop,
    /// A conflicted file resolved with our side (`conflict_take`).
    TakeOurs,
    /// A conflicted file resolved with their side (`conflict_take`).
    TakeTheirs,
    /// A conflicted file marked resolved (`conflict_mark_resolved`).
    MarkResolved,
    /// A conflicted file resolved in the external merge tool (`conflict_merge_tool`).
    MergeTool,
    /// An open operation continued (`op_continue`): joins the operation's open step.
    Continue,
    /// A commit of an open operation skipped (`op_skip`): joins the operation's open step.
    Skip,
    /// An open operation aborted (`op_abort`): joins and closes the operation's open step.
    Abort,
    /// A fetch (`fetch_all`, `fetch_remote`, `pr_fetch`): never undone. A fetch of remotes,
    /// or one that failed, is filed as nothing to undo; a pull request's head fetched into
    /// `pr/N` makes or moves that branch, and once it succeeded is filed as
    /// `FetchedPullRequest`.
    Fetch,
    /// A push of a branch or a tag (`push`, `push_tag`). Once it succeeded it has left
    /// this machine and hides the steps below it from Cmd+Z, except a partly undone one,
    /// whose undo can still be finished. A push that failed is filed as nothing to undo
    /// and blocks nothing.
    Push,
    /// A branch deleted on a remote (`delete_remote_branch`).
    DeleteRemoteBranch,
    /// A remote added (`remote_add`); undone by removing it.
    RemoteAdd,
    /// The active remote chosen (`remote_set_active`): the `perseus.activeRemote` setting.
    RemoteSetActive,
    /// A remote renamed (`remote_rename`).
    RemoteRename,
    /// A remote's address changed (`remote_set_address`).
    RemoteSetAddress,
    /// A remote removed (`remote_remove`). Its confirmation may promise undo, so the write
    /// is refused when what undo needs could not be kept (an I/O failure); a setting that
    /// may hold a secret is not a failure: the step is filed as not undoable.
    RemoteRemove,
    /// A linked worktree added (`worktree_add`).
    WorktreeAdd,
    /// A linked worktree removed (`worktree_remove`); its uncommitted files do not come
    /// back on undo.
    WorktreeRemove,
    /// Git flow set up (`flow_setup`): changed again in the Git flow settings, never
    /// undone.
    FlowSetup,
    /// An annotated tag (`tag_create`).
    Tag,
    /// A pull request merged on GitHub (`pr_merge_record`): nothing local changes.
    PullRequestMerge,
    /// An undo, or the finish of a partly undone one (`undo_run`); it cannot be undone.
    Undo,
}

/// Why a step cannot be undone.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum CannotUndo {
    /// A push, or a branch deleted on a remote: it left this machine.
    LeftThisMachine,
    /// A fetch, or a step that failed and changed nothing.
    NothingToUndo,
    /// An undo cannot be undone.
    UndoOfUndo,
    /// Made while the operation ran, which has finished since.
    PartOfFinished(OpKind),
    /// The operation was aborted.
    Aborted(OpKind),
    /// The operation the step started was ended by another step (or another program).
    /// `title`: that step's title, or `another program`.
    EndedBy {
        /// The title of the step that ended the operation, or `another program`.
        title: String,
    },
    /// Made while an operation was in progress.
    MadeDuringOperation(OpKind),
    /// A continue, skip or abort of an operation that was not started in the app.
    NotStartedHere(OpKind),
    /// The content to copy was larger than [`MAX_COPY_BYTES`]. `megabytes`: the bytes
    /// counted, rounded up to whole MiB: every file's size when the sizes are over the
    /// limit; when files grew after they were sized, what was read until the limit was
    /// passed.
    TooLarge {
        /// The bytes counted, rounded up to whole MiB.
        megabytes: u32,
    },
    /// The content to copy was more files than [`MAX_COPY_FILES`]. `files`: how many.
    TooManyFiles {
        /// The files and links counted for the copy.
        files: u32,
    },
    /// Apply or pop on top of uncommitted changes.
    UncommittedChanges,
    /// Git removed an object the undo needs.
    DataGone,
    /// Sparse checkout, split index, or a kind with no undo.
    NotSupported,
    /// What undo needs could not be kept (an I/O failure in the git directory).
    NoCopy,
    /// A remote's address (or another of its settings) held a password or a token, so it
    /// was not kept: a change of address or a removal of the remote. Said in words that do
    /// not name the address, since the secret may be in any setting.
    AddressHeldPassword,
    /// Set up git flow: its settings are changed in the Git flow settings dialog, not
    /// undone.
    ChangedInSettings,
    /// The remote's name is outside GitPerseus's name rule (Git allows `team/fork`), so the
    /// step kept no name to undo it by.
    NameOutsideRule,
    /// A setting of the remote, or of a branch tracking it, is not text, so it could not
    /// be kept as it is.
    SettingNotText,
    /// A branch's earlier upstream (`branch.<b>.remote` / `.merge`) failed the shape rule
    /// (a listed-name shape or `.`; `refs/heads/NAME`), so it was not kept.
    UpstreamNotKept,
    /// A merge on GitHub: it was done there, not in this repository.
    OnGithub,
    /// Its undo stopped half-way, the checks to finish it could not be captured, and the
    /// person dropped it.
    Dropped,
    /// A pull request's head fetched into its own branch (`pr/N`): the branch is deleted
    /// by hand, not undone.
    FetchedPullRequest,
}

/// Where a step stands.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum UndoState {
    /// It can be undone: Cmd+Z undoes it once it is the target, with no newer step Cmd+Z
    /// can act on (one that can be undone or finished) and no block above it.
    CanBeUndone,
    /// Undone by a later `Undo` step; never offered again.
    Undone,
    /// An undo stopped half-way; it can be finished.
    PartlyUndone,
    /// The open step of an operation that stopped and is not finished.
    InProgress(OpKind),
    /// It cannot be undone, for the reason given; this state never changes back.
    Cannot(CannotUndo),
}

/// Why a step that can be undone is not what Cmd+Z means now.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum Wait {
    /// A newer step comes first.
    StepAbove,
    /// A push above it: everything before it is published.
    Push,
    /// An operation in progress above it.
    Operation(OpKind),
}

/// What stops Cmd+Z.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum Block {
    /// A push: everything before it is published.
    Push,
    /// The open step of an operation that stopped and is not finished.
    Operation(OpKind),
}

/// What Cmd+Z means now.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum UndoTarget {
    /// The step Cmd+Z undoes, or whose undo it finishes.
    Step {
        /// The step's number.
        number: u32,
        /// The step's title.
        title: String,
        /// The step is partly undone: Cmd+Z finishes its undo.
        finish: bool,
        /// The first command (or in-process action, in words) the undo would run;
        /// `None` when the undo would be refused.
        first_command: Option<String>,
    },
    /// A step that blocks Cmd+Z, with nothing below it that may be finished.
    Blocked {
        /// The blocking step's number.
        number: u32,
        /// What it is.
        block: Block,
    },
    /// No kept step can be undone.
    Nothing {
        /// Older steps were dropped by the limit.
        older: bool,
    },
}

/// One step, as the interface shows it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct StepInfo {
    /// The step's number in this tab's timeline, counted from 1; never used twice (an
    /// undo that changed nothing uses up its number without a step).
    pub number: u32,
    /// What kind of write it is.
    pub kind: StepKind,
    /// The step's title, made by `spec::title` from its arguments and from where HEAD was
    /// when it started.
    pub title: String,
    /// Milliseconds since the Unix epoch. A plain TypeScript `number`: never near 2^53.
    #[specta(type = i32)]
    pub started_ms: i64,
    /// The sum of the wall time of every call in the step.
    pub duration_ms: u32,
    /// The last call in the step succeeded.
    pub ok: bool,
    /// The `seq` of the main command's log entry.
    pub main_entry: Option<u32>,
    /// The main command's text, as logged.
    pub main_command: Option<String>,
    /// The main command's exit code, as logged; `None` when the entry holds none.
    pub main_exit_code: Option<i32>,
    /// Where the step stands for undo.
    pub undo: UndoState,
    /// What a step that can be undone or finished waits for when it is not the target (a
    /// newer step, a push or an open operation above it); `None` for the target and for
    /// every step in any other state.
    pub waiting: Option<Wait>,
}

/// A repository's steps, newest first, and what Cmd+Z means.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct StepList {
    /// Every kept step, newest first.
    pub steps: Vec<StepInfo>,
    /// What Cmd+Z means now, with the first command its undo would run.
    pub target: UndoTarget,
}

/// One line of what an undo puts back, with the paths it names.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct UndoLine {
    /// The line, in the app's own words.
    pub text: String,
    /// The paths the line names, listed under it; empty for most lines.
    pub paths: Vec<String>,
}

/// What undoing the step Cmd+Z means would do, or why it cannot be done.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct UndoPlan {
    /// The step the plan is for; `None` when no step can be undone (nothing to undo, or
    /// Cmd+Z blocked).
    pub step: Option<u32>,
    /// `Undo: <title>` or `Finish undo: <title>`.
    pub title: Option<String>,
    /// What the undo puts back, in words; empty when it is refused.
    pub lines: Vec<UndoLine>,
    /// The Git commands, filled in, and the in-process actions in words.
    pub commands: Vec<String>,
    /// Why the undo cannot be done now; `None` when every check passed.
    pub refusal: Option<String>,
    /// The refusal is of a partly undone step whose checks cannot be captured: the person
    /// may drop it (`undo_drop`).
    pub droppable: bool,
    /// For a droppable step: the paths whose saved content it has not put back yet, which
    /// a drop gives up.
    pub gives_up: Vec<String>,
    /// For a droppable step: it still holds a saved staging area it has not put back,
    /// which a drop gives up.
    pub gives_up_staging: bool,
}

/// An undo that was done.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct UndoDone {
    /// The undone step's title.
    pub title: String,
    /// An undone commit's message, for the commit box.
    pub commit_message: Option<String>,
    /// The worktree an undo of `Add worktree` removed, as listed when added: its tab is
    /// closed, as after a removal.
    pub removed_worktree: Option<String>,
    /// The branch an undo of a rename named back: set only when the undone step was a
    /// branch rename.
    pub renamed_branch: Option<RenamedBranch>,
}

/// A local branch that changed its name.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct RenamedBranch {
    /// The name it had: for an undo, the name the step gave it.
    pub from: String,
    /// The name it has now: for an undo, the name it had before the step.
    pub to: String,
}

/// A write a confirmation asks about before it runs.
#[derive(Deserialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum CoverRequest {
    /// A discard of `paths`, as the confirmation names them. Its promise covers a discard
    /// of the same paths or of fewer, matched as given (`files::promise_covers`); a folder
    /// entry may hold more files when the discard runs than when the confirmation asked.
    Discard {
        /// The paths the confirmation names.
        paths: Vec<String>,
    },
    /// A hard reset to the commit whose full id is `oid`. Its promise covers a hard reset
    /// to that same id only.
    ResetHard {
        /// The full id of the commit the hard reset goes to.
        oid: String,
    },
    /// A write that changes references or settings only: answered undoable unless an
    /// operation is in progress or undo is not supported here. No write redeems its answer
    /// (`files::promise_covers` matches only a discard or a hard reset).
    References,
}

/// Whether the write asked about will be undoable, and if not, why.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct Cover {
    /// The write will be undoable; a yes is kept as a promise for that write.
    pub undoable: bool,
    /// Why not; `None` when undoable, and when a hard reset will itself be refused (a
    /// folder holding files where a tracked file was), so there is nothing to promise.
    pub reason: Option<CannotUndo>,
}

/// One kept step.
pub(crate) struct Step {
    /// See `StepInfo::number`.
    pub number: u32,
    /// What kind of write it is.
    pub kind: StepKind,
    /// See `StepInfo::title`.
    pub title: String,
    /// What the step was a call of: the planner reads its arguments.
    pub spec: StepSpec,
    /// When the step started, in milliseconds since the Unix epoch.
    pub started_ms: i64,
    /// The wall time of every call in the step, summed.
    pub duration_ms: u32,
    /// The last call in the step succeeded.
    pub ok: bool,
    /// The main command's log entry, once one was logged.
    pub main: Option<MainEntry>,
    /// Where the step stands for undo.
    pub undo: UndoState,
    /// What the step recorded before its write. Every up-front check of its undo compares
    /// with the two records; a finish compares with what its guards captured at the stop
    /// (or, through the late checks, with the records and the undo's own known states).
    /// None takes the repository as it is when the check runs as its baseline.
    pub before: Arc<Record>,
    /// What the step recorded after its write: what an undo expects to find. Taken again
    /// when a continue, skip or abort joins the step, or a commit ends its operation.
    /// Dropping the last reference to a record deletes its index copy file
    /// (`files::IndexCopy`).
    pub after: Arc<Record>,
    /// The step depends on unreachable objects that an automatic gc could remove.
    pub holds_gc: bool,
    /// A partly undone step's actions still to run (the failed one first), with its
    /// lines and an undone commit's message.
    pub remaining: Option<Arc<Remaining>>,
}

impl Step {
    /// Whether Cmd+Z can act on it: it can be undone, or its undo can be finished.
    fn undoable(&self) -> bool {
        matches!(self.undo, UndoState::CanBeUndone | UndoState::PartlyUndone)
    }

    /// What this step blocks below it, if anything.
    fn blocks(&self) -> Option<Block> {
        match &self.undo {
            UndoState::InProgress(k) => Some(Block::Operation(*k)),
            UndoState::Cannot(CannotUndo::LeftThisMachine) if self.kind == StepKind::Push => {
                Some(Block::Push)
            }
            _ => None,
        }
    }

    /// The step as the interface shows it; `waiting`: what it waits for, if anything.
    fn info(&self, waiting: Option<Wait>) -> StepInfo {
        StepInfo {
            number: self.number,
            kind: self.kind,
            title: self.title.clone(),
            started_ms: self.started_ms,
            duration_ms: self.duration_ms,
            ok: self.ok,
            main_entry: self
                .main
                .as_ref()
                .map(|m| u32::try_from(m.seq).unwrap_or(u32::MAX)),
            main_command: self.main.as_ref().map(|m| m.command.clone()),
            main_exit_code: self.main.as_ref().and_then(|m| m.exit_code),
            undo: self.undo.clone(),
            waiting,
        }
    }
}

/// A repository's steps, oldest first.
#[derive(Default)]
pub(crate) struct Timeline {
    /// The kept steps, oldest first: at most `MAX_STEPS`, except while open or partly
    /// undone steps, which are never dropped, push the count past it.
    steps: VecDeque<Step>,
    /// The number of the newest step filed (0 before the first).
    last: u32,
    /// Steps were dropped by the limit.
    dropped: bool,
}

impl Timeline {
    /// The number the next step gets.
    pub(crate) fn next_number(&self) -> u32 {
        self.last + 1
    }

    /// Step `number`, if it is kept.
    pub(crate) fn get(&self, number: u32) -> Option<&Step> {
        self.steps.iter().find(|s| s.number == number)
    }

    /// Step `number`, to change, if it is kept.
    pub(crate) fn get_mut(&mut self, number: u32) -> Option<&mut Step> {
        self.steps.iter_mut().find(|s| s.number == number)
    }

    /// The open step: the one whose operation stopped and has not ended.
    pub(crate) fn open(&self) -> Option<(u32, OpKind)> {
        self.steps.iter().find_map(|s| match s.undo {
            UndoState::InProgress(k) => Some((s.number, k)),
            _ => None,
        })
    }

    /// Whether the app's Git commands must keep automatic gc off: a kept step that
    /// depends on unreachable objects can still be undone. Not held for a step still in
    /// progress (its operation open), nor during the commands of the step that makes those
    /// objects: in normal configurations the reflogs keep them and Git's two-week prune
    /// age covers fresh ones, and should a gc remove one anyway, the undo's check refuses
    /// as "the data is gone" rather than undo part of the step.
    ///
    /// What is held is not an object but a setting: while a step with the flag can be
    /// undone or finished, every Git command this app runs through the repository's write
    /// turn (`WriteTurn::run_as`) gets `gc.auto=0` and `maintenance.auto=false`. A gc or
    /// maintenance run by another program, by hand or on Git's own schedule is never held.
    /// Which kinds set the flag is `refs::holds_gc`. Not among them: the content blobs a
    /// discard or a conflict step (take ours, take theirs, merge tool) saves, and blobs
    /// named only by an index copy (stage, unstage, stage or unstage lines, mark resolved,
    /// stash apply); they rely on Git's prune age alone.
    pub(crate) fn holds_gc(&self) -> bool {
        self.steps.iter().any(|s| s.holds_gc && s.undoable())
    }

    /// What Cmd+Z means, without its first command: the newest step that can be undone
    /// or finished. Work done after an undo stopped half-way is therefore undone first,
    /// newest first, and then the finish is offered: the guards of the half-done undo
    /// were captured before that work and pass again once it is undone. A step that
    /// blocks (a push, an open operation) hides the steps that can be undone below it,
    /// except a partly undone one: finishing only completes work already half done, and
    /// its guards still check every action, so the target is then its finish.
    pub(crate) fn target(&self) -> UndoTarget {
        let act_on = |step: &Step| UndoTarget::Step {
            number: step.number,
            title: step.title.clone(),
            finish: step.undo == UndoState::PartlyUndone,
            first_command: None,
        };
        for (i, step) in self.steps.iter().enumerate().rev() {
            if let Some(block) = step.blocks() {
                return match self
                    .steps
                    .iter()
                    .take(i)
                    .rev()
                    .find(|s| s.undo == UndoState::PartlyUndone)
                {
                    Some(partly) => act_on(partly),
                    None => UndoTarget::Blocked {
                        number: step.number,
                        block,
                    },
                };
            }
            if step.undoable() {
                return act_on(step);
            }
        }
        UndoTarget::Nothing {
            older: self.dropped,
        }
    }

    /// Every kept step, newest first, each that can be undone but is not the target
    /// with what it waits for.
    pub(crate) fn infos(&self) -> Vec<StepInfo> {
        let target = match self.target() {
            UndoTarget::Step { number, .. } => Some(number),
            _ => None,
        };
        let mut above: Option<Wait> = None;
        let mut infos = Vec::with_capacity(self.steps.len());
        for step in self.steps.iter().rev() {
            let waiting = (step.undoable() && target != Some(step.number))
                .then(|| above.clone().unwrap_or(Wait::StepAbove));
            infos.push(step.info(waiting));
            match step.blocks() {
                Some(Block::Push) => above = Some(Wait::Push),
                Some(Block::Operation(k)) => above = Some(Wait::Operation(k)),
                None => {}
            }
        }
        infos
    }

    /// Uses up number `number` without filing a step: an undo that changed nothing. Its
    /// log entries then belong to no kept step, as a dropped step's do.
    pub(crate) fn skip(&mut self, number: u32) {
        self.last = number;
    }

    /// Adds `step`, the newest.
    pub(crate) fn file(&mut self, step: Step) {
        self.last = step.number;
        self.steps.push_back(step);
    }

    /// The operation `kind` ended: each step made while it was in progress that could
    /// still be undone cannot be any more.
    pub(crate) fn operation_ended(&mut self, kind: OpKind, aborted: bool) {
        for step in &mut self.steps {
            if step.undo == UndoState::CanBeUndone && step.before.in_progress == Some(kind) {
                step.undo = UndoState::Cannot(if aborted {
                    CannotUndo::Aborted(kind)
                } else {
                    CannotUndo::PartOfFinished(kind)
                });
            }
        }
    }

    /// Each operation that steps which can still be undone were made during, and that is
    /// not in progress `now`, ended outside the app: those steps cannot be undone any
    /// more. Returns whether any step changed.
    pub(crate) fn operations_ended_outside(&mut self, now: Option<OpKind>) -> bool {
        let ended: Vec<OpKind> = self
            .steps
            .iter()
            .filter(|s| s.undo == UndoState::CanBeUndone)
            .filter_map(|s| s.before.in_progress)
            .filter(|k| now != Some(*k))
            .collect();
        for &kind in &ended {
            self.operation_ended(kind, false);
        }
        !ended.is_empty()
    }

    /// The operations that are no longer in progress `now` ended outside the app: the open
    /// step of one closes as ended by another program, and the steps made during one that
    /// could still be undone cannot be any more. Returns whether any step changed.
    pub(crate) fn close_ended_outside(&mut self, now: Option<OpKind>) -> bool {
        let closed = match self.open() {
            Some((open, kind)) if now != Some(kind) => {
                if let Some(step) = self.get_mut(open) {
                    step.undo = UndoState::Cannot(CannotUndo::EndedBy {
                        title: ANOTHER_PROGRAM.into(),
                    });
                }
                self.operation_ended(kind, false);
                true
            }
            _ => false,
        };
        // So did one that steps made during it, with no open step, still wait on.
        self.operations_ended_outside(now) || closed
    }

    /// Drops the oldest steps over [`MAX_STEPS`], never an open or partly undone one;
    /// returns the numbers dropped.
    pub(crate) fn drop_over_limit(&mut self) -> Vec<u32> {
        let mut gone = Vec::new();
        while self.steps.len() > MAX_STEPS {
            let Some(at) = self.steps.iter().position(|s| {
                !matches!(s.undo, UndoState::InProgress(_) | UndoState::PartlyUndone)
            }) else {
                break;
            };
            if let Some(step) = self.steps.remove(at) {
                gone.push(step.number);
            }
            self.dropped = true;
        }
        gone
    }
}

/// Who hears which submodules a step left behind ([`Steps::behind_listener`]): shared, so
/// a look running after the write holds it only weakly.
pub(crate) type BehindListener = Arc<dyn Fn(Vec<String>) + Send + Sync>;

/// What a [`RepoWriter`](crate::write::RepoWriter) keeps for its steps.
pub(crate) struct Steps {
    /// The timeline: lock it through `Steps::timeline`.
    timeline: Mutex<Timeline>,
    /// This writer's undo folder (index copies) and the promises confirmations made.
    pub(crate) store: Arc<UndoStore>,
    /// Called after the timeline changes, never with the timeline lock held; callers free
    /// the write turn first, except a write refused before it runs, which calls it while
    /// it still holds the turn. Set once (`RepoWriter::on_steps_changed`).
    listener: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Called with the paths of the submodules a step left behind (see [`submodules`]).
    /// Set once (`RepoWriter::on_submodules_left_behind`); with none set nothing is looked at.
    pub(crate) behind_listener: OnceLock<BehindListener>,
    /// HEAD moves the steps of the write holding the turn made, before and after each,
    /// looked at once the turn is freed (`RepoWriter::tell_left_behind`). Cleared when a
    /// turn is taken, so a move a dropped or panicked write left is never told by another.
    pub(crate) behind_pending: Mutex<Vec<(record::HeadRecord, record::HeadRecord)>>,
    /// The looks for submodules left behind that may still run, for tests to wait on.
    pub(crate) behind_looks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The time the newest step's before and after records took.
    last_cost: Mutex<Option<Duration>>,
    /// How many times a timeline read ran the target's planner: see
    /// [`Steps::first_command`].
    #[cfg(any(test, feature = "test-support"))]
    planner_runs: std::sync::atomic::AtomicU32,
    /// A change made inside a write's turn, for the write to tell once it is free.
    pending: std::sync::atomic::AtomicBool,
    /// Bumped each time the listener is told the timeline changed.
    generation: std::sync::atomic::AtomicU64,
    /// The target's first command as a timeline read last found it: the generation it was
    /// found in, the target's number, and the command.
    first_command: Mutex<Option<(u64, u32, Option<String>)>>,
}

impl Steps {
    /// No steps yet, with an undo folder of this writer's own under `git_dir`.
    pub(crate) fn new(git_dir: &Path) -> Steps {
        Steps {
            timeline: Mutex::new(Timeline::default()),
            store: Arc::new(UndoStore::new(git_dir)),
            listener: OnceLock::new(),
            behind_listener: OnceLock::new(),
            behind_pending: Mutex::new(Vec::new()),
            behind_looks: Mutex::new(Vec::new()),
            last_cost: Mutex::new(None),
            #[cfg(any(test, feature = "test-support"))]
            planner_runs: std::sync::atomic::AtomicU32::new(0),
            pending: std::sync::atomic::AtomicBool::new(false),
            generation: std::sync::atomic::AtomicU64::new(0),
            first_command: Mutex::new(None),
        }
    }

    /// The first command of the undo of target step `number`, as shown in the timeline:
    /// found by `find` (which runs the step's planner) once per change of the timeline,
    /// not on every read, so reading the timeline does not run a planner each time. Only
    /// shown; the undo itself runs every check again.
    pub(crate) fn first_command(
        &self,
        number: u32,
        find: impl FnOnce() -> Option<String>,
    ) -> Option<String> {
        use std::sync::atomic::Ordering;
        let generation = self.generation.load(Ordering::SeqCst);
        {
            let cached = self.first_command.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((g, n, command)) = cached.as_ref()
                && *g == generation
                && *n == number
            {
                return command.clone();
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        self.planner_runs.fetch_add(1, Ordering::SeqCst);
        let command = find();
        *self.first_command.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((generation, number, command.clone()));
        command
    }

    /// See [`Steps::first_command`].
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn planner_runs(&self) -> u32 {
        self.planner_runs.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The timeline, locked. Never held across an await or while the listener runs.
    pub(crate) fn timeline(&self) -> MutexGuard<'_, Timeline> {
        // Steps are replaced whole or changed field by field; one left by a panic is
        // still consistent enough to show.
        self.timeline.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// See `Timeline::holds_gc`: asked by every Git command run through this
    /// repository's write turn.
    pub(crate) fn holds_gc(&self) -> bool {
        self.timeline().holds_gc()
    }

    /// Sets the listener once; later calls are ignored.
    pub(crate) fn set_listener(&self, listener: Box<dyn Fn() + Send + Sync>) {
        let _ = self.listener.set(listener);
    }

    /// Tells the listener the timeline changed. Call with no lock held.
    pub(crate) fn notify(&self) {
        self.pending
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(listener) = self.listener.get() {
            listener();
        }
    }

    /// Notes a change made inside a write's turn: the write tells the listener when it
    /// frees the turn ([`Steps::notify`] there covers it), never while it holds it, except
    /// a write refused before it runs, which tells it while it still holds the turn.
    pub(crate) fn mark_pending(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.pending
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// Whether a change is waiting to be told; clears it.
    pub(crate) fn take_pending(&self) -> bool {
        self.pending
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    /// Keeps the time the newest step's records took.
    pub(crate) fn set_last_cost(&self, cost: Duration) {
        *self.last_cost.lock().unwrap_or_else(|e| e.into_inner()) = Some(cost);
    }

    /// Tests and the bench: the time the newest step's records took.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn last_cost(&self) -> Option<Duration> {
        *self.last_cost.lock().unwrap_or_else(|e| e.into_inner())
    }
}

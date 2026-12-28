//! The undo engine: finds the step Cmd+Z means, runs the generic checks and the kind's
//! planner, runs every action's check, and runs the actions in order, inside the turn of
//! an `Undo` step. Planners live in `refs.rs`, `files.rs` and `mixed.rs`; each returns
//! guarded actions, and nothing here knows what a kind's undo does.
//!
//! The Git commands an undo runs (`update-ref`, `reset --keep`, `switch`, `branch`,
//! `stash`, `remote`, `config`, `symbolic-ref`, `restore`, `worktree`) go through the write
//! turn and are logged (a command that puts a stored value back is logged with the value
//! as `<value>`); its own writes (the index through `index.lock`, file bytes, links,
//! the executable bit, removals) are in-process work built in `files.rs`.

use std::sync::Arc;

use crate::read::status::{GitStatus, OpKind, in_progress};
use crate::steps::record::{HeadRecord, Record, unsupported};
use crate::steps::spec::{StepArgs, StepSpec};
use crate::steps::{
    Block, CannotUndo, Cover, CoverRequest, MAX_COPY_FILES, RenamedBranch, StepKind, StepList,
    UndoDone, UndoLine, UndoPlan, UndoState, UndoTarget, files, mixed, refs, scope,
};
use crate::write::history_ops::op_name;
use crate::write::runner::display_command;
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result, platform};

/// An action's check, on the repository as it is when it runs: `Ok` when what the action
/// would overwrite is still what the step left. Every check of an undo runs up front, in
/// `prepare`, before the first action; none runs between actions, so in an undo of
/// several actions a later action's check is as old as the actions before it.
pub(crate) type Check = Box<dyn Fn(&Repo) -> std::result::Result<(), Refusal> + Send + Sync>;

/// Captures, from the repository as it is now, the check an action must pass later: used
/// when an undo stops half-way, so finishing it checks against the state it left.
pub(crate) type Guard = Arc<dyn Fn(&Repo) -> Result<Check> + Send + Sync>;

/// What a later finish checks for an action whose guard could not capture its check at
/// the stop: never the state as it is then, which may hold changes made since. `ran` is
/// set for the action that failed (each path may be as the step left it or as the undo
/// puts it back); an action after it never ran, so it takes the planner's check again.
pub(crate) type LateCheck =
    Arc<dyn Fn(&Repo, bool) -> std::result::Result<(), Refusal> + Send + Sync>;

/// What an action's guard reads: what a stuck finish says it could not look at.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reads {
    /// Files in the working tree.
    Files,
    /// The index.
    StagingArea,
    /// Nothing: the guard hands back the planner's own check, which compares with what
    /// the step recorded. Its late check is that check, and its refusals are ordinary.
    Nothing,
}

/// The late check of an action whose guard can fail, and what that guard reads.
#[derive(Clone)]
pub(crate) struct Late {
    /// What the guard reads: picks the stuck sentence, and tells whether the action puts
    /// the staging area back (what a drop gives up).
    pub reads: Reads,
    /// The check a finish runs for this action when its guard could not capture one at
    /// the stop. Its baseline is the step's records (and the states the undo itself
    /// leaves), never the repository as it is then.
    pub check: LateCheck,
}

/// In-process work of an action: its answer is the output of the line it is logged as.
pub(crate) type Work = Arc<dyn Fn(&Repo) -> std::result::Result<String, WorkFailed> + Send + Sync>;

/// Why in-process work failed, and whether it may have changed anything. Work over many
/// files is not atomic, so a failure counts as a change unless the work shows it stopped
/// before its first change ([`WorkFailed::unchanged`]).
pub(crate) struct WorkFailed {
    /// Why the work failed.
    pub error: CoreError,
    /// The work may have changed something: the undo then stops half-way, even as its
    /// first action.
    pub changed: bool,
}

impl WorkFailed {
    /// The work stopped before it changed anything.
    pub(crate) fn unchanged(error: CoreError) -> WorkFailed {
        WorkFailed {
            error,
            changed: false,
        }
    }
}

impl From<CoreError> for WorkFailed {
    fn from(error: CoreError) -> WorkFailed {
        WorkFailed {
            error,
            changed: true,
        }
    }
}

/// How an action runs.
#[derive(Clone)]
pub(crate) enum ActionRun {
    /// A Git command, run and logged like every other; `literal` reads every pathspec as
    /// a literal path (`GIT_LITERAL_PATHSPECS=1`).
    Git {
        /// The arguments after `git`.
        args: Vec<String>,
        /// What the command reads on standard input (paths, `update-ref --stdin` lines).
        stdin: Option<Vec<u8>>,
        /// Sets `GIT_LITERAL_PATHSPECS=1`.
        literal: bool,
        /// How the plan shows it and the log records it, when not as run: a command that
        /// puts a stored value back shows the value as `<value>`, so the log, the plan and
        /// any error name the key only. The command then runs unlogged, and this line is
        /// logged with its exit code and output.
        logged_as: Option<String>,
    },
    /// Work done in-process, logged as one line of `words`; the work's answer is the
    /// line's output.
    /// The engine's own writes, all built in `files.rs`: the index put back through
    /// `index.lock`, saved content written back (bytes, links, the executable bit), files
    /// removed.
    InProcess {
        /// The line the plan shows and the log records for this work.
        words: String,
        /// The work, run through `blocking` on the turn's repository; the text it returns
        /// is the logged line's output, its failure's message the output on an error.
        work: Work,
    },
}

/// One thing an undo does, with the check it must pass first.
pub(crate) struct Action {
    /// What the action does.
    pub run: ActionRun,
    /// The check run up front, before the first action (see `Check`).
    pub check: Check,
    /// Captures, at a stop, the check a finish runs instead of `check`.
    pub guard: Guard,
    /// `None` only in tests: every planner's action has one, so a finish never stays stuck
    /// for an action whose check needs nothing captured.
    pub late: Option<Late>,
}

impl Action {
    /// The action as the plan shows it: `git …` as logged, or the in-process words.
    pub fn shown(&self) -> String {
        match &self.run {
            ActionRun::Git {
                logged_as: Some(shown),
                ..
            } => shown.clone(),
            ActionRun::Git { args, .. } => display_command(args),
            ActionRun::InProcess { words, .. } => words.clone(),
        }
    }
}

/// Why an undo cannot go ahead.
pub(crate) enum Refusal {
    /// Something moved since the step: the sentence says what.
    Moved(String),
    /// The step cannot be undone, for this reason.
    Cannot(CannotUndo),
    /// A check could not do its work (a read failed, or its check could not be captured);
    /// the undo does not go ahead.
    Failed(CoreError),
}

/// What a planner answers: the lines the dialog shows, the actions in order, the saved
/// data the undo uses (logged before the first action), and an undone commit's message.
pub(crate) struct Planned {
    /// What the undo puts back, in words, for the dialog.
    pub lines: Vec<UndoLine>,
    /// The actions, in the order they run.
    pub actions: Vec<Action>,
    /// The saved data the undo uses, one line each.
    pub notes: Vec<String>,
    /// An undone commit's message, for the commit box.
    pub commit_message: Option<String>,
}

/// What a planner gets: the step to undo, as recorded.
pub(crate) struct PlanCtx<'a> {
    /// The repository the undo runs in.
    pub repo: &'a Repo,
    /// How a check that reads the status runs `git status` when it may not read
    /// in-process: the writer's Git and environment, as the status panel's read.
    pub git: &'a GitStatus,
    /// What the step was a call of.
    pub spec: &'a StepSpec,
    /// The step's title.
    pub title: &'a str,
    /// What the step recorded before its write: what the undo puts back.
    pub before: &'a Record,
    /// What the step recorded after its write: the state every up-front check expects to
    /// find (some also read `before`).
    pub after: &'a Record,
}

/// A kind's planner: the guarded actions that undo a step of that kind, or why it cannot
/// be undone. Reads; never writes.
pub(crate) type Planner = fn(&PlanCtx<'_>) -> std::result::Result<Planned, Refusal>;

/// The planner of `kind`; `None` for the kinds with nothing to undo.
pub(crate) fn planner(kind: StepKind) -> Option<Planner> {
    use StepKind as K;
    match kind {
        K::Commit
        | K::Amend
        | K::ResetSoft
        | K::BranchCreate
        | K::Switch
        | K::CheckoutDetached
        | K::BranchRename
        | K::BranchDelete
        | K::SetUpstream
        | K::UnsetUpstream
        | K::MatchUpstreams
        | K::Merge
        | K::Pull
        | K::PullBranch
        | K::Rebase
        | K::CherryPick
        | K::Revert
        | K::StashSave
        | K::StashDrop
        | K::RemoteAdd
        | K::RemoteSetActive
        | K::RemoteRename
        | K::RemoteSetAddress
        | K::RemoteRemove
        | K::WorktreeAdd
        | K::WorktreeRemove
        | K::Tag => Some(refs::plan),
        K::Stage
        | K::Unstage
        | K::StageLines
        | K::UnstageLines
        | K::Discard
        | K::TakeOurs
        | K::TakeTheirs
        | K::MarkResolved
        | K::MergeTool => Some(files::plan),
        K::ResetMixed | K::ResetHard | K::StashApply | K::StashPop => Some(mixed::plan),
        K::Fetch
        | K::Push
        | K::DeleteRemoteBranch
        | K::Undo
        | K::Continue
        | K::Skip
        | K::Abort
        | K::FlowSetup
        | K::PullRequestMerge => None,
    }
}

/// Every kind, in declaration order; a new kind is added here, at its place. A kind left
/// out fails the test `every_kind_is_listed_once_in_declaration_order`.
#[cfg(any(test, feature = "test-support"))]
const ALL_KINDS: &[StepKind] = {
    use StepKind as K;
    &[
        K::Stage,
        K::Unstage,
        K::StageLines,
        K::UnstageLines,
        K::Commit,
        K::Amend,
        K::BranchCreate,
        K::Switch,
        K::CheckoutDetached,
        K::BranchRename,
        K::BranchDelete,
        K::SetUpstream,
        K::UnsetUpstream,
        K::MatchUpstreams,
        K::Merge,
        K::Pull,
        K::PullBranch,
        K::Rebase,
        K::CherryPick,
        K::Revert,
        K::ResetSoft,
        K::ResetMixed,
        K::ResetHard,
        K::Discard,
        K::StashSave,
        K::StashApply,
        K::StashPop,
        K::StashDrop,
        K::TakeOurs,
        K::TakeTheirs,
        K::MarkResolved,
        K::MergeTool,
        K::Continue,
        K::Skip,
        K::Abort,
        K::Fetch,
        K::Push,
        K::DeleteRemoteBranch,
        K::RemoteAdd,
        K::RemoteSetActive,
        K::RemoteRename,
        K::RemoteSetAddress,
        K::RemoteRemove,
        K::WorktreeAdd,
        K::WorktreeRemove,
        K::FlowSetup,
        K::Tag,
        K::PullRequestMerge,
        K::Undo,
    ]
};

/// Every kind that has a planner, for the test that each kind has one or a reason not to.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn kinds_with_a_planner() -> Vec<StepKind> {
    ALL_KINDS
        .iter()
        .copied()
        .filter(|kind| planner(*kind).is_some())
        .collect()
}

/// `paths` joined with `, `; more than five: the first five, then `and 12 more`.
pub(crate) fn cut_list(paths: &[String]) -> String {
    const SHOWN: usize = 5;
    if paths.len() <= SHOWN {
        return paths.join(", ");
    }
    format!(
        "{} and {} more",
        paths[..SHOWN].join(", "),
        paths.len() - SHOWN
    )
}

/// The plan's refusal when no kept step can be undone.
const NOTHING: &str = "Nothing to undo in this repository.";
/// The plan's refusal when no kept step can be undone and older steps were dropped.
const NOTHING_OLDER: &str =
    "Nothing to undo in this repository: older steps are not kept (only the newest 30).";
/// The plan's refusal when a push blocks Cmd+Z.
const PUBLISHED: &str = "Everything before the push is published; undo stops here.";
/// The refusal in a sparse checkout or split index, for a kind with no planner, or when a
/// planner finds the records do not fit its kind (`CannotUndo::NotSupported`).
const NOT_SUPPORTED: &str = "Cannot be undone: not supported here.";
/// The refusal when Git removed an object or index copy the undo needs.
const DATA_GONE: &str = "Cannot be undone: the data is gone (Git removed it).";
/// The refusal of an undo whose step is no longer what Cmd+Z means once inside the turn.
const TARGET_CHANGED: &str = "The newest step changed. Press ⌘Z again.";
/// Why finishing a partly undone step is refused when its checks could not be captured.
const CAPTURE_FAILED: &str =
    "GitPerseus could not look at the files where the undo stopped, so it does not finish it.";
/// Why finishing is refused when the files where the undo stopped cannot be looked at.
const STUCK_FILES: &str = "GitPerseus could not look at the files where the undo stopped, so it \
     cannot finish it yet. Press ⌘Z again once they can be read, or drop the step.";
/// Why finishing is refused when the staging area where the undo stopped cannot be read.
const STUCK_STAGING: &str = "GitPerseus could not look at the staging area where the undo \
     stopped, so it cannot finish it yet. Press ⌘Z again once it can be read, or drop the step.";
/// Follows what changed when a stuck finish refuses because something moved since.
const STUCK_MOVED: &str = "The undo stopped half-way, so it can be finished only once that is \
     again as the step or the undo left it; or drop the step.";
/// Why a drop is refused: what it would give up now is more than its confirmation named.
const DROP_CHANGED: &str = "This step changed while you were asked. Look again.";
/// Why a drop is refused: the step is not one whose undo is stuck.
const NOT_STUCK: &str = "Nothing was dropped: this step's undo is not stuck.";
/// The line logged before an undo's first action, its output the saved data it uses.
const NOTES: &str = "GitPerseus notes the saved data this undo uses";

/// `A rebase is in progress. …`
fn operation_sentence(kind: OpKind) -> String {
    format!(
        "A {} is in progress. Abort it to go back to where it started, or finish it.",
        op_name(kind)
    )
}

/// The sentence for a step that cannot be undone, for a planner's or check's answer.
fn cannot_sentence(reason: &CannotUndo) -> String {
    match reason {
        CannotUndo::DataGone => DATA_GONE.into(),
        CannotUndo::NotSupported => NOT_SUPPORTED.into(),
        CannotUndo::LeftThisMachine => "Cannot be undone: it left this machine.".into(),
        CannotUndo::NothingToUndo => "Nothing to undo: this step changed nothing.".into(),
        CannotUndo::UndoOfUndo => "An undo cannot be undone.".into(),
        CannotUndo::PartOfFinished(k) => {
            format!("Cannot be undone: part of the finished {}.", op_name(*k))
        }
        CannotUndo::Aborted(k) => format!("Cannot be undone: the {} was aborted.", op_name(*k)),
        CannotUndo::EndedBy { title } => format!("Cannot be undone: ended by {title}."),
        CannotUndo::MadeDuringOperation(k) => format!(
            "Cannot be undone: made while a {} was in progress.",
            op_name(*k)
        ),
        CannotUndo::NotStartedHere(k) => {
            format!(
                "Cannot be undone: the {} was not started here.",
                op_name(*k)
            )
        }
        CannotUndo::TooLarge { megabytes } => {
            format!("Cannot be undone: the changes were too large to keep a copy ({megabytes} MB).")
        }
        CannotUndo::TooManyFiles { files } => format!(
            "Cannot be undone: the changes were too many files to keep a copy ({files} files; \
             GitPerseus keeps at most {MAX_COPY_FILES})."
        ),
        CannotUndo::UncommittedChanges => {
            "Cannot be undone: there were uncommitted changes.".into()
        }
        CannotUndo::NoCopy => "Cannot be undone: GitPerseus could not keep what undo needs.".into(),
        // Neutral: the secret may be in the address or in any other setting.
        CannotUndo::AddressHeldPassword => {
            "Cannot be undone: a setting of the remote held a password, so GitPerseus did not \
             keep it."
                .into()
        }
        CannotUndo::ChangedInSettings => {
            "Cannot be undone here: change it in Git flow settings.".into()
        }
        CannotUndo::NameOutsideRule => {
            "Cannot be undone: the remote's name is outside GitPerseus's name rule, so GitPerseus \
             kept nothing to undo it by."
                .into()
        }
        CannotUndo::SettingNotText => {
            "Cannot be undone: a setting of the remote is not text, so GitPerseus could not keep \
             it as it is."
                .into()
        }
        CannotUndo::UpstreamNotKept => {
            "Cannot be undone: the earlier upstream was not one GitPerseus can put back.".into()
        }
        CannotUndo::OnGithub => "Cannot be undone: it was done on GitHub.".into(),
        CannotUndo::Dropped => {
            "Cannot be undone: its undo stopped half-way and the step was dropped.".into()
        }
        CannotUndo::FetchedPullRequest => {
            "Cannot be undone: it fetched the pull request into a branch of its own; delete \
             that branch if you no longer want it."
                .into()
        }
    }
}

/// What a partly undone step still has to do.
pub(crate) struct Remaining {
    /// The lines the dialog showed for the whole undo.
    pub lines: Vec<UndoLine>,
    /// The failed action first, then those that never ran, each with the check its guard
    /// captured at the stop (or one that refuses, when it could not).
    pub actions: Arc<Vec<Arc<Action>>>,
    /// The actions (indexes in `actions`) whose guard could not capture its check when the
    /// undo stopped: a later finish checks them by their late checks, and while those
    /// refuse the person may drop the step.
    pub uncaptured: Vec<usize>,
    /// An undone commit's message, for the commit box when the finish is done.
    pub commit_message: Option<String>,
}

impl Remaining {
    /// Some action's check could not be captured: finishing refuses until it can.
    pub(crate) fn stuck(&self) -> bool {
        !self.uncaptured.is_empty()
    }
}

/// The step Cmd+Z means, as recorded, taken from the timeline.
struct Targeted {
    /// The step's number.
    number: u32,
    /// Its kind: picks the planner.
    kind: StepKind,
    /// Its title.
    title: String,
    /// What it was a call of.
    spec: StepSpec,
    /// Its before-record.
    before: Arc<Record>,
    /// Its after-record: the baseline of the HEAD check and of the planner's checks.
    after: Arc<Record>,
    /// For a partly undone step, what it still has to do: a finish runs these, not the
    /// planner.
    remaining: Option<Arc<Remaining>>,
    /// How a check runs `git status` when it may not read in-process.
    git: GitStatus,
}

impl Targeted {
    /// `Finish undo: <title>` for a partly undone step, else `Undo: <title>`.
    fn undo_title(&self) -> String {
        match self.remaining {
            Some(_) => format!("Finish undo: {}", self.title),
            None => format!("Undo: {}", self.title),
        }
    }

    /// What the planner and the drop's look get, on `repo`.
    fn ctx<'a>(&'a self, repo: &'a Repo) -> PlanCtx<'a> {
        PlanCtx {
            repo,
            git: &self.git,
            spec: &self.spec,
            title: &self.title,
            before: &self.before,
            after: &self.after,
        }
    }
}

/// What the dialog would show, every check passed.
struct Prepared {
    /// What the undo puts back, in words.
    lines: Vec<UndoLine>,
    /// The actions to run, in order, every check passed.
    actions: Arc<Vec<Arc<Action>>>,
    /// The saved data the undo uses, logged before its first action.
    notes: Vec<String>,
    /// An undone commit's message.
    commit_message: Option<String>,
}

/// Why an undo stops before it starts.
enum Stop {
    /// Refused, with the sentence that says why.
    Refuse(String),
    /// Git removed data the step needs: the step is marked as such.
    DataGone,
    /// A check or the planner could not read what it needs.
    Failed(CoreError),
    /// A partly undone step whose checks could not be captured at the stop, refused on a
    /// later try: the sentence says why. The person may drop the step.
    Stuck(String),
}

impl Stop {
    /// The stop a check's or planner's refusal means.
    fn from_refusal(refusal: Refusal) -> Stop {
        match refusal {
            Refusal::Moved(sentence) => Stop::Refuse(sentence),
            Refusal::Cannot(CannotUndo::DataGone) => Stop::DataGone,
            Refusal::Cannot(reason) => Stop::Refuse(cannot_sentence(&reason)),
            Refusal::Failed(e) => Stop::Failed(e),
        }
    }

    /// The sentence the plan shows.
    fn sentence(&self) -> String {
        match self {
            Stop::Refuse(sentence) => sentence.clone(),
            Stop::DataGone => DATA_GONE.into(),
            Stop::Failed(e) => e.message.clone(),
            Stop::Stuck(sentence) => sentence.clone(),
        }
    }

    /// The error the undo returns: a refusal (nothing was changed), or the read's error.
    fn into_error(self) -> CoreError {
        match self {
            Stop::Failed(e) => e,
            other => refused(other.sentence()),
        }
    }
}

/// A refusal of an undo: nothing was changed.
fn refused(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorKind::GitFailed, message)
}

/// The kinds whose undo touches neither HEAD's branch nor the files: their undo does not
/// need HEAD where the step left it.
fn head_free(spec: &StepSpec) -> bool {
    match spec.kind {
        StepKind::BranchCreate => !matches!(spec.args, StepArgs::Create { checkout: true, .. }),
        StepKind::BranchRename
        | StepKind::BranchDelete
        | StepKind::StashDrop
        | StepKind::RemoteAdd
        | StepKind::RemoteSetActive
        | StepKind::RemoteRename
        | StepKind::RemoteSetAddress
        | StepKind::RemoteRemove
        | StepKind::WorktreeAdd
        | StepKind::WorktreeRemove
        | StepKind::Tag => true,
        _ => false,
    }
}

/// The checks every undo passes before its planner's: HEAD where the step left it, no
/// operation in progress (unless the step was made during that one), the operation a
/// step was made during still in progress, no sparse checkout or split index.
///
/// Finishing a partly undone step skips the HEAD check: its first actions may have
/// moved HEAD, and its recaptured guards check the state the stop left.
fn generic_checks(repo: &Repo, t: &Targeted) -> std::result::Result<(), Stop> {
    // Each baseline is recorded: HEAD as the after-record has it, the operation as the
    // before-record has it; never the state as it is now.
    if t.remaining.is_none() && !head_free(&t.spec) {
        let now = HeadRecord::read(repo).map_err(Stop::Failed)?;
        if !now.same_place(&t.after.head) {
            return Err(Stop::Refuse(format!(
                "You are {} now; this step was made {}.",
                now.describe(),
                t.after.head.describe()
            )));
        }
    }
    let now = in_progress(repo.git_dir());
    if let Some(kind) = now
        && t.before.in_progress != Some(kind)
    {
        return Err(Stop::Refuse(operation_sentence(kind)));
    }
    if let Some(kind) = t.before.in_progress
        && now != Some(kind)
    {
        return Err(Stop::Refuse(cannot_sentence(&CannotUndo::PartOfFinished(
            kind,
        ))));
    }
    if unsupported(repo).map_err(Stop::Failed)? {
        return Err(Stop::Refuse(NOT_SUPPORTED.into()));
    }
    Ok(())
}

/// The generic checks, the planner (or the remaining actions of a partly undone step),
/// and every action's check, in order. Blocking: reads the repository.
///
/// A finish checks each remaining action with what its guard captured at the stop, in
/// the undo's own turn right after the failure (the state the undo left there), not with
/// the state when the finish runs; an action whose guard could not capture is checked by
/// its late check (`retake`).
fn prepare(repo: &Repo, t: &Targeted) -> std::result::Result<Prepared, Stop> {
    generic_checks(repo, t)?;
    let prepared = match &t.remaining {
        Some(remaining) => {
            // Checks that could not be captured at the stop are taken from the late checks.
            let actions = match remaining.stuck() {
                true => retake(remaining)?,
                false => remaining.actions.clone(),
            };
            let prepared = Prepared {
                lines: remaining.lines.clone(),
                actions,
                notes: Vec::new(),
                commit_message: remaining.commit_message.clone(),
            };
            for (at, action) in prepared.actions.iter().enumerate() {
                (action.check)(repo).map_err(|refusal| {
                    let late = action.late.as_ref().map(|late| late.reads);
                    let stuck = remaining.uncaptured.contains(&at) && late != Some(Reads::Nothing);
                    match (stuck, refusal) {
                        (true, Refusal::Moved(cause)) => {
                            Stop::Stuck(format!("{cause} {STUCK_MOVED}"))
                        }
                        (true, Refusal::Failed(_)) => Stop::Stuck(stuck_sentence(action)),
                        (_, refusal) => Stop::from_refusal(refusal),
                    }
                })?;
            }
            return Ok(prepared);
        }
        None => {
            let plan = planner(t.kind).ok_or_else(|| Stop::Refuse(NOT_SUPPORTED.into()))?;
            let planned = plan(&t.ctx(repo)).map_err(Stop::from_refusal)?;
            Prepared {
                lines: planned.lines,
                actions: Arc::new(planned.actions.into_iter().map(Arc::new).collect()),
                notes: planned.notes,
                commit_message: planned.commit_message,
            }
        }
    };
    for action in prepared.actions.iter() {
        (action.check)(repo).map_err(Stop::from_refusal)?;
    }
    Ok(prepared)
}

/// Runs `work` on the blocking pool.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "A repository read stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })
}

impl RepoWriter {
    /// The repository's steps, newest first, and what Cmd+Z means. The target's first
    /// command comes from its planner, without running any check, once per change of the
    /// timeline (a later read shows the same command). An operation finished or aborted
    /// outside the app since the last write is noticed first.
    pub fn steps(&self) -> StepList {
        self.notice_ended_outside();
        let (steps, mut target, probe) = {
            let timeline = self.steps.timeline();
            let target = timeline.target();
            let probe = match &target {
                UndoTarget::Step { number, .. } => self.targeted(&timeline, *number),
                _ => None,
            };
            (timeline.infos(), target, probe)
        };
        if let (UndoTarget::Step { first_command, .. }, Some(t)) = (&mut target, probe) {
            let first = match &t.remaining {
                Some(remaining) => remaining.actions.first().map(|a| a.shown()),
                None => self.steps.first_command(t.number, || {
                    planner(t.kind)
                        .and_then(|plan| plan(&t.ctx(self.repo())).ok())
                        .and_then(|planned| planned.actions.first().map(Action::shown))
                }),
            };
            *first_command = first.map(|text| self.redact(&text));
        }
        StepList { steps, target }
    }

    /// What undoing the step Cmd+Z means would do, with every check run; or why it cannot
    /// be done. Takes no write turn and changes nothing in the repository. A step whose
    /// saved data Git removed is marked as such; an operation that ended outside the app
    /// is noticed first.
    pub async fn undo_plan(&self) -> Result<UndoPlan> {
        self.notice_ended_outside();
        let refusal = |sentence: String| UndoPlan {
            step: None,
            title: None,
            lines: Vec::new(),
            commands: Vec::new(),
            refusal: Some(sentence),
            droppable: false,
            gives_up: Vec::new(),
            gives_up_staging: false,
        };
        let t = {
            let timeline = self.steps.timeline();
            match timeline.target() {
                UndoTarget::Nothing { older: false } => return Ok(refusal(NOTHING.into())),
                UndoTarget::Nothing { older: true } => return Ok(refusal(NOTHING_OLDER.into())),
                UndoTarget::Blocked {
                    block: Block::Push, ..
                } => return Ok(refusal(PUBLISHED.into())),
                UndoTarget::Blocked {
                    block: Block::Operation(kind),
                    ..
                } => return Ok(refusal(operation_sentence(kind))),
                UndoTarget::Step { number, .. } => self.targeted(&timeline, number),
            }
        };
        let Some(t) = t else {
            return Ok(refusal(NOTHING.into()));
        };
        let repo = self.repo().clone();
        let (t, prepared, gives_up, gives_up_staging) = blocking(move || {
            let prepared = prepare(&repo, &t);
            let (gives_up, staging) = match &prepared {
                Err(Stop::Stuck(_)) => (files::not_put_back(&t.ctx(&repo)), staging_left(&t)),
                _ => (Vec::new(), false),
            };
            (t, prepared, gives_up, staging)
        })
        .await?;
        let plan = |lines, commands, refusal, droppable| UndoPlan {
            step: Some(t.number),
            title: Some(t.undo_title()),
            lines,
            commands,
            refusal,
            droppable,
            gives_up: gives_up.clone(),
            gives_up_staging,
        };
        Ok(match prepared {
            Ok(prepared) => plan(
                prepared.lines,
                prepared
                    .actions
                    .iter()
                    .map(|a| self.redact(&a.shown()))
                    .collect(),
                None,
                false,
            ),
            Err(stop) => {
                if matches!(stop, Stop::DataGone) {
                    self.data_gone(t.number, true);
                }
                let droppable = matches!(stop, Stop::Stuck(_));
                plan(Vec::new(), Vec::new(), Some(stop.sentence()), droppable)
            }
        })
    }

    /// Whether the write a confirmation asks about will be undoable: no while an operation
    /// is in progress or in a sparse checkout or split index; a discard's or hard reset's
    /// copy set must fit the limit. A yes is remembered as the promise the confirmation
    /// made, until the write it covers runs. A promise is matched by the write's arguments,
    /// string for string (`files::promise_covers`): a discard of the paths asked about or
    /// of fewer, a hard reset to the same commit id. A limit: a folder entry (ending in `/`)
    /// may hold more files when the discard runs than when the confirmation asked; its copy
    /// set is taken again then, and a promised write whose copy outgrew the limits is
    /// refused, but the set is never compared with what the confirmation saw.
    pub async fn undo_cover(&self, request: CoverRequest) -> Result<Cover> {
        let repo = self.repo().clone();
        let (limit, file_limit) = (self.steps.store.limit(), self.steps.store.file_limit());
        let asked = request.clone();
        let cover = blocking(move || -> Result<Cover> {
            if let Some(reason) = no_undo_here(&repo)? {
                return Ok(Cover {
                    undoable: false,
                    reason: Some(reason),
                });
            }
            match &asked {
                CoverRequest::References => Ok(Cover {
                    undoable: true,
                    reason: None,
                }),
                CoverRequest::Discard { .. } | CoverRequest::ResetHard { .. } => {
                    files::cover(&asked, &repo, limit, file_limit)
                }
            }
        })
        .await??;
        self.steps.store.promise(request, cover.undoable);
        Ok(cover)
    }

    /// Closes the steps of an operation that ended outside the app since the last write
    /// (a few `stat` calls, no Git process), as the next write would, and tells the
    /// listener once. Skipped while a write holds the turn: its own command may be what
    /// ends the operation, and the write closes it itself.
    fn notice_ended_outside(&self) {
        let Some(idle) = self.try_idle_turn() else {
            return;
        };
        let now = in_progress(self.repo().git_dir());
        let changed = self.steps.timeline().close_ended_outside(now);
        drop(idle);
        if changed {
            self.steps.notify();
        }
    }

    /// Step `number` as recorded, if it is kept.
    fn targeted(&self, timeline: &crate::steps::Timeline, number: u32) -> Option<Targeted> {
        let step = timeline.get(number)?;
        Some(Targeted {
            number,
            kind: step.kind,
            title: step.title.clone(),
            spec: step.spec.clone(),
            before: step.before.clone(),
            after: step.after.clone(),
            remaining: step.remaining.clone(),
            git: self.git_status(),
        })
    }

    /// Drops step `step` from what undo can do: a partly undone step whose checks could
    /// not be captured (its finish refuses until they can). It can then no longer be
    /// undone; nothing in the repository changes, but the saved content and staging area
    /// it had not put back are given up. Waits for the write turn, so no undo runs
    /// meanwhile.
    ///
    /// `gives_up` and `gives_up_staging` are what the confirmation named (the plan's
    /// fields). Inside the turn what the drop gives up is looked at again; when that is
    /// more (a path not named, or the staging area not named), nothing is dropped. The
    /// named paths come from outside: they are only compared, never acted on or shown.
    pub async fn undo_drop(
        &self,
        step: u32,
        gives_up: &[String],
        gives_up_staging: bool,
    ) -> Result<()> {
        let turn = self.turn().await?;
        let t = {
            let timeline = self.steps.timeline();
            match timeline.get(step) {
                Some(kept)
                    if kept.undo == UndoState::PartlyUndone
                        && kept.remaining.as_ref().is_some_and(|r| r.stuck()) =>
                {
                    self.targeted(&timeline, step)
                }
                _ => None,
            }
        };
        let Some(t) = t else {
            return Err(refused(NOT_STUCK));
        };
        let repo = turn.repo().clone();
        let (now, staging) =
            blocking(move || (files::not_put_back(&t.ctx(&repo)), staging_left(&t))).await?;
        let named: std::collections::HashSet<&str> = gives_up.iter().map(String::as_str).collect();
        if (staging && !gives_up_staging) || now.iter().any(|path| !named.contains(path.as_str())) {
            return Err(refused(DROP_CHANGED));
        }
        let dropped = {
            let mut timeline = self.steps.timeline();
            match timeline.get_mut(step) {
                Some(kept)
                    if kept.undo == UndoState::PartlyUndone
                        && kept.remaining.as_ref().is_some_and(|r| r.stuck()) =>
                {
                    kept.undo = UndoState::Cannot(CannotUndo::Dropped);
                    kept.remaining = None;
                    true
                }
                _ => false,
            }
        };
        if !dropped {
            return Err(refused(NOT_STUCK));
        }
        self.steps.store.remove_step(step);
        drop(turn);
        self.steps.notify();
        Ok(())
    }

    /// A check found that Git removed data step `number` needs. Told to the listener now
    /// when `tell` (no turn held), else when the write holding the turn frees it.
    fn data_gone(&self, number: u32, tell: bool) {
        let changed = {
            let mut timeline = self.steps.timeline();
            match timeline.get_mut(number) {
                Some(step) if step.undo == UndoState::CanBeUndone => {
                    step.undo = UndoState::Cannot(CannotUndo::DataGone);
                    true
                }
                _ => false,
            }
        };
        if changed && tell {
            self.steps.notify();
        } else if changed {
            self.steps.mark_pending();
        }
    }
}

/// Undoes step `step`, inside the turn of the `Undo` step that `writer` runs: the target
/// must still be that step; every check runs again; then the actions run in order. An
/// action that fails after an earlier one ran, or in-process work that fails after it may
/// have changed something (even as the first action), leaves the step partly undone.
pub(crate) async fn run(writer: &RepoWriter, turn: &WriteTurn<'_>, step: u32) -> Result<UndoDone> {
    let t = {
        let timeline = writer.steps.timeline();
        match timeline.target() {
            UndoTarget::Step { number, .. } if number == step => writer.targeted(&timeline, step),
            _ => None,
        }
    };
    let Some(t) = t else {
        mark_unchanged();
        return Err(refused(platform::with_undo_keys(TARGET_CHANGED)));
    };
    let repo = turn.repo().clone();
    let (t, prepared) = blocking(move || {
        let prepared = prepare(&repo, &t);
        (t, prepared)
    })
    .await?;
    let prepared = match prepared {
        Ok(prepared) => prepared,
        Err(stop) => {
            if matches!(stop, Stop::DataGone) {
                // Inside the Undo step's turn: told when the turn is free.
                writer.data_gone(t.number, false);
            }
            mark_unchanged();
            return Err(stop.into_error());
        }
    };
    if !prepared.notes.is_empty() {
        turn.log_line(NOTES, Some(0), &prepared.notes.join("\n"), false)
            .await;
    }
    if let Some(scope) = scope::current() {
        scope.start_actions();
    }
    for (at, action) in prepared.actions.iter().enumerate() {
        let Err(WorkFailed {
            error: failure,
            changed,
        }) = run_action(turn, action).await
        else {
            continue;
        };
        if at == 0 && !changed {
            mark_unchanged();
            return Err(failure);
        }
        let (rest, uncaptured) = recapture(turn.repo(), &prepared.actions[at..]).await;
        {
            let mut timeline = writer.steps.timeline();
            if let Some(kept) = timeline.get_mut(t.number) {
                kept.undo = UndoState::PartlyUndone;
                kept.remaining = Some(Arc::new(Remaining {
                    lines: prepared.lines.clone(),
                    actions: Arc::new(rest),
                    uncaptured,
                    commit_message: prepared.commit_message.clone(),
                }));
            }
        }
        let detail = match &failure.detail {
            Some(detail) => format!("{}\n{detail}", failure.message),
            None => failure.message.clone(),
        };
        let cause = failure.message.trim_end_matches('.');
        return Err(CoreError {
            kind: failure.kind,
            message: writer.redact(&format!(
                "The undo stopped half-way: {} failed: {cause}. Press {} to finish it.",
                action.shown(),
                platform::UNDO_KEYS
            )),
            detail: Some(detail),
            log_entry: failure.log_entry,
            access: None,
        });
    }
    {
        let mut timeline = writer.steps.timeline();
        if let Some(kept) = timeline.get_mut(t.number) {
            kept.undo = UndoState::Undone;
            kept.remaining = None;
        }
    }
    let removed_worktree = match &t.spec.args {
        crate::steps::spec::StepArgs::WorktreeAdd { folder, .. } => Some(folder.clone()),
        _ => None,
    };
    let renamed_branch = match (t.kind, &t.spec.args) {
        (StepKind::BranchRename, StepArgs::Rename { old, new }) => Some(RenamedBranch {
            from: new.clone(),
            to: old.clone(),
        }),
        _ => None,
    };
    Ok(UndoDone {
        title: t.title,
        commit_message: prepared.commit_message,
        removed_worktree,
        renamed_branch,
    })
}

/// Tells the running undo's step that it changed nothing, so no step is filed for it.
fn mark_unchanged() {
    if let Some(scope) = scope::current() {
        scope.mark_unchanged();
    }
}

/// Runs one action within `turn`; an in-process action is logged as one line. A Git
/// command that fails is taken as having changed nothing, so when it was the first
/// action the step stays undoable from the start. That assumes Git refused before it
/// wrote, which holds for the refusals these commands meet (a held lock, a path
/// `--keep` will not touch, a ref that moved) but not for an I/O error part-way through
/// a checkout; what such a failure wrote is then seen by the next attempt's up-front
/// checks, which refuse and name it. In-process work says itself whether it changed
/// anything, and one that panicked counts as a change.
async fn run_action(turn: &WriteTurn<'_>, action: &Action) -> std::result::Result<(), WorkFailed> {
    match &action.run {
        ActionRun::Git {
            args,
            stdin,
            literal,
            logged_as,
            ..
        } => {
            let mut cmd = GitCmd::new(args.iter().cloned());
            cmd.stdin = stdin.clone();
            // An undo never reaches into a submodule, whatever the person's configuration
            // says: undo keeps no copy of the work inside one. The commands that have a flag
            // for it say so too (`reset`, `switch`, `restore`: `--no-recurse-submodules`);
            // the runner gives every one of them, those with none among them (`stash pop`,
            // `worktree add`), `submodule.recurse=false` (`runner::KEEPS_SUBMODULE_RECURSE`).
            if *literal {
                cmd.extra_env
                    .push(("GIT_LITERAL_PATHSPECS".into(), "1".into()));
            }
            let Some(shown) = logged_as else {
                return turn
                    .run(cmd)
                    .await
                    .map(|_| ())
                    .map_err(WorkFailed::unchanged);
            };
            // Run unlogged with every exit code back, then logged as shown.
            cmd.unlogged = true;
            cmd.ok_codes = (0..=255).collect();
            let out = turn.run(cmd).await.map_err(WorkFailed::unchanged)?;
            let output = format!("{}{}", String::from_utf8_lossy(&out.stdout), out.stderr);
            let seq = turn.log_line(shown, Some(out.code), &output, true).await;
            if out.code == 0 {
                return Ok(());
            }
            // The arguments name the subcommand only; the output is Git's, redacted.
            Err(WorkFailed::unchanged(turn.runner().failure(
                args,
                Some(out.code),
                &out.stderr,
                false,
                Some(seq),
            )))
        }
        ActionRun::InProcess { words, work } => {
            let (work, repo) = (work.clone(), turn.repo().clone());
            let done = match blocking(move || work(&repo)).await {
                Ok(done) => done,
                Err(e) => Err(WorkFailed::from(e)),
            };
            match done {
                Ok(output) => {
                    turn.log_line(words, Some(0), &output, true).await;
                    Ok(())
                }
                Err(failed) => {
                    turn.log_line(words, None, &failed.error.message, true)
                        .await;
                    Err(failed)
                }
            }
        }
    }
}

/// A check that refuses with `e`.
fn refusing(e: CoreError) -> Check {
    Box::new(move |_: &Repo| Err(Refusal::Failed(e.clone())))
}

/// The check `guard` captures from `repo` now; a panic is a failure too.
fn capture(repo: &Repo, guard: &Guard) -> Result<Check> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| guard(repo))) {
        Ok(captured) => captured,
        Err(_) => Err(CoreError::new(ErrorKind::Internal, CAPTURE_FAILED)),
    }
}

/// The actions still to run after one failed, each with the check its guard captures now,
/// and the indexes of those whose guard could not capture (an error, or a panic): their
/// check refuses with the error, so finishing never runs an action unchecked and the step
/// is always left partly undone.
async fn recapture(repo: &Repo, rest: &[Arc<Action>]) -> (Vec<Arc<Action>>, Vec<usize>) {
    let guards: Vec<(ActionRun, Guard, Option<Late>)> = rest
        .iter()
        .map(|a| (a.run.clone(), a.guard.clone(), a.late.clone()))
        .collect();
    let kept = guards.clone();
    let repo = repo.clone();
    let captured = blocking(move || {
        let mut uncaptured = Vec::new();
        let actions = guards
            .into_iter()
            .enumerate()
            .map(|(at, (run, guard, late))| {
                let check = capture(&repo, &guard).unwrap_or_else(|e| {
                    uncaptured.push(at);
                    refusing(e)
                });
                Arc::new(Action {
                    run,
                    check,
                    guard,
                    late,
                })
            })
            .collect();
        (actions, uncaptured)
    })
    .await;
    captured.unwrap_or_else(|e| {
        let uncaptured = (0..kept.len()).collect();
        let actions = kept
            .into_iter()
            .map(|(run, guard, late)| {
                Arc::new(Action {
                    run,
                    check: refusing(e.clone()),
                    guard,
                    late,
                })
            })
            .collect();
        (actions, uncaptured)
    })
}

/// The remaining actions, each whose guard could not capture at the stop checked by its
/// late check: the first remaining action is the one that failed, the others never ran.
/// None of them takes the state as it is now as its baseline, so a change made since the
/// stop is refused. An action with no late check keeps the step stuck.
fn retake(remaining: &Remaining) -> std::result::Result<Arc<Vec<Arc<Action>>>, Stop> {
    let actions = remaining
        .actions
        .iter()
        .enumerate()
        .map(|(at, action)| {
            if !remaining.uncaptured.contains(&at) {
                return Ok(action.clone());
            }
            let Some(late) = &action.late else {
                return Err(Stop::Stuck(stuck_sentence(action)));
            };
            let (check, ran) = (late.check.clone(), at == 0);
            Ok(Arc::new(Action {
                run: action.run.clone(),
                check: Box::new(move |repo: &Repo| check(repo, ran)),
                guard: action.guard.clone(),
                late: action.late.clone(),
            }))
        })
        .collect::<std::result::Result<Vec<_>, Stop>>()?;
    Ok(Arc::new(actions))
}

/// Whether a partly undone step still has a put-back of its saved staging area to run:
/// what a drop gives up besides saved content.
fn staging_left(t: &Targeted) -> bool {
    t.remaining.as_ref().is_some_and(|remaining| {
        remaining.actions.iter().any(|action| {
            matches!(
                action.late.as_ref().map(|late| late.reads),
                Some(Reads::StagingArea)
            )
        })
    })
}

/// The stuck sentence for `action`: what its guard could not look at.
fn stuck_sentence(action: &Action) -> String {
    match action.late.as_ref().map(|late| late.reads) {
        Some(Reads::StagingArea) => platform::with_undo_keys(STUCK_STAGING).into_owned(),
        Some(Reads::Files | Reads::Nothing) | None => {
            platform::with_undo_keys(STUCK_FILES).into_owned()
        }
    }
}

/// [`no_undo_here`], with the settings read through the handle `gix` of `repo`.
pub(crate) fn no_undo_here_in(repo: &Repo, gix: &gix::Repository) -> Option<CannotUndo> {
    if let Some(kind) = in_progress(repo.git_dir()) {
        return Some(CannotUndo::MadeDuringOperation(kind));
    }
    if crate::steps::record::unsupported_in(gix) {
        return Some(CannotUndo::NotSupported);
    }
    None
}

/// Why no write made now in `repo` could be undone, whatever its kind: an operation in
/// progress, or a sparse checkout or split index. What a confirmation and the removal's
/// look ask before the press; the step is filed so (see `wrap::first_state`).
pub(crate) fn no_undo_here(repo: &Repo) -> Result<Option<CannotUndo>> {
    if let Some(kind) = in_progress(repo.git_dir()) {
        return Ok(Some(CannotUndo::MadeDuringOperation(kind)));
    }
    if unsupported(repo)? {
        return Ok(Some(CannotUndo::NotSupported));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_list_names_five_then_counts() {
        let names = |n: usize| (0..n).map(|i| format!("f{i}")).collect::<Vec<_>>();
        assert_eq!(cut_list(&names(2)), "f0, f1");
        assert_eq!(cut_list(&names(5)), "f0, f1, f2, f3, f4");
        assert_eq!(cut_list(&names(17)), "f0, f1, f2, f3, f4 and 12 more");
    }

    /// `git args` in `dir` with no user or system config; returns trimmed stdout.
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = crate::test_env::git(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    #[test]
    fn finishing_a_partly_undone_step_does_not_ask_for_head_where_the_step_left_it() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(
            &dir,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-q",
                "-m",
                "base",
            ],
        );
        git(&dir, &["branch", "feat"]);
        let id = gix::ObjectId::from_hex(git(&dir, &["rev-parse", "HEAD"]).as_bytes()).unwrap();
        let repo = Repo::open_isolated(&dir).unwrap();
        // A create-and-switch to `feat` whose undo switched back to `main` and then
        // stopped before `git branch -D feat`.
        let mut t = Targeted {
            number: 1,
            kind: StepKind::BranchCreate,
            title: "Create branch feat".into(),
            spec: StepSpec {
                kind: StepKind::BranchCreate,
                args: StepArgs::Create {
                    name: "feat".into(),
                    start: "main".into(),
                    checkout: true,
                },
            },
            before: Arc::new(Record::generic(
                HeadRecord::Branch {
                    name: "main".into(),
                    id,
                },
                None,
            )),
            after: Arc::new(Record::generic(
                HeadRecord::Branch {
                    name: "feat".into(),
                    id,
                },
                None,
            )),
            remaining: Some(Arc::new(Remaining {
                lines: Vec::new(),
                actions: Arc::new(Vec::new()),
                uncaptured: Vec::new(),
                commit_message: None,
            })),
            git: GitStatus {
                git: crate::platform::locate_git().unwrap(),
                env: crate::write::EnvSource::fixed(crate::test_env::git_env(&dir)),
            },
        };
        assert!(generic_checks(&repo, &t).is_ok());

        t.remaining = None;
        assert!(matches!(
            generic_checks(&repo, &t),
            Err(Stop::Refuse(m)) if m == "You are on main now; this step was made on feat."
        ));
    }

    /// A repository with one commit, a changed `a.txt` staged by step 1, and a writer.
    async fn staged_once(root: &tempfile::TempDir) -> RepoWriter {
        use crate::oplog::OpLog;
        use crate::write::{EnvSource, GitRunner};
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(
            &dir,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@e.st",
                "commit",
                "-q",
                "-m",
                "base",
            ],
        );
        std::fs::write(dir.join("a.txt"), "changed\n").unwrap();
        let env = crate::test_env::git_env(&dir);
        let runner = GitRunner::new(
            crate::platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        let writer = RepoWriter::new(Repo::open_isolated(&dir).unwrap(), Arc::new(runner), 1);
        writer.stage(&["a.txt".into()]).await.unwrap();
        writer
    }

    /// Makes step 1 partly undone with one action left whose guard could not capture its
    /// check at the stop; its late check fails to read while `failing` is set. Returns how
    /// many times the action's work ran.
    fn stuck_at_one(
        writer: &RepoWriter,
        failing: Arc<std::sync::atomic::AtomicBool>,
    ) -> Arc<std::sync::atomic::AtomicU32> {
        use std::sync::atomic::{AtomicU32, Ordering};
        let ran = Arc::new(AtomicU32::new(0));
        let count = ran.clone();
        let work: Work = Arc::new(move |_: &Repo| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(String::new())
        });
        let unread = || CoreError::new(ErrorKind::Io, "Could not read the index.");
        let guard: Guard = Arc::new(move |_: &Repo| Err(unread()));
        let check: LateCheck = Arc::new(move |_: &Repo, ran: bool| {
            assert!(ran, "the one action left is the one that failed");
            match failing.load(Ordering::SeqCst) {
                true => Err(Refusal::Failed(unread())),
                false => Ok(()),
            }
        });
        let action = Action {
            run: ActionRun::InProcess {
                words: "GitPerseus puts the saved staging area in place".into(),
                work,
            },
            check: refusing(unread()),
            guard,
            late: Some(Late {
                reads: Reads::StagingArea,
                check,
            }),
        };
        let mut timeline = writer.steps.timeline();
        let step = timeline.get_mut(1).unwrap();
        step.undo = UndoState::PartlyUndone;
        step.remaining = Some(Arc::new(Remaining {
            lines: Vec::new(),
            actions: Arc::new(vec![Arc::new(action)]),
            uncaptured: vec![0],
            commit_message: None,
        }));
        ran
    }

    /// The next undo checks again, by the late check; when that passes, the finish
    /// runs. A staging area it cannot read is named as such.
    #[tokio::test]
    async fn a_failed_recapture_is_tried_again_by_the_next_undo() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let root = tempfile::tempdir().unwrap();
        let writer = staged_once(&root).await;
        let failing = Arc::new(AtomicBool::new(true));
        let ran = stuck_at_one(&writer, failing.clone());

        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(
            plan.refusal.as_deref(),
            Some(crate::platform::with_undo_keys(STUCK_STAGING).as_ref())
        );
        assert!(plan.droppable);
        // Its put-back has not run: a drop gives up the saved staging area.
        assert!(plan.gives_up_staging);
        assert_eq!(
            writer.undo_run(1).await.unwrap_err().message,
            crate::platform::with_undo_keys(STUCK_STAGING).as_ref()
        );
        assert_eq!(ran.load(Ordering::SeqCst), 0);

        failing.store(false, Ordering::SeqCst);
        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(plan.refusal, None);
        assert!(!plan.droppable);
        writer.undo_run(1).await.unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            UndoState::Undone
        );
    }

    /// N2: when the recapture failed as a whole, a reference action (whose guard hands
    /// back the planner's check and captures nothing) is checked by that check on the next
    /// press, and the finish runs.
    #[tokio::test]
    async fn a_reference_action_left_uncaptured_is_checked_again_and_finishes() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let root = tempfile::tempdir().unwrap();
        let writer = staged_once(&root).await;
        let ran = Arc::new(AtomicU32::new(0));
        let count = ran.clone();
        let work: Work = Arc::new(move |_: &Repo| {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(String::new())
        });
        let run = ActionRun::InProcess {
            words: "GitPerseus moves main back".into(),
            work,
        };
        let action = refs::action(run, Arc::new(|_: &Repo| Ok(())));
        let failed = CoreError::new(
            ErrorKind::Internal,
            "A repository read stopped unexpectedly.",
        );
        {
            let mut timeline = writer.steps.timeline();
            let step = timeline.get_mut(1).unwrap();
            step.undo = UndoState::PartlyUndone;
            step.remaining = Some(Arc::new(Remaining {
                lines: Vec::new(),
                actions: Arc::new(vec![Arc::new(Action {
                    check: refusing(failed),
                    ..action
                })]),
                uncaptured: vec![0],
                commit_message: None,
            }));
        }

        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(plan.refusal, None);
        writer.undo_run(1).await.unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 1);
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            UndoState::Undone
        );
    }

    /// A stuck step with no put-back left gives up no saved staging area.
    #[tokio::test]
    async fn a_stuck_step_with_no_put_back_left_gives_up_no_staging_area() {
        use std::sync::atomic::AtomicBool;
        let root = tempfile::tempdir().unwrap();
        let writer = staged_once(&root).await;
        stuck_at_one(&writer, Arc::new(AtomicBool::new(true)));
        {
            let mut timeline = writer.steps.timeline();
            let step = timeline.get_mut(1).unwrap();
            let remaining = step.remaining.take().unwrap();
            let Some(Late { check, .. }) = remaining.actions[0].late.clone() else {
                panic!("a late check");
            };
            let action = Action {
                run: remaining.actions[0].run.clone(),
                check: refusing(CoreError::new(
                    ErrorKind::Io,
                    "Could not look at the files.",
                )),
                guard: remaining.actions[0].guard.clone(),
                late: Some(Late {
                    reads: Reads::Files,
                    check,
                }),
            };
            step.remaining = Some(Arc::new(Remaining {
                lines: Vec::new(),
                actions: Arc::new(vec![Arc::new(action)]),
                uncaptured: vec![0],
                commit_message: None,
            }));
        }
        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(
            plan.refusal.as_deref(),
            Some(crate::platform::with_undo_keys(STUCK_FILES).as_ref())
        );
        assert!(plan.droppable);
        assert!(!plan.gives_up_staging);
    }

    /// A step whose checks still cannot be captured can be dropped: it can no longer
    /// be undone, Cmd+Z moves past it, and nothing in the repository changes.
    #[tokio::test]
    async fn a_stuck_step_can_be_dropped_and_cmd_z_moves_past_it() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let root = tempfile::tempdir().unwrap();
        let writer = staged_once(&root).await;
        let dir = writer.repo().workdir().to_path_buf();
        let index = std::fs::read(dir.join(".git/index")).unwrap();
        let ran = stuck_at_one(&writer, Arc::new(AtomicBool::new(true)));

        writer.undo_drop(1, &[], true).await.unwrap();
        assert_eq!(ran.load(Ordering::SeqCst), 0);
        assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), index);
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            UndoState::Cannot(CannotUndo::Dropped)
        );
        assert!(matches!(writer.steps().target, UndoTarget::Nothing { .. }));
        // Only a stuck step is dropped.
        assert_eq!(
            writer.undo_drop(1, &[], true).await.unwrap_err().message,
            NOT_STUCK
        );
    }

    /// Whether an undo is a finish is read inside its turn: a step that became partly
    /// undone while the undo waited gets the title `Finish undo: …`.
    #[tokio::test]
    async fn an_undo_is_titled_by_the_state_its_step_has_when_the_turn_is_taken() {
        use std::sync::atomic::AtomicBool;
        let root = tempfile::tempdir().unwrap();
        let writer = staged_once(&root).await;
        let turn = writer.turn().await.unwrap();
        let mut undo = std::pin::pin!(writer.undo_run(1));
        let waits =
            std::future::poll_fn(|cx| std::task::Poll::Ready(undo.as_mut().poll(cx).is_pending()))
                .await;
        assert!(waits);
        stuck_at_one(&writer, Arc::new(AtomicBool::new(false)));
        drop(turn);
        undo.await.unwrap();
        let timeline = writer.steps.timeline();
        assert_eq!(timeline.get(2).unwrap().title, "Finish undo: Stage a.txt");
    }

    #[tokio::test]
    async fn a_step_that_can_be_undone_is_not_dropped() {
        let root = tempfile::tempdir().unwrap();
        let writer = staged_once(&root).await;
        assert_eq!(
            writer.undo_drop(1, &[], false).await.unwrap_err().message,
            NOT_STUCK
        );
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            UndoState::CanBeUndone
        );
    }

    #[test]
    fn the_too_many_files_sentence_names_the_count_and_the_limit() {
        assert_eq!(
            cannot_sentence(&CannotUndo::TooManyFiles { files: 6200 }),
            "Cannot be undone: the changes were too many files to keep a copy (6200 files; \
             GitPerseus keeps at most 5000)."
        );
    }

    /// A secret in a proxy, uploadpack or branch setting is not blamed on the address.
    #[test]
    fn a_secret_in_any_setting_of_the_remote_is_said_in_neutral_words() {
        let said = cannot_sentence(&CannotUndo::AddressHeldPassword);
        assert_eq!(
            said,
            "Cannot be undone: a setting of the remote held a password, so GitPerseus did not \
             keep it."
        );
        assert!(!said.contains("address"), "{said}");
    }

    /// The kind declared at `index` (serde's variant index); `None` past the last.
    fn declared(index: usize) -> Option<StepKind> {
        use serde::Deserialize;
        use serde::de::IntoDeserializer;
        use serde::de::value::{Error, U32Deserializer};
        let index: U32Deserializer<Error> = u32::try_from(index).ok()?.into_deserializer();
        StepKind::deserialize(index).ok()
    }

    #[test]
    fn every_kind_is_listed_once_in_declaration_order() {
        for (i, kind) in ALL_KINDS.iter().enumerate() {
            assert_eq!(Some(*kind), declared(i), "ALL_KINDS[{i}]");
        }
        assert_eq!(
            declared(ALL_KINDS.len()),
            None,
            "a kind declared last is missing from ALL_KINDS"
        );
    }
}

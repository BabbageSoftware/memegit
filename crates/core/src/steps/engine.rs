//! The undo engine: finds the step Cmd+Z means, runs the generic checks and the kind's
//! planner, runs every action's check, and runs the actions in order, inside the turn of
//! an `Undo` step. Planners live in `refs.rs`, `files.rs` and `mixed.rs`; each returns
//! guarded actions, and nothing here knows what a kind's undo does.

use std::sync::Arc;

use crate::read::status::{OpKind, in_progress};
use crate::steps::record::{HeadRecord, Record, unsupported};
use crate::steps::spec::{StepArgs, StepSpec};
use crate::steps::{
    Block, CannotUndo, Cover, CoverRequest, MAX_COPY_FILES, RenamedBranch, StepKind, StepList,
    UndoDone, UndoLine, UndoPlan, UndoState, UndoTarget, files, mixed, refs, scope,
};
use crate::write::history_ops::op_name;
use crate::write::preview::PreviewKey;
use crate::write::runner::display_command;
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result};

/// An action's check, on the repository as it is when it runs: `Ok` when what the action
/// would overwrite is still what the step left. Every check of an undo runs up front, in
/// `prepare`, before the first action; none runs between actions, so in an undo of
/// several actions a later action's check is as old as the actions before it.
pub(crate) type Check = Box<dyn Fn(&Repo) -> std::result::Result<(), Refusal> + Send + Sync>;

/// Captures, from the repository as it is now, the check an action must pass later: used
/// when an undo stops half-way, so finishing it checks against the state it left.
pub(crate) type Guard = Arc<dyn Fn(&Repo) -> Result<Check> + Send + Sync>;

/// In-process work of an action: its answer is the output of the line it is logged as.
pub(crate) type Work = Arc<dyn Fn(&Repo) -> std::result::Result<String, WorkFailed> + Send + Sync>;

/// Why in-process work failed, and whether it may have changed anything. Work over many
/// files is not atomic, so a failure counts as a change unless the work shows it stopped
/// before its first change ([`WorkFailed::unchanged`]).
pub(crate) struct WorkFailed {
    pub error: CoreError,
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
#[allow(dead_code)] // built by the planners of Tasks 3–5
pub(crate) enum ActionRun {
    /// A Git command, run and logged like every other; `literal` reads every pathspec as
    /// a literal path (`GIT_LITERAL_PATHSPECS=1`).
    Git {
        key: PreviewKey,
        args: Vec<String>,
        stdin: Option<Vec<u8>>,
        literal: bool,
        /// How the plan shows it and the log records it, when not as run: a command that
        /// puts a stored value back shows the value as `<value>`, so the log, the plan and
        /// any error name the key only. The command then runs unlogged, and this line is
        /// logged with its exit code and output.
        logged_as: Option<String>,
    },
    /// Work done in-process, logged as one line of `words`; the work's answer is the
    /// line's output.
    InProcess { words: String, work: Work },
}

/// One thing an undo does, with the check it must pass first.
pub(crate) struct Action {
    pub run: ActionRun,
    pub check: Check,
    pub guard: Guard,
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
#[allow(dead_code)] // `Moved` is built by the planners of Tasks 3–5
pub(crate) enum Refusal {
    /// Something moved since the step: the sentence says what.
    Moved(String),
    Cannot(CannotUndo),
    Failed(CoreError),
}

/// What a planner answers: the lines the dialog shows, the actions in order, the saved
/// data the undo uses (logged before the first action), and an undone commit's message.
#[allow(dead_code)] // built by the planners of Tasks 3–5
pub(crate) struct Planned {
    pub lines: Vec<UndoLine>,
    pub actions: Vec<Action>,
    pub notes: Vec<String>,
    pub commit_message: Option<String>,
}

/// What a planner gets: the step to undo, as recorded.
#[allow(dead_code)] // read by the planners of Tasks 3–5
pub(crate) struct PlanCtx<'a> {
    pub repo: &'a Repo,
    pub number: u32,
    pub spec: &'a StepSpec,
    pub title: &'a str,
    pub before: &'a Record,
    pub after: &'a Record,
}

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
#[doc(hidden)]
pub fn kinds_with_a_planner() -> Vec<StepKind> {
    ALL_KINDS
        .iter()
        .copied()
        .filter(|kind| planner(*kind).is_some())
        .collect()
}

/// `paths` joined with `, `; more than five: the first five, then `and 12 more`.
#[allow(dead_code)] // used by the planners of Tasks 3–5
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

const NOTHING: &str = "Nothing to undo in this repository.";
const NOTHING_OLDER: &str =
    "Nothing to undo in this repository: older steps are not kept (only the newest 30).";
const PUBLISHED: &str = "Everything before the push is published; undo stops here.";
const NOT_SUPPORTED: &str = "Cannot be undone: not supported here.";
const DATA_GONE: &str = "Cannot be undone: the data is gone (Git removed it).";
const TARGET_CHANGED: &str = "The newest step changed. Press ⌘Z again.";
/// Why finishing a partly undone step is refused when its checks could not be captured.
const CAPTURE_FAILED: &str =
    "memegit could not look at the files where the undo stopped, so it does not finish it.";
/// The line logged before an undo's first action, its output the saved data it uses.
const NOTES: &str = "memegit notes the saved data this undo uses";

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
             memegit keeps at most {MAX_COPY_FILES})."
        ),
        CannotUndo::UncommittedChanges => {
            "Cannot be undone: there were uncommitted changes.".into()
        }
        CannotUndo::NoCopy => "Cannot be undone: memegit could not keep what undo needs.".into(),
        CannotUndo::AddressHeldPassword => {
            "The old address held a password. It was not kept.".into()
        }
        CannotUndo::ChangedInSettings => {
            "Cannot be undone here: change it in Git flow settings.".into()
        }
        CannotUndo::NameOutsideRule => {
            "Cannot be undone: the remote's name is outside memegit's name rule, so memegit \
             kept nothing to undo it by."
                .into()
        }
        CannotUndo::SettingNotText => {
            "Cannot be undone: a setting of the remote is not text, so memegit could not keep \
             it as it is."
                .into()
        }
        CannotUndo::UpstreamNotKept => {
            "Cannot be undone: the earlier upstream was not one memegit can put back.".into()
        }
        CannotUndo::OnGithub => "Cannot be undone: it was done on GitHub.".into(),
    }
}

/// What a partly undone step still has to do.
pub(crate) struct Remaining {
    pub lines: Vec<UndoLine>,
    pub actions: Arc<Vec<Action>>,
    pub commit_message: Option<String>,
}

/// The step Cmd+Z means, as recorded, taken from the timeline.
struct Targeted {
    number: u32,
    kind: StepKind,
    title: String,
    spec: StepSpec,
    before: Arc<Record>,
    after: Arc<Record>,
    remaining: Option<Arc<Remaining>>,
}

impl Targeted {
    fn undo_title(&self) -> String {
        match self.remaining {
            Some(_) => format!("Finish undo: {}", self.title),
            None => format!("Undo: {}", self.title),
        }
    }

    fn ctx<'a>(&'a self, repo: &'a Repo) -> PlanCtx<'a> {
        PlanCtx {
            repo,
            number: self.number,
            spec: &self.spec,
            title: &self.title,
            before: &self.before,
            after: &self.after,
        }
    }
}

/// What the dialog would show, every check passed.
struct Prepared {
    lines: Vec<UndoLine>,
    actions: Arc<Vec<Action>>,
    notes: Vec<String>,
    commit_message: Option<String>,
}

/// Why an undo stops before it starts.
enum Stop {
    Refuse(String),
    DataGone,
    Failed(CoreError),
}

impl Stop {
    fn from_refusal(refusal: Refusal) -> Stop {
        match refusal {
            Refusal::Moved(sentence) => Stop::Refuse(sentence),
            Refusal::Cannot(CannotUndo::DataGone) => Stop::DataGone,
            Refusal::Cannot(reason) => Stop::Refuse(cannot_sentence(&reason)),
            Refusal::Failed(e) => Stop::Failed(e),
        }
    }

    fn sentence(&self) -> String {
        match self {
            Stop::Refuse(sentence) => sentence.clone(),
            Stop::DataGone => DATA_GONE.into(),
            Stop::Failed(e) => e.message.clone(),
        }
    }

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
fn prepare(repo: &Repo, t: &Targeted) -> std::result::Result<Prepared, Stop> {
    generic_checks(repo, t)?;
    let prepared = match &t.remaining {
        Some(remaining) => Prepared {
            lines: remaining.lines.clone(),
            actions: remaining.actions.clone(),
            notes: Vec::new(),
            commit_message: remaining.commit_message.clone(),
        },
        None => {
            let plan = planner(t.kind).ok_or_else(|| Stop::Refuse(NOT_SUPPORTED.into()))?;
            let planned = plan(&t.ctx(repo)).map_err(Stop::from_refusal)?;
            Prepared {
                lines: planned.lines,
                actions: Arc::new(planned.actions),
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
        })
}

impl RepoWriter {
    /// The repository's steps, newest first, and what Cmd+Z means. The target's first
    /// command comes from its planner, without running any check. An operation finished
    /// or aborted outside the app since the last write is noticed first.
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
                Some(remaining) => remaining.actions.first().map(Action::shown),
                None => planner(t.kind)
                    .and_then(|plan| plan(&t.ctx(self.repo())).ok())
                    .and_then(|planned| planned.actions.first().map(Action::shown)),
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
        let (t, prepared) = blocking(move || {
            let prepared = prepare(&repo, &t);
            (t, prepared)
        })
        .await?;
        let plan = |lines, commands, refusal| UndoPlan {
            step: Some(t.number),
            title: Some(t.undo_title()),
            lines,
            commands,
            refusal,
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
            ),
            Err(stop) => {
                if matches!(stop, Stop::DataGone) {
                    self.data_gone(t.number);
                }
                plan(Vec::new(), Vec::new(), Some(stop.sentence()))
            }
        })
    }

    /// Whether the write a confirmation asks about will be undoable: no while an operation
    /// is in progress or in a sparse checkout or split index; a discard's or hard reset's
    /// copy set must fit the limit. A yes is remembered as the promise the confirmation
    /// made, until the next step records.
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
        self.steps.store.promise(cover.undoable.then_some(request));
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
        })
    }

    /// A check found that Git removed data step `number` needs.
    fn data_gone(&self, number: u32) {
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
        if changed {
            self.steps.notify();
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
        return Err(refused(TARGET_CHANGED));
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
                writer.data_gone(t.number);
            }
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
            return Err(failure);
        }
        let rest = recapture(turn.repo(), &prepared.actions[at..]).await;
        {
            let mut timeline = writer.steps.timeline();
            if let Some(kept) = timeline.get_mut(t.number) {
                kept.undo = UndoState::PartlyUndone;
                kept.remaining = Some(Arc::new(Remaining {
                    lines: prepared.lines.clone(),
                    actions: Arc::new(rest),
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
                "The undo stopped half-way: {} failed: {cause}. Press ⌘Z to finish it.",
                action.shown()
            )),
            detail: Some(detail),
            log_entry: failure.log_entry,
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

/// The actions still to run after one failed, each with the check its guard captures now.
/// Never fails: a guard that cannot capture (an error, or a panic) leaves a check that
/// refuses with its error, so finishing never runs an action unchecked and the step is
/// always left partly undone.
async fn recapture(repo: &Repo, rest: &[Action]) -> Vec<Action> {
    fn refusing(e: CoreError) -> Check {
        Box::new(move |_: &Repo| Err(Refusal::Failed(e.clone())))
    }
    let guards: Vec<(ActionRun, Guard)> = rest
        .iter()
        .map(|a| (a.run.clone(), a.guard.clone()))
        .collect();
    let kept = guards.clone();
    let repo = repo.clone();
    let captured = blocking(move || {
        guards
            .into_iter()
            .map(|(run, guard)| {
                let captured =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| guard(&repo)));
                let check = match captured {
                    Ok(Ok(check)) => check,
                    Ok(Err(e)) => refusing(e),
                    Err(_) => refusing(CoreError::new(ErrorKind::Internal, CAPTURE_FAILED)),
                };
                Action { run, check, guard }
            })
            .collect()
    })
    .await;
    captured.unwrap_or_else(|e| {
        kept.into_iter()
            .map(|(run, guard)| Action {
                run,
                check: refusing(e.clone()),
                guard,
            })
            .collect()
    })
}

/// Why no write made now in `repo` could be undone, whatever its kind: an operation in
/// progress, or a sparse checkout or split index. What a confirmation and the removal's
/// look ask before the press; the step is filed so (see `wrap::undo_state`).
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
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    #[test]
    fn finishing_a_partly_undone_step_does_not_ask_for_head_where_the_step_left_it() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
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
        let repo = Repo::open(&dir).unwrap();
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
                commit_message: None,
            })),
        };
        assert!(generic_checks(&repo, &t).is_ok());

        t.remaining = None;
        assert!(matches!(
            generic_checks(&repo, &t),
            Err(Stop::Refuse(m)) if m == "You are on main now; this step was made on feat."
        ));
    }

    #[test]
    fn the_too_many_files_sentence_names_the_count_and_the_limit() {
        assert_eq!(
            cannot_sentence(&CannotUndo::TooManyFiles { files: 6200 }),
            "Cannot be undone: the changes were too many files to keep a copy (6200 files; \
             memegit keeps at most 5000)."
        );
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

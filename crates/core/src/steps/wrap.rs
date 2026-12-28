//! The wrapper every public write method of [`RepoWriter`] goes through: it takes the
//! turn, records what the kind can change, runs the method with every log entry tagged
//! with its step, records again, files the step and sets every state the call changes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::read::status::{OpKind, in_progress};
use crate::steps::engine::blocking;
use crate::steps::record::{self, Before, HeadRecord, Record, records_run, refuses_without_record};
use crate::steps::scope::{self, MainRule, StepScope};
use crate::steps::spec::{self, StepArgs, StepSpec, main_keys};
use crate::steps::submodules;
use crate::steps::{ANOTHER_PROGRAM, CannotUndo, Step, StepKind, UndoState, files, refs};
use crate::write::history_ops::op_name;
use crate::write::runner::epoch_ms;
use crate::write::{CancelToken, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Result};

/// The refusal of a write whose confirmation may have promised undo, when what undo needs
/// could not be kept.
const NO_RECORD: &str = "GitPerseus could not keep what undo needs, so nothing was changed.";

/// The line a step that keeps gc off logs.
const GC_HELD: &str =
    "GitPerseus keeps Git's automatic gc off in this repository while this step can be undone";

/// The kinds that may be made while an operation is stopped and still be undone.
fn stage_family(kind: StepKind) -> bool {
    matches!(
        kind,
        StepKind::Stage
            | StepKind::Unstage
            | StepKind::StageLines
            | StepKind::UnstageLines
            | StepKind::TakeOurs
            | StepKind::TakeTheirs
            | StepKind::MarkResolved
            | StepKind::MergeTool
    )
}

/// The kinds that can stop part way and leave an operation open.
fn opens_operation(kind: StepKind) -> bool {
    matches!(
        kind,
        StepKind::Merge
            | StepKind::Pull
            | StepKind::Rebase
            | StepKind::CherryPick
            | StepKind::Revert
    )
}

/// The open step a continue, skip or abort joins.
struct Join {
    /// The open step's number.
    number: u32,
    /// The operation it left open.
    op: OpKind,
    /// What the open step was a call of: its after-record is taken again with it.
    spec: StepSpec,
    /// The open step's before-record.
    before: Arc<Record>,
}

/// `elapsed` in whole milliseconds, at most `u32::MAX`.
fn millis(elapsed: Duration) -> u32 {
    u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX)
}

impl RepoWriter {
    /// Calls `listener` whenever the timeline changes (a step filed, a state changed).
    /// Set once; later calls are ignored.
    pub fn on_steps_changed(&self, listener: impl Fn() + Send + Sync + 'static) {
        self.steps.set_listener(Box::new(listener));
    }

    /// Calls `listener` with the paths of the submodules a step left behind: after a step
    /// that moved HEAD, the submodules checked out at another commit than the one HEAD now
    /// records, where HEAD's old commit recorded another one too ([`submodules`]). Called
    /// from a look of its own after the write freed the turn and returned, never once this
    /// writer is gone, at most once per write (a rebase that stops and is
    /// then finished is two), never with an empty list. Set once; later calls are ignored.
    /// With no listener nothing is looked at.
    ///
    /// [`submodules`]: crate::steps::submodules
    pub fn on_submodules_left_behind(
        &self,
        listener: impl Fn(Vec<String>) + Send + Sync + 'static,
    ) {
        let _ = self.steps.behind_listener.set(Arc::new(listener));
    }

    /// Notes, inside the write turn, that a step of `kind` moved HEAD from `before` to
    /// `after`, for [`RepoWriter::tell_left_behind`] to look at once the turn is freed. Only
    /// compares the two records: nothing is read here.
    fn note_head_move(&self, kind: StepKind, before: &HeadRecord, after: &HeadRecord) {
        if self.steps.behind_listener.get().is_none()
            || !submodules::may_leave_behind(kind)
            || !submodules::moved(before, after)
        {
            return;
        }
        let mut pending = self
            .steps
            .behind_pending
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        pending.push((before.clone(), after.clone()));
    }

    /// Takes the HEAD moves the write holding the turn noted ([`RepoWriter::note_head_move`]),
    /// for [`RepoWriter::tell_left_behind`] once the turn is freed. Taken while the turn is
    /// still held: the next write's turn clears whatever a write left (`RepoWriter::take`).
    pub(crate) fn take_head_moves(&self) -> Vec<(HeadRecord, HeadRecord)> {
        std::mem::take(
            &mut *self
                .steps
                .behind_pending
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        )
    }

    /// Starts the look for the submodules the HEAD moves `moves` of one write left behind,
    /// taken together (from the first move's start to the last one's end): one notice per
    /// write. Called with the write turn freed, and returns at once: the look runs on its
    /// own (a blocking task, reads only), so it delays neither the write's result nor the
    /// next write; a write that slips in between can at worst make the notice stale. It
    /// holds the listener weakly: once this writer is gone (its tab closed) nothing is
    /// told. A panic inside it ends only the look. In a repository with no `.gitmodules`
    /// the look is one look at the file system.
    pub(crate) fn tell_left_behind(&self, moves: Vec<(HeadRecord, HeadRecord)>) {
        let (Some(listener), Some((before, _)), Some((_, after))) = (
            self.steps.behind_listener.get(),
            moves.first(),
            moves.last(),
        ) else {
            return;
        };
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let listener = Arc::downgrade(listener);
        let (repo, before, after) = (self.repo().clone(), before.clone(), after.clone());
        let look = runtime.spawn_blocking(move || {
            let paths = submodules::left_behind(&repo, &before, &after);
            if let (false, Some(listener)) = (paths.is_empty(), listener.upgrade()) {
                listener(paths);
            }
        });
        let mut looks = self
            .steps
            .behind_looks
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        looks.retain(|look| !look.is_finished());
        looks.push(look);
    }

    /// Tests: waits until every look for submodules left behind started so far has ended
    /// (and told its listener).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub async fn submodule_looks_done(&self) {
        let looks = std::mem::take(
            &mut *self
                .steps
                .behind_looks
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
        );
        for look in looks {
            let _ = look.await;
        }
    }

    /// Tests: the most content one step copies, in place of [`MAX_COPY_BYTES`].
    ///
    /// [`MAX_COPY_BYTES`]: crate::steps::MAX_COPY_BYTES
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_copy_limit(&self, bytes: u64) {
        self.steps.store.set_limit(bytes);
    }

    /// Tests: the most files one step copies, in place of [`MAX_COPY_FILES`].
    ///
    /// [`MAX_COPY_FILES`]: crate::steps::MAX_COPY_FILES
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_copy_file_limit(&self, files: u32) {
        self.steps.store.set_file_limit(files);
    }

    /// Tests: whether a write holds this repository's turn now.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn turn_held(&self) -> bool {
        self.try_idle_turn().is_none()
    }

    /// Tests: how many times a timeline read ran the target's planner.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn planner_runs(&self) -> u32 {
        self.steps.planner_runs()
    }

    /// Tests: the folder where this writer keeps its index copies.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn undo_folder(&self) -> std::path::PathBuf {
        self.steps.store.dir().to_path_buf()
    }

    /// Tests: step `number`'s before and after records, as `Debug` prints them; `None`
    /// when the step is not kept.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn step_records(&self, number: u32) -> Option<String> {
        let timeline = self.steps.timeline();
        let step = timeline.get(number)?;
        Some(format!("{:?}\n{:?}", step.before, step.after))
    }

    /// Bench: the time the newest step's before and after records took.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn last_record_cost(&self) -> Option<Duration> {
        self.steps.last_cost()
    }

    /// Runs `body` as one step of `spec`'s kind, in this repository's write turn.
    pub(crate) async fn step<T>(
        &self,
        spec: StepSpec,
        body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>,
    ) -> Result<T> {
        let turn = self.turn().await?;
        self.run_step(spec, turn, body).await
    }

    /// [`RepoWriter::step`] whose wait for the turn, and every command, `cancel` can stop.
    pub(crate) async fn step_cancellable<T>(
        &self,
        spec: StepSpec,
        cancel: &CancelToken,
        body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>,
    ) -> Result<T> {
        let turn = self.turn_cancellable(cancel).await?;
        self.run_step(spec, turn, body).await
    }

    /// [`RepoWriter::step`] in `turn`, a turn already taken: for a write that decides from
    /// a look inside the turn whether there is a step at all.
    ///
    /// Boxed, with the body inside: a step holds its records and the body's future across
    /// its awaits (several kilobytes), and every operation is a step, so the operation's
    /// own future, and every command's that awaits it, stays small. One allocation per
    /// step.
    pub(crate) async fn run_step<T>(
        &self,
        spec: StepSpec,
        turn: WriteTurn<'_>,
        body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>,
    ) -> Result<T> {
        Box::pin(async move {
            let (result, tell) = self.run_step_unboxed(spec, &turn, body, false).await;
            let moves = self.take_head_moves();
            drop(turn);
            if tell {
                self.steps.notify();
            }
            self.tell_left_behind(moves);
            result
        })
        .await
    }

    /// One step of a write made of several, each a step of its own, all in `turn`, which
    /// the caller keeps: nothing runs between them. The listener is not told here; the
    /// second value says whether it must be, once the caller has freed the turn (it then
    /// also asks `Steps::take_pending`). Boxed as [`RepoWriter::run_step`].
    pub(crate) async fn run_step_in<T>(
        &self,
        spec: StepSpec,
        turn: &WriteTurn<'_>,
        body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>,
    ) -> (Result<T>, bool) {
        Box::pin(self.run_step_unboxed(spec, turn, body, true)).await
    }

    /// [`RepoWriter::run_step`], unboxed, in `turn`, which the caller frees: the result,
    /// and whether the listener must be told once it has. `deferred`: a part of a write
    /// of several steps ([`RepoWriter::run_step_in`]), which tells the listener nothing
    /// while it holds the turn, not even for a write refused before it runs.
    async fn run_step_unboxed<T>(
        &self,
        mut spec: StepSpec,
        turn: &WriteTurn<'_>,
        body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>,
        deferred: bool,
    ) -> (Result<T>, bool) {
        let clock = Instant::now();
        let started_ms = epoch_ms();
        let repo = self.repo().clone();
        let op_at_start = in_progress(repo.git_dir());
        let (closed_outside, join, number, undone) = {
            let mut timeline = self.steps.timeline();
            // An operation that is no longer in progress ended outside the app.
            let closed_outside = timeline.close_ended_outside(op_at_start);
            let join = match spec.kind {
                StepKind::Continue | StepKind::Skip | StepKind::Abort => {
                    timeline.open().and_then(|(open, op)| {
                        let step = timeline.get(open)?;
                        Some(Join {
                            number: open,
                            op,
                            spec: step.spec.clone(),
                            before: step.before.clone(),
                        })
                    })
                }
                _ => None,
            };
            // Whether an undo finishes its step is read here, in the turn.
            let undone = match &mut spec.args {
                StepArgs::Undo { step, finish } => {
                    let undone = timeline.get(*step);
                    *finish = undone.is_some_and(|s| s.undo == UndoState::PartlyUndone);
                    undone.map(|s| s.title.clone())
                }
                _ => None,
            };
            (closed_outside, join, timeline.next_number(), undone)
        };
        if let Some(join) = join {
            return (self.joined(join, spec.kind, turn, body, clock).await, true);
        }

        let record_clock = Instant::now();
        // What a confirmation was promised holds for the write it was given for only.
        let promised = self.steps.store.redeem(&spec);
        let (store, kept, at) = (self.steps.store.clone(), spec.clone(), repo.clone());
        // A recorder that panicked is a recording that failed.
        let before = blocking(move || record::before(&kept, number, &at, &store, promised))
            .await
            .unwrap_or_else(|e| Before::failed(e, op_at_start));
        let mut record_cost = record_clock.elapsed();
        if let Some(refusal) = refusal(spec.kind, promised, &before) {
            if closed_outside && !deferred {
                self.steps.notify();
            }
            return (Err(refusal), closed_outside && deferred);
        }

        let title = spec::title(
            &spec,
            &before.record.head,
            before.record.in_progress,
            undone.as_deref(),
        );
        let rule = match spec.kind {
            StepKind::Undo => MainRule::FirstAction,
            kind => MainRule::Keys(main_keys(kind)),
        };
        let scope = Arc::new(StepScope::new(number, rule));
        let mut before = before;
        scope.keep_tracked(before.tracked.take());
        if before.failed.is_none() {
            let unborn = matches!(
                before.record.head,
                crate::steps::record::HeadRecord::Unborn(_)
            );
            scope.keep_unborn(Some(unborn));
        }
        let result = scope::with(scope.clone(), body(turn)).await;
        let ok = result.is_ok();
        // What automatic resolution kept belongs to the stop it was made at: after a write
        // that ended the operation or moved it to another stop (a commit that concludes a
        // merge, say), or once the operation ended outside the app, it is removed, in this
        // turn. With no folder this is one look at the disk. The staging kinds change only
        // the index and files, never the stop: they skip it.
        if !stage_family(spec.kind) {
            crate::resolve::ops::tidy(&repo);
        }
        // An undo that changed nothing takes no place in the timeline.
        if spec.kind == StepKind::Undo && !ok && scope.unchanged() {
            self.steps.timeline().skip(number);
            // A check that marked a step's data gone told no one inside the turn.
            return (result, closed_outside || self.steps.take_pending());
        }

        let Before {
            record: before_record,
            cannot,
            holds_gc,
            unsupported,
            failed,
            tracked: _,
        } = before;
        let records = records_run(spec.kind) && failed.is_none() && !unsupported;
        let before_record = Arc::new(before_record);
        let record_clock = Instant::now();
        let (store, kept, at, held) = (
            self.steps.store.clone(),
            spec.clone(),
            repo.clone(),
            before_record.clone(),
        );
        // The body ran: a recorder that panicked must not hide its result.
        let (after, after_failed) =
            blocking(move || record::after(&kept, number, records, &held, &at, &store))
                .await
                .unwrap_or_else(|_| self.after_failed(&before_record));
        record_cost += record_clock.elapsed();
        self.steps.set_last_cost(record_cost);
        let heads = (spec.kind, before_record.head.clone(), after.head.clone());

        let undo = first_state(
            spec.kind,
            &spec.args,
            ok,
            scope.main().is_some(),
            Recorders {
                cannot,
                unsupported,
                failed: failed.is_some(),
                after_failed,
            },
            &before_record,
            &after,
        );
        // A commit that ends the open operation finishes its step: that step's after
        // record is taken again, as a continue that ends it would.
        let open_retake = match (spec.kind, after.in_progress) {
            (StepKind::Commit, None) => {
                let open = {
                    let timeline = self.steps.timeline();
                    timeline.open().and_then(|(open, _)| {
                        let step = timeline.get(open)?;
                        Some((open, step.spec.clone(), step.before.clone()))
                    })
                };
                match open {
                    Some((open, open_spec, open_before)) => {
                        let (store, at) = (self.steps.store.clone(), repo.clone());
                        let held = open_before.clone();
                        Some(
                            blocking(move || {
                                record::after(&open_spec, open, true, &held, &at, &store)
                            })
                            .await
                            .unwrap_or_else(|_| self.after_failed(&open_before)),
                        )
                    }
                    None => None,
                }
            }
            _ => None,
        };

        // The flag is kept whatever the state (`Timeline::holds_gc` asks for an undoable
        // step); the log line says so only once the step can be undone.
        let logs_gc = holds_gc && undo == UndoState::CanBeUndone;
        // A step filed as not undoable never uses its index copies.
        let keeps_copies = !matches!(undo, UndoState::Cannot(_));
        let ended = match (before_record.in_progress, after.in_progress) {
            (Some(kind), None) => Some(kind),
            _ => None,
        };
        let dropped = {
            let mut timeline = self.steps.timeline();
            if let Some(kind) = ended {
                timeline.operation_ended(kind, spec.kind == StepKind::Abort);
            }
            if after.in_progress.is_none()
                && let Some((open, _)) = timeline.open()
                && let Some(step) = timeline.get_mut(open)
            {
                step.undo = match open_retake {
                    Some((retaken, failed)) => {
                        step.after = Arc::new(retaken);
                        if failed {
                            UndoState::Cannot(CannotUndo::NotSupported)
                        } else {
                            UndoState::CanBeUndone
                        }
                    }
                    None => UndoState::Cannot(CannotUndo::EndedBy {
                        title: title.clone(),
                    }),
                };
            }
            timeline.file(Step {
                number,
                kind: spec.kind,
                title,
                spec,
                started_ms,
                duration_ms: millis(clock.elapsed()),
                ok,
                main: scope.main(),
                undo,
                before: before_record,
                after: Arc::new(after),
                holds_gc,
                remaining: None,
            });
            timeline.drop_over_limit()
        };
        for gone in dropped {
            self.steps.store.remove_step(gone);
        }
        if !keeps_copies {
            self.steps.store.remove_step(number);
        }
        if logs_gc {
            scope::with(scope, turn.log_line(GC_HELD, Some(0), "", false)).await;
        }
        let (kind, head_before, head_after) = heads;
        self.note_head_move(kind, &head_before, &head_after);
        (result, true)
    }

    /// A continue, skip or abort that joins the open step: its entries are the open
    /// step's, its time is added to it, and the open step's after record is taken again.
    /// The open step closes when nothing is in progress any more.
    async fn joined<T>(
        &self,
        join: Join,
        kind: StepKind,
        turn: &WriteTurn<'_>,
        body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>,
        clock: Instant,
    ) -> Result<T> {
        let scope = Arc::new(StepScope::joined(join.number));
        let result = scope::with(scope.clone(), body(turn)).await;
        let ok = result.is_ok();
        let (store, repo) = (self.steps.store.clone(), self.repo().clone());
        let Join {
            number,
            op,
            spec,
            before,
        } = join;
        let held = before.clone();
        // The body ran: a recorder that panicked must not hide its result.
        let (after, after_failed) =
            blocking(move || record::after(&spec, number, true, &held, &repo, &store))
                .await
                .unwrap_or_else(|_| self.after_failed(&before));
        // From where the operation started to where it ended or stopped now.
        let heads = (before.head.clone(), after.head.clone());
        let logs_gc = {
            let mut timeline = self.steps.timeline();
            let ended = after.in_progress.is_none();
            let mut logs_gc = false;
            if let Some(step) = timeline.get_mut(number) {
                step.duration_ms = step.duration_ms.saturating_add(millis(clock.elapsed()));
                step.ok = ok;
                step.after = Arc::new(after);
                if ended {
                    step.undo = if kind == StepKind::Abort {
                        UndoState::Cannot(CannotUndo::Aborted(op))
                    } else if !ok {
                        UndoState::Cannot(CannotUndo::EndedBy {
                            title: ANOTHER_PROGRAM.into(),
                        })
                    } else if after_failed {
                        UndoState::Cannot(CannotUndo::NotSupported)
                    } else {
                        UndoState::CanBeUndone
                    };
                    // A step filed in progress says it holds gc once it can be undone.
                    logs_gc = step.holds_gc && step.undo == UndoState::CanBeUndone;
                }
            }
            if ended {
                timeline.operation_ended(op, kind == StepKind::Abort);
            }
            logs_gc
        };
        if logs_gc {
            scope::with(scope, turn.log_line(GC_HELD, Some(0), "", false)).await;
        }
        self.note_head_move(kind, &heads.0, &heads.1);
        result
    }
}

/// Why a write is refused before it runs, if it is: what undo needs could not be kept
/// for a kind whose confirmation may have promised undo (a discard only when it did: its
/// confirmation otherwise said it cannot be undone), or a promised write would not be
/// undoable after all (an operation stopped, or undo became unsupported, after the
/// confirmation).
fn refusal(kind: StepKind, promised: bool, before: &Before) -> Option<CoreError> {
    if let Some(cause) = &before.failed {
        if !refuses_without_record(kind) || (kind == StepKind::Discard && !promised) {
            return None;
        }
        let detail = match &cause.detail {
            Some(detail) => format!("{}\n{detail}", cause.message),
            None => cause.message.clone(),
        };
        // The cause, as a second sentence, names the file the copy could not read.
        return Some(CoreError {
            kind: ErrorKind::Io,
            message: format!("{NO_RECORD} {}", cause.message),
            detail: Some(detail),
            log_entry: None,
            access: None,
        });
    }
    if !promised {
        return None;
    }
    let why = match (before.record.in_progress, before.unsupported) {
        (Some(op), _) => format!("A {} is in progress.", op_name(op)),
        (None, true) => "Undo is not supported in this repository.".to_string(),
        (None, false) => return None,
    };
    Some(CoreError {
        kind: ErrorKind::Io,
        message: format!("{NO_RECORD} {why}"),
        detail: None,
        log_entry: None,
        access: None,
    })
}

impl RepoWriter {
    /// What an after-record that panicked stands as: HEAD as before, the operation in
    /// progress now, and failed.
    fn after_failed(&self, before: &Record) -> (Record, bool) {
        let now = in_progress(self.repo().git_dir());
        (Record::generic(before.head.clone(), now), true)
    }
}

/// What the recorders said about a step.
struct Recorders {
    /// The kind's recorders said the step will not be undoable.
    cannot: Option<CannotUndo>,
    /// Sparse checkout or split index.
    unsupported: bool,
    /// The before-record failed.
    failed: bool,
    /// The after-record failed.
    after_failed: bool,
}

/// The state a step is filed with: the first rule below that applies decides it.
/// `ran_main`: the step logged a command of its own kind's (see `main_keys`).
fn first_state(
    kind: StepKind,
    spec_args: &StepArgs,
    ok: bool,
    ran_main: bool,
    before: Recorders,
    before_record: &Record,
    after: &Record,
) -> UndoState {
    let cannot = UndoState::Cannot;
    // A pull request's head fetched into `pr/N` made or moved that branch.
    if kind == StepKind::Fetch && ok && matches!(spec_args, StepArgs::PullHead { .. }) {
        return cannot(CannotUndo::FetchedPullRequest);
    }
    match kind {
        StepKind::Push | StepKind::DeleteRemoteBranch if ok => {
            return cannot(CannotUndo::LeftThisMachine);
        }
        StepKind::Push | StepKind::DeleteRemoteBranch | StepKind::Fetch => {
            return cannot(CannotUndo::NothingToUndo);
        }
        StepKind::PullRequestMerge if ok => return cannot(CannotUndo::OnGithub),
        StepKind::PullRequestMerge => return cannot(CannotUndo::NothingToUndo),
        StepKind::Undo => return cannot(CannotUndo::UndoOfUndo),
        // Once a `git config` ran (failed part-way or not), its settings are changed
        // again in the Git flow settings dialog. Refused before Git ran: it changed nothing.
        StepKind::FlowSetup if ran_main => return cannot(CannotUndo::ChangedInSettings),
        StepKind::FlowSetup => return cannot(CannotUndo::NothingToUndo),
        // Not joined: no open step of this operation.
        StepKind::Continue | StepKind::Skip | StepKind::Abort => {
            return cannot(match before_record.in_progress {
                Some(op) => CannotUndo::NotStartedHere(op),
                None => CannotUndo::NothingToUndo,
            });
        }
        _ => {}
    }
    let unchanged = before_record.head == after.head
        && before_record.in_progress == after.in_progress
        && !refs::changed(&before_record.refs, &after.refs)
        && !files::changed(&before_record.files, &after.files);
    if before.unsupported {
        return cannot(CannotUndo::NotSupported);
    }
    // A remote step refused before Git ran changed nothing: what its record could not keep
    // (a password, a name outside the rule) is not lost, so it is not said.
    if !ok
        && unchanged
        && matches!(
            kind,
            StepKind::RemoteRename | StepKind::RemoteSetAddress | StepKind::RemoteRemove
        )
    {
        return cannot(CannotUndo::NothingToUndo);
    }
    if let Some(reason) = before.cannot {
        return cannot(reason);
    }
    if before.after_failed {
        return cannot(CannotUndo::NotSupported);
    }
    if before.failed {
        return cannot(CannotUndo::NoCopy);
    }
    if let Some(op) = before_record.in_progress
        && !stage_family(kind)
    {
        return cannot(CannotUndo::MadeDuringOperation(op));
    }
    // A merge tool closed without changing anything: nothing for Cmd+Z to stop at.
    if (!ok || kind == StepKind::MergeTool) && unchanged {
        return cannot(CannotUndo::NothingToUndo);
    }
    if opens_operation(kind)
        && before_record.in_progress.is_none()
        && let Some(op) = after.in_progress
    {
        return UndoState::InProgress(op);
    }
    UndoState::CanBeUndone
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::Repo;
    use crate::oplog::OpLog;
    use crate::platform;
    use crate::steps::record::HeadRecord;
    use crate::write::{EnvSource, FastForward, GitRunner, OpOutcome};

    /// `git args` in `dir` with no user or system config; returns trimmed stdout.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = crate::test_env::git(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// A recorder that panics after the body ran does not hide the body's result: the
    /// write happened, so its answer is returned, and the step cannot be undone.
    #[tokio::test]
    async fn a_recorder_panic_after_the_write_keeps_the_writes_answer() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        let env = crate::test_env::git_env(&dir);
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        let writer = RepoWriter::new(Repo::open_isolated(&dir).unwrap(), Arc::new(runner), 1);
        writer.steps.store.panic_after_for_tests();
        writer.stage(&["a.txt".into()]).await.unwrap();
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]), "a.txt");
        let timeline = writer.steps.timeline();
        assert_eq!(
            timeline.get(1).unwrap().undo,
            UndoState::Cannot(CannotUndo::NotSupported)
        );
    }

    #[tokio::test]
    async fn a_commit_that_ends_a_merge_takes_the_merge_steps_after_record_again() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            git(&dir, &["config", key, value]);
        }
        let commit = |content: &str, message: &str| {
            std::fs::write(dir.join("a.txt"), content).unwrap();
            git(&dir, &["commit", "-q", "-a", "-m", message]);
        };
        std::fs::write(dir.join("a.txt"), "base\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "base"]);
        git(&dir, &["switch", "-q", "-c", "other"]);
        commit("other\n", "other change");
        git(&dir, &["switch", "-q", "main"]);
        commit("main\n", "main change");

        let env = crate::test_env::git_env(&dir);
        let oplog = Arc::new(OpLog::new(|_| {}));
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            oplog,
            None,
            None,
        );
        let writer = RepoWriter::new(Repo::open_isolated(&dir).unwrap(), Arc::new(runner), 1);
        assert_eq!(
            writer.merge("other", FastForward::Never).await.unwrap(),
            OpOutcome::Conflicts
        );
        let stopped = writer.steps.timeline().get(1).unwrap().after.head.clone();
        std::fs::write(dir.join("a.txt"), "resolved\n").unwrap();
        writer.conflict_mark_resolved("a.txt").await.unwrap();
        writer.commit("merge", false).await.unwrap();

        let merged = gix::ObjectId::from_hex(git(&dir, &["rev-parse", "HEAD"]).as_bytes()).unwrap();
        let timeline = writer.steps.timeline();
        let step = timeline.get(1).unwrap();
        assert_eq!(step.undo, UndoState::CanBeUndone);
        assert_ne!(step.after.head, stopped);
        assert_eq!(
            step.after.head,
            HeadRecord::Branch {
                name: "main".into(),
                id: merged
            }
        );
        assert_eq!(step.after.in_progress, None);
    }

    /// A HEAD move noted by a write that never told it (dropped or panicked before its turn
    /// was freed) is cleared when the next turn is taken: the next write does not tell it.
    #[tokio::test]
    async fn a_move_a_lost_write_noted_is_not_told_by_the_next() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        // A submodule checked out at C1, in a superproject whose HEAD (B) and index record
        // C2, where its parent A recorded C1: B's move from A left it behind.
        let sub = dir.join("sm");
        std::fs::create_dir_all(&sub).unwrap();
        git(&sub, &["init", "-q", "-b", "main"]);
        let commit = |at: &Path, message: &str| {
            git(
                at,
                &[
                    "-c",
                    "user.name=T",
                    "-c",
                    "user.email=t@e",
                    "commit",
                    "-q",
                    "--allow-empty",
                    "-m",
                    message,
                ],
            );
            git(at, &["rev-parse", "HEAD"])
        };
        let c1 = commit(&sub, "c1");
        let c2 = commit(&sub, "c2");
        git(&sub, &["checkout", "-q", &c1]);
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(
            dir.join(".gitmodules"),
            "[submodule \"sm\"]\n\tpath = sm\n\turl = ./sm\n",
        )
        .unwrap();
        git(&dir, &["add", ".gitmodules"]);
        let gitlink = |id: &str| format!("160000,{id},sm");
        git(
            &dir,
            &["update-index", "--add", "--cacheinfo", &gitlink(&c1)],
        );
        let a = commit(&dir, "a");
        git(&dir, &["update-index", "--cacheinfo", &gitlink(&c2)]);
        let b = commit(&dir, "b");
        let head = |id: &str| HeadRecord::Branch {
            name: "main".into(),
            id: gix::ObjectId::from_hex(id.as_bytes()).unwrap(),
        };

        let env = crate::test_env::git_env(&dir);
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        let writer = RepoWriter::new(Repo::open_isolated(&dir).unwrap(), Arc::new(runner), 1);
        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let into = heard.clone();
        writer.on_submodules_left_behind(move |paths| into.lock().unwrap().push(paths));
        let told = async || {
            writer.submodule_looks_done().await;
            std::mem::take(&mut *heard.lock().unwrap())
        };

        // The move, told: the look finds `sm`.
        writer.note_head_move(StepKind::Switch, &head(&a), &head(&b));
        let moves = writer.take_head_moves();
        writer.tell_left_behind(moves);
        assert_eq!(told().await, [vec!["sm".to_string()]]);

        // The same move, left by a write that never told it; the next write takes the turn.
        writer.note_head_move(StepKind::Switch, &head(&a), &head(&b));
        let turn = writer.turn().await.unwrap();
        let moves = writer.take_head_moves();
        drop(turn);
        assert!(moves.is_empty());
        writer.tell_left_behind(moves);
        std::fs::write(dir.join("x.txt"), "x\n").unwrap();
        writer.stage(&["x.txt".into()]).await.unwrap();
        assert_eq!(told().await, Vec::<Vec<String>>::new());
    }
}

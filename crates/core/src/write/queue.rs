//! One write queue per open repository: commands run one at a time, in the order
//! they arrived. A write is never one command: it is checks, a command and the reading of
//! the result, so it takes the turn once, makes every check that decides what it does
//! inside that turn, and only then runs Git. A check made before the turn may be repeated
//! inside it, never replaced by it.
//!
//! Any write can be cancelled: run it inside [`cancellable`] and cancel the token. The
//! token stops the write while it waits for its turn and ends the `git` command it is
//! running (see [`GitRunner::run`]); the write then fails as `Cancelled` and its turn is
//! released.

use std::sync::Arc;

use crate::Result;
use crate::prompt::{PromptAsker, PromptContext, PromptOperation};
use crate::repo::Repo;
use crate::steps::Steps;
use crate::write::runner::{CancelToken, GitCmd, GitOutput, GitRunner};

tokio::task_local! {
    /// The token that cancels the writes run inside [`cancellable`].
    static WRITE_CANCEL: CancelToken;
}

/// Runs `write`, any write of a [`RepoWriter`] (one method call, with every command and
/// turn it takes), so that `cancel` can stop it: waiting for a turn, and every command
/// the turn runs, end as `Cancelled` once `cancel` fires. Writes started outside this
/// cannot be cancelled, except those that take a token themselves (fetch, pull, push).
pub async fn cancellable<F: Future>(cancel: CancelToken, write: F) -> F::Output {
    WRITE_CANCEL.scope(cancel, write).await
}

/// The token of the enclosing [`cancellable`], else one that never fires.
fn current_cancel() -> CancelToken {
    WRITE_CANCEL
        .try_with(CancelToken::clone)
        .unwrap_or_default()
}

/// Runs `git` commands in one repository, one at a time.
pub struct RepoWriter {
    /// The repository every command of this queue runs in (its working tree is the
    /// command's working directory).
    repo: Repo,
    /// The runner shared by every repository's queue: it starts, logs and redacts.
    runner: Arc<GitRunner>,
    /// The id of the tab this repository is open in, given to the prompts it raises.
    repo_id: u32,
    /// Held for the whole of each command, or of each [`WriteTurn`]. Fair, so turns
    /// are taken in arrival order; never poisoned, so a command that panics frees the
    /// queue as it unwinds.
    turn: tokio::sync::Mutex<()>,
    /// The task holding the turn, when it is a tokio task: lets debug builds catch a
    /// task that waits for a turn it already holds, which would wait forever.
    holder: std::sync::Mutex<Option<tokio::task::Id>>,
    /// Who waits for the turn, and the background fetch holding it, if one does: a write
    /// asking for the turn stops that fetch, and a background fetch never takes the turn
    /// while a write waits for it (see [`RepoWriter::try_background_turn`]).
    background: std::sync::Mutex<Background>,
    /// The failure lines the last background fetch logged, each with the remote it was
    /// for (`None`: the whole fetch, before any remote's): a failure replaces the line
    /// before it only when that line was not another remote's.
    pub(super) fetch_lines: std::sync::Mutex<Vec<(u64, Option<String>)>>,
    /// The network runs against a remote (a fetch, a pull's fetch, a push) not yet taken
    /// by [`RepoWriter::take_remote_runs`], oldest first, at most [`REMOTE_RUNS_KEPT`]: so
    /// the app can tell, once an operation ended, which remotes it failed or succeeded
    /// against. Holds names only (each one `git remote` listed), never an address.
    remote_runs: std::sync::Mutex<Vec<RemoteRun>>,
    /// The repository's timeline of steps, the folder for undo's copies, and the
    /// listener told when the timeline changes. Lives exactly as long as the tab.
    pub(crate) steps: Steps,
}

/// The most entries [`RepoWriter::remote_runs`] keeps: runs no one takes (a test's) drop
/// off the front.
const REMOTE_RUNS_KEPT: usize = 64;

/// One network run against a remote, as [`RepoWriter::take_remote_runs`] gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRun {
    /// The operation it was part of (`None`: the background fetch, or a run given none).
    pub op_id: Option<String>,
    /// The remote's name, one `git remote` listed and that may reach Git.
    pub remote: String,
    /// Whether it was a push (else a fetch).
    pub push: bool,
    /// Whether Git's run ended well.
    pub ok: bool,
}

/// One repository's write turn, held until dropped (also on an error, a panic, or a
/// dropped future), so several steps (checks, a command, reading the result) happen
/// with no other write in between.
///
/// While a turn is held, run commands through [`WriteTurn::run`]. Calling
/// [`RepoWriter::run`] or [`RepoWriter::turn`] from the task that holds a turn waits for
/// that same turn and never finishes; debug builds panic instead.
pub struct WriteTurn<'a> {
    /// The queue whose turn this is.
    writer: &'a RepoWriter,
    /// Stops the commands [`WriteTurn::run`] runs: the token the turn was taken with.
    cancel: CancelToken,
    /// The turn itself: the queue is free again only when this guard is dropped, after
    /// `Drop for WriteTurn` has cleared the holder.
    _turn: tokio::sync::MutexGuard<'a, ()>,
    /// Taken by [`RepoWriter::try_background_turn`]: dropping it clears
    /// [`Background::running`].
    background: bool,
}

/// See [`RepoWriter::background`].
#[derive(Default)]
struct Background {
    /// How many writes are waiting for the turn now.
    wanting: usize,
    /// The token of the background fetch holding the turn.
    running: Option<CancelToken>,
}

/// A write's place in [`Background::wanting`] while it waits for the turn.
struct Wanting<'a>(&'a RepoWriter);

impl Drop for Wanting<'_> {
    fn drop(&mut self) {
        self.0.background().wanting -= 1;
    }
}

impl RepoWriter {
    /// The queue of `repo`, open in the tab with id `repo_id`: credential prompts its
    /// commands raise name that tab. Its undo copies go to a folder of its own,
    /// `<git dir>/perseus/undo/<pid>-<random>/`; starting removes the folders of
    /// processes that have ended, never one of a live process. A folder an interactive
    /// rebase left when the app was killed is removed, or remembered until no rebase needs
    /// it ([`rebase_interactive::tidy_at_open`](super::rebase_interactive::tidy_at_open)).
    pub fn new(repo: Repo, runner: Arc<GitRunner>, repo_id: u32) -> RepoWriter {
        let steps = Steps::new(repo.git_dir());
        steps.store.sweep();
        super::rebase_interactive::tidy_at_open(repo.git_dir());
        RepoWriter {
            repo,
            runner,
            repo_id,
            turn: tokio::sync::Mutex::new(()),
            holder: std::sync::Mutex::new(None),
            background: std::sync::Mutex::new(Background::default()),
            fetch_lines: std::sync::Mutex::new(Vec::new()),
            remote_runs: std::sync::Mutex::new(Vec::new()),
            steps,
        }
    }

    /// Runs `cmd` in the working tree once every earlier command has finished;
    /// cancellable inside [`cancellable`].
    pub async fn run(&self, cmd: GitCmd) -> Result<GitOutput> {
        self.run_cancellable(cmd, &current_cancel()).await
    }

    /// [`RepoWriter::run`] that `cancel` can stop, while waiting for its turn or
    /// while running.
    pub async fn run_cancellable(&self, cmd: GitCmd, cancel: &CancelToken) -> Result<GitOutput> {
        let turn = self.turn_cancellable(cancel).await?;
        turn.run_cancellable(cmd, cancel).await
    }

    /// Waits for this repository's write turn and holds it until the result is dropped.
    /// Inside [`cancellable`], its token stops the wait (`Cancelled`) and every command
    /// the turn runs.
    pub async fn turn(&self) -> Result<WriteTurn<'_>> {
        self.turn_cancellable(&current_cancel()).await
    }

    /// [`RepoWriter::turn`] that `cancel` can stop while it waits; the turn's commands
    /// run with `cancel` too.
    ///
    /// A background fetch holding the turn is stopped as soon as this asks for it.
    pub async fn turn_cancellable(&self, cancel: &CancelToken) -> Result<WriteTurn<'_>> {
        self.assert_not_holding();
        let _wanting = self.want();
        let guard = tokio::select! {
            guard = self.turn.lock() => guard,
            _ = cancel.cancelled() => {
                return Err(crate::CoreError::new(
                    crate::ErrorKind::Cancelled,
                    "The Git command was cancelled.",
                ));
            }
        };
        Ok(self.take(guard, cancel.clone(), false))
    }

    /// The turn for a background fetch, run with `cancel`: only when no write holds it or
    /// waits for it now; `None` otherwise. Until the turn is dropped, a write that asks
    /// for it cancels `cancel`, so the fetch ends and the write goes ahead.
    pub(crate) fn try_background_turn(&self, cancel: &CancelToken) -> Option<WriteTurn<'_>> {
        let guard = self.turn.try_lock().ok()?;
        // Decided under the same lock a write takes to count itself as waiting, so a
        // write either is counted here or finds this fetch's token to cancel.
        let mut background = self.background();
        if background.wanting > 0 {
            return None;
        }
        background.running = Some(cancel.clone());
        drop(background);
        Some(self.take(guard, cancel.clone(), true))
    }

    /// Counts a write as waiting until the result is dropped, and stops the background
    /// fetch holding the turn, if one does.
    fn want(&self) -> Wanting<'_> {
        let mut background = self.background();
        background.wanting += 1;
        if let Some(running) = &background.running {
            running.cancel();
        }
        Wanting(self)
    }

    /// The waiting count and the background fetch's token, locked. A panic while it was
    /// held does not poison it: the counts stay usable.
    fn background(&self) -> std::sync::MutexGuard<'_, Background> {
        self.background.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wraps a turn just won: records the calling task as its holder (for
    /// `assert_not_holding`) and keeps `cancel` for the turn's commands. `background`: the
    /// turn is a background fetch's, so dropping it clears `Background::running`.
    fn take<'a>(
        &'a self,
        guard: tokio::sync::MutexGuard<'a, ()>,
        cancel: CancelToken,
        background: bool,
    ) -> WriteTurn<'a> {
        *self.holder.lock().unwrap_or_else(|e| e.into_inner()) = tokio::task::try_id();
        // A HEAD move a dropped or panicked write noted is not this turn's to tell.
        self.take_head_moves();
        WriteTurn {
            writer: self,
            cancel,
            _turn: guard,
            background,
        }
    }

    /// The write turn, only if no write holds it now: for a short look that must not run
    /// while a write is under way (its command may be changing what is looked at).
    pub(crate) fn try_idle_turn(&self) -> Option<tokio::sync::MutexGuard<'_, ()>> {
        self.turn.try_lock().ok()
    }

    /// Debug builds: panics when the calling task already holds the turn.
    fn assert_not_holding(&self) {
        if cfg!(debug_assertions)
            && let Some(id) = tokio::task::try_id()
        {
            let holder = *self.holder.lock().unwrap_or_else(|e| e.into_inner());
            assert!(
                holder != Some(id),
                "a task waited for the write turn it already holds; use WriteTurn::run"
            );
        }
    }

    /// `text` with registered secrets and URL credentials removed: apply it to any
    /// [`GitOutput`] text before it is shown or emitted.
    pub fn redact(&self, text: &str) -> String {
        self.runner.redact(text)
    }

    /// The repository this queue writes to.
    pub fn repo(&self) -> &Repo {
        &self.repo
    }

    /// How a status read for this repository runs `git status` when it may not read
    /// in-process; see [`GitRunner::git_status`].
    pub(crate) fn git_status(&self) -> crate::read::status::GitStatus {
        self.runner.git_status()
    }
}

impl Drop for RepoWriter {
    /// The tab closed: its steps end, and so do the copies they kept (this writer's
    /// folder only).
    fn drop(&mut self) {
        self.steps.store.remove_own();
    }
}

impl RepoWriter {
    /// The network runs of operation `op_id` (`None`: those of the background fetch) since
    /// they were last taken, oldest first, each with its remote and whether it ended well;
    /// taken, so each is given once.
    pub fn take_remote_runs(&self, op_id: Option<&str>) -> Vec<RemoteRun> {
        let mut runs = self.remote_runs.lock().unwrap_or_else(|e| e.into_inner());
        let (taken, kept) = runs
            .drain(..)
            .partition(|r: &RemoteRun| r.op_id.as_deref() == op_id);
        *runs = kept;
        taken
    }
}

impl WriteTurn<'_> {
    /// Notes a network run of operation `op_id` against remote `remote`, a push (`push`)
    /// or a fetch, that ended well (`ok`) or not, for [`RepoWriter::take_remote_runs`].
    pub(crate) fn note_remote_run(&self, op_id: Option<&str>, remote: &str, push: bool, ok: bool) {
        let mut runs = self
            .writer
            .remote_runs
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if runs.len() >= REMOTE_RUNS_KEPT {
            runs.remove(0);
        }
        runs.push(RemoteRun {
            op_id: op_id.map(str::to_string),
            remote: remote.to_string(),
            push,
            ok,
        });
    }

    /// Runs `cmd` in the working tree within this turn; the token the turn was taken
    /// with can stop it.
    pub async fn run(&self, cmd: GitCmd) -> Result<GitOutput> {
        self.run_cancellable(cmd, &self.cancel).await
    }

    /// [`WriteTurn::run`] that `cancel` can stop. A prompt it raises says
    /// [`PromptOperation::OtherGitCommand`].
    pub async fn run_cancellable(&self, cmd: GitCmd, cancel: &CancelToken) -> Result<GitOutput> {
        self.run_as(cmd, PromptOperation::OtherGitCommand, None, cancel)
            .await
    }

    /// [`WriteTurn::run_cancellable`] for a run that is part of `operation`, named
    /// `op_id` when it has one: a prompt it raises says so.
    pub async fn run_as(
        &self,
        mut cmd: GitCmd,
        operation: PromptOperation,
        op_id: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<GitOutput> {
        let writer = self.writer;
        cmd.hold_gc |= writer.steps.holds_gc();
        let context = PromptContext {
            op_id: op_id.map(str::to_string),
            operation,
            asker: PromptAsker::Repository {
                id: writer.repo_id,
                name: writer.repo.name(),
            },
        };
        writer
            .runner
            .run(writer.repo.workdir(), cmd, context, cancel)
            .await
    }

    /// The repository this turn writes to.
    pub fn repo(&self) -> &Repo {
        &self.writer.repo
    }

    /// Records `words`, a line about work GitPerseus did in-process, in the operation log,
    /// tagged with this repository and the current step. `action`: the line is one of an
    /// undo's actions, so it may be the step's main entry (only for a step whose main
    /// command is its first action). Returns the entry's `seq`.
    pub(crate) async fn log_line(
        &self,
        words: &str,
        exit_code: Option<i32>,
        output: &str,
        action: bool,
    ) -> u64 {
        self.writer
            .runner
            .log_line(Some(self.writer.repo_id), words, exit_code, output, action)
    }

    /// The runner this turn's commands run with.
    pub(crate) fn runner(&self) -> &GitRunner {
        &self.writer.runner
    }

    /// The id of the tab this repository is open in.
    pub(crate) fn repo_id(&self) -> u32 {
        self.writer.repo_id
    }

    /// How a status read in this turn runs `git status`; see
    /// [`GitRunner::git_status`].
    pub fn git_status(&self) -> crate::read::status::GitStatus {
        self.writer.runner.git_status()
    }

    /// The token the turn was taken with, which stops its commands.
    pub fn cancel(&self) -> &CancelToken {
        &self.cancel
    }

    /// See [`GitRunner::failure`]; `SignInFailed` (the design's sentence, nothing of
    /// Git's) for a sign-in run that failed as [`GitOutput::sign_in_failed`] says, and
    /// `GitFailed` with [`PUSH_DENIED`](crate::write::runner::PUSH_DENIED) for one that
    /// [`GitOutput::push_denied`] says.
    pub fn failure(&self, out: &GitOutput, args: &[String]) -> crate::CoreError {
        if out.sign_in_failed {
            return crate::write::runner::sign_in_failure(Some(out.log_entry));
        }
        if out.push_denied {
            return crate::write::runner::push_denied_failure(Some(out.log_entry));
        }
        self.writer.runner.failure(
            args,
            Some(out.code),
            &out.stderr,
            out.prompt_refused,
            Some(out.log_entry),
        )
    }
}

impl Drop for WriteTurn<'_> {
    fn drop(&mut self) {
        // Runs before the guard field is dropped, so the turn is never free while
        // still marked as held.
        *self.writer.holder.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if self.background {
            self.writer.background().running = None;
        }
    }
}

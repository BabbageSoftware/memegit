//! One write queue per open repository: commands run one at a time, in the order
//! they arrived (§7.2).

use std::sync::Arc;

use crate::Result;
use crate::prompt::{PromptAsker, PromptContext, PromptOperation};
use crate::repo::Repo;
use crate::write::runner::{CancelToken, GitCmd, GitOutput, GitRunner};

/// Runs `git` commands in one repository, one at a time.
pub struct RepoWriter {
    repo: Repo,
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
}

/// One repository's write turn, held until dropped (also on an error, a panic, or a
/// dropped future), so several steps (checks, a command, reading the result) happen
/// with no other write in between.
///
/// While a turn is held, run commands through [`WriteTurn::run`]. Calling
/// [`RepoWriter::run`] or [`RepoWriter::turn`] from the task that holds a turn waits for
/// that same turn and never finishes; debug builds panic instead.
pub struct WriteTurn<'a> {
    writer: &'a RepoWriter,
    _turn: tokio::sync::MutexGuard<'a, ()>,
}

impl RepoWriter {
    /// The queue of `repo`, open in the tab with id `repo_id`: credential prompts its
    /// commands raise name that tab.
    pub fn new(repo: Repo, runner: Arc<GitRunner>, repo_id: u32) -> RepoWriter {
        RepoWriter {
            repo,
            runner,
            repo_id,
            turn: tokio::sync::Mutex::new(()),
            holder: std::sync::Mutex::new(None),
        }
    }

    /// Runs `cmd` in the working tree once every earlier command has finished.
    pub async fn run(&self, cmd: GitCmd) -> Result<GitOutput> {
        self.run_cancellable(cmd, &CancelToken::new()).await
    }

    /// [`RepoWriter::run`] that `cancel` can stop, while waiting for its turn or
    /// while running.
    pub async fn run_cancellable(&self, cmd: GitCmd, cancel: &CancelToken) -> Result<GitOutput> {
        let turn = self.turn_cancellable(cancel).await?;
        turn.run_cancellable(cmd, cancel).await
    }

    /// Waits for this repository's write turn and holds it until the result is dropped.
    pub async fn turn(&self) -> WriteTurn<'_> {
        self.assert_not_holding();
        let guard = self.turn.lock().await;
        self.take(guard)
    }

    /// [`RepoWriter::turn`] that `cancel` can stop while it waits.
    pub async fn turn_cancellable(&self, cancel: &CancelToken) -> Result<WriteTurn<'_>> {
        self.assert_not_holding();
        let guard = tokio::select! {
            guard = self.turn.lock() => guard,
            _ = cancel.cancelled() => {
                return Err(crate::CoreError::new(
                    crate::ErrorKind::Cancelled,
                    "The Git command was cancelled.",
                ));
            }
        };
        Ok(self.take(guard))
    }

    fn take<'a>(&'a self, guard: tokio::sync::MutexGuard<'a, ()>) -> WriteTurn<'a> {
        *self.holder.lock().unwrap_or_else(|e| e.into_inner()) = tokio::task::try_id();
        WriteTurn {
            writer: self,
            _turn: guard,
        }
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
}

impl WriteTurn<'_> {
    /// Runs `cmd` in the working tree within this turn.
    pub async fn run(&self, cmd: GitCmd) -> Result<GitOutput> {
        self.run_cancellable(cmd, &CancelToken::new()).await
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
        cmd: GitCmd,
        operation: PromptOperation,
        op_id: Option<&str>,
        cancel: &CancelToken,
    ) -> Result<GitOutput> {
        let writer = self.writer;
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

    /// See [`GitRunner::failure`].
    pub fn failure(&self, out: &GitOutput, args: &[String]) -> crate::CoreError {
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
    }
}

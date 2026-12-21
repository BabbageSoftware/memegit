//! One write queue per open repository: commands run one at a time, in the order
//! they arrived (§7.2).

use std::sync::Arc;

use crate::Result;
use crate::repo::Repo;
use crate::write::runner::{CancelToken, GitCmd, GitOutput, GitRunner};

/// Runs `git` commands in one repository, one at a time.
pub struct RepoWriter {
    repo: Repo,
    runner: Arc<GitRunner>,
    /// Held for the whole of each command. Fair, so commands run in arrival order;
    /// never poisoned, so a command that panics frees the queue as it unwinds.
    turn: tokio::sync::Mutex<()>,
}

impl RepoWriter {
    pub fn new(repo: Repo, runner: Arc<GitRunner>) -> RepoWriter {
        RepoWriter {
            repo,
            runner,
            turn: tokio::sync::Mutex::new(()),
        }
    }

    /// Runs `cmd` in the working tree once every earlier command has finished.
    pub async fn run(&self, cmd: GitCmd) -> Result<GitOutput> {
        self.run_cancellable(cmd, &CancelToken::new()).await
    }

    /// [`RepoWriter::run`] that `cancel` can stop, while waiting for its turn or
    /// while running.
    pub async fn run_cancellable(&self, cmd: GitCmd, cancel: &CancelToken) -> Result<GitOutput> {
        let _turn = tokio::select! {
            turn = self.turn.lock() => turn,
            _ = cancel.cancelled() => {
                return Err(crate::CoreError::new(
                    crate::ErrorKind::Cancelled,
                    "The Git command was cancelled.",
                ));
            }
        };
        self.runner.run(self.repo.workdir(), cmd, cancel).await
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

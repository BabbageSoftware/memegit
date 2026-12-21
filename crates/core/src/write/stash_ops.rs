//! Saving, applying, popping and dropping stash entries.
//!
//! Entries are named to Git as `stash@{index}`, built from a number checked against the
//! stash before Git runs, so nothing the interface sends can be read as an option.

use crate::read::read_error;
use crate::write::history_ops::{OpOutcome, ensure_not_stopped, refused};
use crate::write::{GitCmd, RepoWriter};
use crate::{Repo, Result};

impl RepoWriter {
    /// `git stash push --include-untracked`: saves staged, unstaged and untracked
    /// changes, with `message` when given, and leaves a clean working tree. Fails, and
    /// leaves no entry, when there is nothing to stash.
    pub async fn stash_save(&self, message: Option<&str>) -> Result<()> {
        let before = stash_len(self.repo())?;
        let mut args = vec![
            "stash".to_string(),
            "push".into(),
            "--include-untracked".into(),
        ];
        if let Some(message) = message.filter(|m| !m.trim().is_empty()) {
            args.push(format!("--message={message}"));
        }
        args.push("--".into());
        self.run(GitCmd::new(args)).await?;
        // Git reports "No local changes to save" and succeeds; the stash is unchanged.
        if stash_len(self.repo())? == before {
            return Err(refused("There are no local changes to stash."));
        }
        Ok(())
    }

    /// `git stash apply stash@{index}`: restores the entry's changes and keeps it.
    /// `Conflicts` when the changes conflict with the working tree; the entry is kept.
    pub async fn stash_apply(&self, index: u32) -> Result<OpOutcome> {
        let entry = self.stash_entry(index)?;
        ensure_not_stopped(self.repo())?;
        self.run_may_stop(GitCmd::new(["stash", "apply", entry.as_str()]))
            .await
    }

    /// `git stash pop stash@{index}`: restores the entry's changes and drops it.
    /// `Conflicts` when the changes conflict with the working tree; the entry is then
    /// kept, as Git keeps it.
    pub async fn stash_pop(&self, index: u32) -> Result<OpOutcome> {
        let entry = self.stash_entry(index)?;
        ensure_not_stopped(self.repo())?;
        self.run_may_stop(GitCmd::new(["stash", "pop", entry.as_str()]))
            .await
    }

    /// `git stash drop stash@{index}`: deletes the entry without applying it. The
    /// interface confirms first.
    pub async fn stash_drop(&self, index: u32) -> Result<()> {
        let entry = self.stash_entry(index)?;
        self.run(GitCmd::new(["stash", "drop", entry.as_str()]))
            .await
            .map(|_| ())
    }

    /// `stash@{index}`, or an error when the stash has no entry `index`.
    fn stash_entry(&self, index: u32) -> Result<String> {
        if index >= stash_len(self.repo())? {
            return Err(refused(format!("There is no stash entry {index}.")));
        }
        Ok(format!("stash@{{{index}}}"))
    }
}

/// How many entries the stash holds: the lines of its reflog.
fn stash_len(repo: &Repo) -> Result<u32> {
    let gix = repo.gix();
    let Some(reference) = gix
        .try_find_reference("refs/stash")
        .map_err(|e| read_error("Could not read the stash.", e))?
    else {
        return Ok(0);
    };
    let mut platform = reference.log_iter();
    let Some(lines) = platform
        .rev()
        .map_err(|e| read_error("Could not read the stash.", e))?
    else {
        return Ok(0);
    };
    Ok(u32::try_from(lines.count()).unwrap_or(u32::MAX))
}

//! Saving, applying, popping and dropping stash entries.
//!
//! An entry is chosen by its index and its commit id as last listed; inside the write
//! turn, `stash@{index}` must still be that commit, so an entry saved meanwhile can never
//! make the person's choice act on another entry. Entries are named to Git as
//! `stash@{index}`, built from a checked number, so nothing the interface sends can be
//! read as an option.

use crate::read::commits::parse_oid;
use crate::read::read_error;
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::history_ops::{OpOutcome, ensure_not_stopped, refused, run_may_stop};
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{Repo, Result};

impl RepoWriter {
    /// `git stash push --include-untracked`: saves staged, unstaged and untracked
    /// changes, with `message` when given, and leaves a clean working tree. Fails, and
    /// leaves no entry, when there is nothing to stash.
    pub async fn stash_save(&self, message: Option<&str>) -> Result<()> {
        self.step(stash_spec(message), async |turn| {
            stash_in_turn(turn, message).await
        })
        .await
    }

    /// `git stash apply stash@{index}`: restores the entry's changes and keeps it.
    /// `Conflicts` when the changes conflict with the working tree; the entry is kept.
    /// `oid` is the entry's commit id as listed; a different entry at `index` is refused.
    pub async fn stash_apply(&self, index: u32, oid: &str) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::StashApply,
            args: StepArgs::Stash {
                index,
                oid: oid.into(),
            },
        };
        self.step(spec, async |turn| {
            let entry = stash_entry(turn, index, oid)?;
            ensure_not_stopped(turn).await?;
            run_may_stop(turn, GitCmd::new(["stash", "apply", entry.as_str()])).await
        })
        .await
    }

    /// `git stash pop stash@{index}`: restores the entry's changes and drops it.
    /// `Conflicts` when the changes conflict with the working tree; the entry is then
    /// kept, as Git keeps it. `oid` as for [`RepoWriter::stash_apply`].
    pub async fn stash_pop(&self, index: u32, oid: &str) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::StashPop,
            args: StepArgs::Stash {
                index,
                oid: oid.into(),
            },
        };
        self.step(spec, async |turn| {
            let entry = stash_entry(turn, index, oid)?;
            ensure_not_stopped(turn).await?;
            run_may_stop(turn, GitCmd::new(["stash", "pop", entry.as_str()])).await
        })
        .await
    }

    /// `git stash drop stash@{index}`: deletes the entry without applying it. The
    /// interface confirms first. `oid` as for [`RepoWriter::stash_apply`].
    pub async fn stash_drop(&self, index: u32, oid: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::StashDrop,
            args: StepArgs::Stash {
                index,
                oid: oid.into(),
            },
        };
        self.step(spec, async |turn| {
            let entry = stash_entry(turn, index, oid)?;
            turn.run(GitCmd::new(["stash", "drop", entry.as_str()]))
                .await
                .map(|_| ())
        })
        .await
    }
}

/// The step a stash save files: `Stash changes`, with its message when given.
pub(crate) fn stash_spec(message: Option<&str>) -> StepSpec {
    StepSpec {
        kind: StepKind::StashSave,
        args: message.map_or(StepArgs::None, |m| StepArgs::Message(m.into())),
    }
}

/// The stash save's body, within `turn`: `git stash push --include-untracked
/// [--message=<message>] --`, refused when it left no new entry.
pub(crate) async fn stash_in_turn(turn: &WriteTurn<'_>, message: Option<&str>) -> Result<()> {
    let mut args = vec![
        "stash".to_string(),
        "push".into(),
        "--include-untracked".into(),
    ];
    if let Some(message) = message.filter(|m| !m.trim().is_empty()) {
        args.push(format!("--message={message}"));
    }
    args.push("--".into());
    let before = stash_ids(turn.repo())?.len();
    turn.run(GitCmd::new(args)).await?;
    // Git reports "No local changes to save" and succeeds; the stash is unchanged.
    if stash_ids(turn.repo())?.len() == before {
        return Err(refused("There are no local changes to stash."));
    }
    Ok(())
}

/// `stash@{index}`, when the stash has entry `index` and it is commit `oid`.
fn stash_entry(turn: &WriteTurn<'_>, index: u32, oid: &str) -> Result<String> {
    let expected = parse_oid(oid)?;
    let ids = stash_ids(turn.repo())?;
    let Some(&actual) = usize::try_from(index).ok().and_then(|i| ids.get(i)) else {
        return Err(refused(format!("There is no stash entry {index}.")));
    };
    if actual != expected {
        return Err(refused("The stash list changed. Refresh and try again."));
    }
    Ok(format!("stash@{{{index}}}"))
}

/// The stash entries' commits, newest (`stash@{0}`) first: the stash reflog.
pub(crate) fn stash_ids(repo: &Repo) -> Result<Vec<gix::ObjectId>> {
    let gix = repo.gix_for_read()?;
    let Some(reference) = gix
        .try_find_reference("refs/stash")
        .map_err(|e| read_error("Could not read the stash.", e))?
    else {
        return Ok(Vec::new());
    };
    let mut platform = reference.log_iter();
    let Some(lines) = platform
        .rev()
        .map_err(|e| read_error("Could not read the stash.", e))?
    else {
        return Ok(Vec::new());
    };
    lines
        .map(|line| {
            line.map(|l| l.new_oid)
                .map_err(|e| read_error("Could not read a stash entry.", e))
        })
        .collect()
}

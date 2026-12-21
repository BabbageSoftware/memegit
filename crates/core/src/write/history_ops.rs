//! Merge, rebase, cherry-pick, revert and reset, each one `git` command run through the
//! repository's write queue.
//!
//! Whatever the interface names is checked before Git runs: a branch, tag or commit id is
//! resolved with `gix` and handed to Git as a full reference name or commit id after
//! `--end-of-options`, so no name can be read as an option or a path.

use gix::hash::ObjectId;
use serde::{Deserialize, Serialize};

use crate::read::commits::parse_oid;
use crate::read::status::{self, OpKind};
use crate::write::{GitCmd, RepoWriter};
use crate::{CoreError, ErrorKind, Repo, Result};

/// How far `reset` goes.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResetMode {
    /// Moves the branch only; the index and working tree keep their changes, staged.
    Soft,
    /// Moves the branch and resets the index; working tree changes are kept, unstaged.
    Mixed,
    /// Moves the branch and makes the index and working tree match it: changes are lost.
    Hard,
}

/// How an operation that can stop part way ended.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpOutcome {
    Done,
    /// Git stopped with conflicts (or otherwise waiting for the person to continue or
    /// abort); the status shows what is left to do.
    Conflicts,
}

impl RepoWriter {
    /// `git merge --no-edit <rev>`: fast-forwards when it can, otherwise makes a merge
    /// commit with Git's default message. Something already merged is `Done` and changes
    /// nothing.
    pub async fn merge(&self, rev: &str) -> Result<OpOutcome> {
        ensure_not_stopped(self.repo())?;
        let target = revision_arg(self.repo(), rev)?;
        self.run_may_stop(GitCmd::new([
            "merge",
            "--no-edit",
            "--end-of-options",
            target.as_str(),
        ]))
        .await
    }

    /// `git rebase <onto>`: replays the current branch's commits that `onto` lacks on top
    /// of it. Like Git without `--rebase-merges`, merge commits are not replayed: the
    /// commits they brought in are replayed one by one, so the result is linear.
    pub async fn rebase(&self, onto: &str) -> Result<OpOutcome> {
        ensure_not_stopped(self.repo())?;
        let target = revision_arg(self.repo(), onto)?;
        self.run_may_stop(GitCmd::new(["rebase", "--end-of-options", target.as_str()]))
            .await
    }

    /// `git cherry-pick <oid>`. A merge commit is refused: picking one needs a choice of
    /// parent, which memegit does not offer.
    pub async fn cherry_pick(&self, oid: &str) -> Result<OpOutcome> {
        ensure_not_stopped(self.repo())?;
        let id = single_parent_commit(self.repo(), oid, "cherry-pick")?;
        self.run_may_stop(GitCmd::new([
            "cherry-pick",
            "--end-of-options",
            id.to_string().as_str(),
        ]))
        .await
    }

    /// `git revert --no-edit <oid>`. A merge commit is refused: reverting one needs a
    /// choice of parent, which memegit does not offer.
    pub async fn revert(&self, oid: &str) -> Result<OpOutcome> {
        ensure_not_stopped(self.repo())?;
        let id = single_parent_commit(self.repo(), oid, "revert")?;
        self.run_may_stop(GitCmd::new([
            "revert",
            "--no-edit",
            "--end-of-options",
            id.to_string().as_str(),
        ]))
        .await
    }

    /// `git reset --soft|--mixed|--hard <oid> --`. `Hard` discards uncommitted changes
    /// without asking: the interface confirms first.
    pub async fn reset(&self, oid: &str, mode: ResetMode) -> Result<()> {
        let id = commit_id(self.repo(), oid)?;
        let mode = match mode {
            ResetMode::Soft => "--soft",
            ResetMode::Mixed => "--mixed",
            ResetMode::Hard => "--hard",
        };
        self.run(GitCmd::new([
            "reset",
            "--quiet",
            mode,
            "--end-of-options",
            id.to_string().as_str(),
            "--",
        ]))
        .await
        .map(|_| ())
    }

    /// Runs `cmd`, which may stop part way. A failure that leaves an operation in
    /// progress or conflicted paths is `Conflicts`; any other failure is the error.
    /// Callers first make sure the repository was not stopped already
    /// ([`ensure_not_stopped`]), so the state after the command is the command's doing.
    pub(crate) async fn run_may_stop(&self, cmd: GitCmd) -> Result<OpOutcome> {
        match self.run(cmd).await {
            Ok(_) => Ok(OpOutcome::Done),
            Err(e) if e.kind == ErrorKind::GitFailed && is_stopped(self.repo())? => {
                Ok(OpOutcome::Conflicts)
            }
            Err(e) => Err(e),
        }
    }
}

/// True when an operation waits to be continued or aborted, or paths are conflicted.
fn is_stopped(repo: &Repo) -> Result<bool> {
    let status = status::status(repo)?;
    Ok(status.in_progress.is_some() || !status.conflicted.is_empty())
}

/// Refuses to start an operation while another one waits to be finished, as Git does,
/// so a failure afterwards can be told apart from a stop the command caused.
pub(crate) fn ensure_not_stopped(repo: &Repo) -> Result<()> {
    let status = status::status(repo)?;
    let message = match status.in_progress {
        Some(kind) => format!(
            "A {} is in progress. Continue or abort it first.",
            match kind {
                OpKind::Merge => "merge",
                OpKind::Rebase => "rebase",
                OpKind::CherryPick => "cherry-pick",
                OpKind::Revert => "revert",
            }
        ),
        None if !status.conflicted.is_empty() => {
            "Some files have unresolved conflicts. Resolve them first.".to_string()
        }
        None => return Ok(()),
    };
    Err(refused(message))
}

/// The argument that names `rev` (a branch, remote branch, tag, or full commit id
/// chosen in the interface) to Git: the full reference name, so Git describes it as it
/// would from the command line (`Merge branch 'x'`, upstream tracking), or the commit id.
/// Fails before Git runs when `rev` names nothing that leads to a commit.
pub(crate) fn revision_arg(repo: &Repo, rev: &str) -> Result<String> {
    if let Ok(id) = parse_oid(rev) {
        return commit_id(repo, rev).map(|_| id.to_string());
    }
    let gix = repo.gix();
    let unknown = || refused(format!("There is no branch, tag or commit named {rev:?}."));
    // Names that start with "-" are never looked up: Git could read them as options.
    if rev.is_empty() || rev.starts_with('-') {
        return Err(unknown());
    }
    let mut reference = match gix.try_find_reference(rev) {
        Ok(Some(reference)) => reference,
        _ => return Err(unknown()),
    };
    let id = reference.peel_to_id().map_err(|_| unknown())?.detach();
    let leads_to_commit = gix
        .find_object(id)
        .ok()
        .and_then(|object| object.peel_to_commit().ok())
        .is_some();
    if !leads_to_commit {
        return Err(refused(format!("{rev:?} does not point at a commit.")));
    }
    // The short name when it leads back to the same reference, so Git words messages as
    // it would from the command line ("Merge branch 'x'"); otherwise the full name. A
    // name that is not valid UTF-8 cannot be passed as a `String`: pass the commit.
    let full = reference.name().as_bstr().to_owned();
    let Ok(full) = String::from_utf8(full.into()) else {
        return Ok(id.to_string());
    };
    let short = reference.name().shorten().to_string();
    let same = |name: &str| matches!(gix.try_find_reference(name), Ok(Some(r)) if r.name().as_bstr() == full.as_str());
    Ok(if !short.starts_with('-') && same(&short) {
        short
    } else {
        full
    })
}

/// `oid`, a full 40-character commit id, checked to name a commit in the repository.
pub(crate) fn commit_id(repo: &Repo, oid: &str) -> Result<ObjectId> {
    let id = parse_oid(oid)?;
    repo.gix()
        .find_commit(id)
        .map_err(|_| refused(format!("There is no commit {oid} in this repository.")))?;
    Ok(id)
}

/// Like [`commit_id`], refusing a merge commit for `action`.
fn single_parent_commit(repo: &Repo, oid: &str, action: &str) -> Result<ObjectId> {
    let id = commit_id(repo, oid)?;
    let gix = repo.gix();
    let commit = gix
        .find_commit(id)
        .map_err(|_| refused(format!("There is no commit {oid} in this repository.")))?;
    if commit.parent_ids().count() > 1 {
        return Err(refused(format!(
            "Commit {} is a merge commit. memegit cannot {action} a merge commit, because \
             that needs a choice of which parent to compare it with.",
            &oid[..10]
        )));
    }
    Ok(id)
}

/// A request refused before Git runs, for a reason Git would refuse it too.
pub(crate) fn refused(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorKind::GitFailed, message)
}

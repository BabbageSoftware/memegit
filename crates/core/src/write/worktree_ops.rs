//! Adding and removing linked worktrees, and the look the removal dialog takes at one.
//!
//! Every refusal about a worktree or a branch checked out in one is known from the
//! worktree list ([`crate::read::worktrees`]) before Git runs; no Git text is matched. A
//! worktree's path from the interface is acted on only when it is, byte for byte, the
//! path of a linked worktree listed in the same write turn, never the main one's; paths
//! reach Git after `--`. A new worktree's folder is a full path outside every worktree's
//! working folder, missing or empty.
//!
//! Removing a worktree and its branch is one step in one write turn: the worktree first,
//! the branch only once that succeeded.

use std::path::{Path, PathBuf};

use gix::ObjectId;
use serde::{Deserialize, Serialize};

use crate::read::read_error;
use crate::read::status::{GitStatus, Status, status};
use crate::read::worktrees::{self, Worktree};
use crate::steps::StepKind;
use crate::steps::engine::blocking;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::{check_branch_name, check_new_branch_name, has_ref};
use crate::write::history_ops::{refused, revision_arg};
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{Repo, Result};

/// The most commits [`look`] counts on a worktree's branch; past it the count stops and
/// [`WorktreeLook::commits_more`] is set.
pub const LOOK_COMMIT_LIMIT: u32 = 10_000;

/// The refusal of a removal whose confirmation no longer describes the worktree.
pub const STALE: &str = "The worktree changed since you confirmed. Open the dialog again.";

/// What a removal would lose, from a look at a linked worktree made when the dialog
/// opens; the removal is given it back and refuses when the worktree changed since.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Debug)]
pub struct WorktreeLook {
    /// Files with changes that are not committed (staged, unstaged, untracked, in
    /// conflict); an untracked folder counts once. 0 for a worktree whose folder is gone.
    pub changed: u32,
    /// Commits on its branch that are on no other local branch and no remote-tracking
    /// branch; 0 when it has no branch.
    pub commits: u32,
    /// The count stopped at [`LOOK_COMMIT_LIMIT`]: there are more.
    pub commits_more: bool,
    /// The commit its HEAD is at.
    pub head: Option<String>,
}

/// Looks at the linked worktree at `path` (byte for byte as listed): its uncommitted
/// files and the commits only its branch has. Takes no write turn.
///
/// Bounded: one status read of that worktree (as the tab showing it makes on every
/// change), and a walk of at most [`LOOK_COMMIT_LIMIT`] commits.
pub fn look(repo: &Repo, git: &GitStatus, path: &str) -> Result<WorktreeLook> {
    let gix = repo.gix_for_read()?;
    let worktree = linked_at(&gix, path)?;
    look_at(&gix, git, &worktree)
}

fn look_at(gix: &gix::Repository, git: &GitStatus, worktree: &Worktree) -> Result<WorktreeLook> {
    let changed = if worktree.info.missing {
        0
    } else {
        changed_files(&status(&Repo::open(&worktree.folder)?, git)?)
    };
    let (commits, commits_more) = match (&worktree.info.branch, &worktree.info.head) {
        (Some(branch), Some(head)) => only_on(gix, branch, head)?,
        _ => (0, false),
    };
    Ok(WorktreeLook {
        changed,
        commits,
        commits_more,
        head: worktree.info.head.clone(),
    })
}

/// Paths with changes that are not committed, each once.
fn changed_files(status: &Status) -> u32 {
    let mut paths: Vec<&str> = status
        .staged
        .iter()
        .chain(&status.unstaged)
        .map(|c| c.path.as_str())
        .chain(status.conflicted.iter().map(String::as_str))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    u32::try_from(paths.len()).unwrap_or(u32::MAX)
}

/// The commits reachable from `head` (branch `branch`'s commit) and from no other local
/// branch and no remote-tracking branch, counted up to [`LOOK_COMMIT_LIMIT`].
fn only_on(gix: &gix::Repository, branch: &str, head: &str) -> Result<(u32, bool)> {
    let unreadable = |e: &dyn std::fmt::Display| read_error("Could not read the branches.", e);
    let tip = ObjectId::from_hex(head.as_bytes()).map_err(|e| unreadable(&e))?;
    let own = format!("refs/heads/{branch}");
    let platform = gix.references().map_err(|e| unreadable(&e))?;
    let mut hidden = Vec::new();
    let lists = [
        platform.local_branches().map_err(|e| unreadable(&e))?,
        platform.remote_branches().map_err(|e| unreadable(&e))?,
    ];
    for list in lists {
        for mut reference in list.flatten() {
            if reference.name().as_bstr() == own.as_bytes() {
                continue;
            }
            if let Ok(id) = reference.peel_to_id() {
                hidden.push(id.detach());
            }
        }
    }
    let walk = gix
        .rev_walk([tip])
        .with_hidden(hidden)
        .all()
        .map_err(|e| unreadable(&e))?;
    let mut count = 0u32;
    for commit in walk {
        commit.map_err(|e| unreadable(&e))?;
        if count == LOOK_COMMIT_LIMIT {
            return Ok((count, true));
        }
        count += 1;
    }
    Ok((count, false))
}

/// The linked worktree whose path is `path`, byte for byte (and UTF-8: a path that is not
/// is never matched); never the main worktree.
fn linked_at(gix: &gix::Repository, path: &str) -> Result<Worktree> {
    worktrees::read(gix)
        .into_iter()
        .find(|w| !w.info.is_main && w.folder.to_str() == Some(path) && w.info.path == path)
        .ok_or_else(|| refused(format!("There is no linked worktree at {path} now.")))
}

/// The other worktree branch `name` is checked out in, if any: `(path, is_main)`.
pub(crate) fn checked_out_elsewhere(repo: &Repo, name: &str) -> Result<Option<(String, bool)>> {
    let gix = repo.gix_for_read()?;
    Ok(worktrees::list(&gix)
        .into_iter()
        .find(|w| !w.is_current && w.branch.as_deref() == Some(name))
        .map(|w| (w.path, w.is_main)))
}

/// The worktree branch `name` is checked out in, this one included: its path.
fn checked_out_anywhere(gix: &gix::Repository, name: &str) -> Option<String> {
    worktrees::list(gix)
        .into_iter()
        .find(|w| w.branch.as_deref() == Some(name))
        .map(|w| w.path)
}

/// The folder's name, for titles and sentences.
pub(crate) fn folder_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// `folder` as it will be: the deepest part that exists, made canonical, with the rest
/// joined on. `None` when no part exists.
fn resolved(folder: &Path) -> Option<PathBuf> {
    let existing = folder.ancestors().find(|p| p.symlink_metadata().is_ok())?;
    let rest = folder.strip_prefix(existing).ok()?;
    Some(existing.canonicalize().ok()?.join(rest))
}

/// Checks a new worktree's folder before Git runs: a full path, outside every worktree's
/// working folder and the git directory, missing or an empty folder. Its resolved path.
fn check_folder(gix: &gix::Repository, folder: &str) -> Result<PathBuf> {
    let path = Path::new(folder);
    if folder.contains('\0') || !path.is_absolute() {
        return Err(refused(format!("{folder:?} is not a full path.")));
    }
    let Some(target) = resolved(path) else {
        return Err(refused(format!("{folder:?} is not a full path.")));
    };
    let common = gix
        .common_dir()
        .canonicalize()
        .unwrap_or_else(|_| gix.common_dir().to_path_buf());
    let inside = target.starts_with(&common)
        || worktrees::read(gix)
            .iter()
            .any(|w| target.starts_with(&w.folder));
    if inside {
        return Err(refused("Choose a folder outside the repository."));
    }
    if let Ok(meta) = target.symlink_metadata() {
        let empty = meta.is_dir()
            && std::fs::read_dir(&target).is_ok_and(|mut entries| entries.next().is_none());
        if !empty {
            return Err(refused(format!("{folder} exists and is not empty.")));
        }
    }
    Ok(target)
}

impl RepoWriter {
    /// Adds a linked worktree at `folder` (a full path) with `branch` checked out: an
    /// existing local branch checked out nowhere when `start` is `None`, else a new branch
    /// made at `start` (a branch, remote branch, tag or full commit id). Its path, as the
    /// worktree list will give it.
    pub async fn worktree_add(
        &self,
        folder: &str,
        branch: &str,
        start: Option<&str>,
    ) -> Result<String> {
        let target = resolved(Path::new(folder))
            .filter(|_| Path::new(folder).is_absolute())
            .map_or_else(|| folder.to_string(), |p| p.to_string_lossy().into_owned());
        let spec = StepSpec {
            kind: StepKind::WorktreeAdd,
            args: StepArgs::WorktreeAdd {
                folder: target,
                branch: branch.into(),
                created: start.is_some(),
            },
        };
        self.step(spec, async |turn| {
            let gix = turn.repo().gix_for_read()?;
            let target = check_folder(&gix, folder)?;
            let path = target
                .to_str()
                .ok_or_else(|| refused(format!("{folder:?} is not a full path.")))?
                .to_string();
            let args: Vec<String> = match start {
                Some(start) => {
                    check_new_branch_name(turn, branch).await?;
                    if has_ref(turn.repo(), &format!("refs/heads/{branch}")) {
                        return Err(refused(format!("A branch named {branch} exists.")));
                    }
                    let start = revision_arg(turn.repo(), start)?;
                    let mut args = vec!["worktree", "add", "-b", branch, "--", &path];
                    args.push(&start);
                    args.into_iter().map(str::to_string).collect()
                }
                None => {
                    check_branch_name(turn, branch).await?;
                    if !has_ref(turn.repo(), &format!("refs/heads/{branch}")) {
                        return Err(refused(format!("There is no branch named {branch:?}.")));
                    }
                    if let Some(at) = checked_out_anywhere(&gix, branch) {
                        return Err(refused(format!(
                            "{branch} is checked out in the worktree at {at}."
                        )));
                    }
                    ["worktree", "add", "--", &path, branch]
                        .into_iter()
                        .map(str::to_string)
                        .collect()
                }
            };
            turn.run(GitCmd::new(args)).await?;
            Ok(path)
        })
        .await
    }

    /// Removes the linked worktree at `path` (byte for byte as listed; never the main one,
    /// nor the one this tab shows), forced when `confirmed` named uncommitted files, then,
    /// when `delete_branch`, its branch; the branch only once the worktree is gone.
    /// Refuses a locked worktree, and with [`STALE`] when the worktree has more changed
    /// files, more commits only on its branch, or its HEAD elsewhere than `confirmed`
    /// (the dialog's [`look`]) says.
    pub async fn worktree_remove(
        &self,
        path: &str,
        delete_branch: bool,
        confirmed: &WorktreeLook,
    ) -> Result<()> {
        let listed = linked_at(&self.repo().gix_for_read()?, path)?;
        let branch = listed.info.branch.clone();
        let spec = StepSpec {
            kind: StepKind::WorktreeRemove,
            args: StepArgs::WorktreeRemove {
                path: path.into(),
                branch: branch.clone(),
                delete_branch: delete_branch && branch.is_some(),
                changed: confirmed.changed,
            },
        };
        self.step(spec, async |turn| {
            remove_in_turn(turn, path, branch.as_deref(), delete_branch, confirmed).await
        })
        .await
    }
}

async fn remove_in_turn(
    turn: &WriteTurn<'_>,
    path: &str,
    branch: Option<&str>,
    delete_branch: bool,
    confirmed: &WorktreeLook,
) -> Result<()> {
    let gix = turn.repo().gix_for_read()?;
    let worktree = linked_at(&gix, path)?;
    if worktree.info.is_current {
        return Err(refused(
            "This tab shows this worktree. Remove it from another tab.",
        ));
    }
    if worktree.info.locked {
        return Err(refused(format!(
            "{} is locked. Unlock it with git worktree unlock, then remove it.",
            worktree.info.name
        )));
    }
    if worktree.info.branch.as_deref() != branch {
        return Err(refused(STALE));
    }
    let delete = if delete_branch { branch } else { None };
    if let Some(name) = delete {
        check_branch_name(turn, name).await?;
    }
    let git = turn.git_status();
    let now = blocking(move || look_at(&gix, &git, &worktree)).await??;
    let stale = now.head != confirmed.head
        || now.changed > confirmed.changed
        || now.commits > confirmed.commits
        || now.commits_more && !confirmed.commits_more;
    if stale {
        return Err(refused(STALE));
    }
    let mut args = vec!["worktree", "remove"];
    if now.changed > 0 {
        args.push("--force");
    }
    args.extend(["--", path]);
    turn.run(GitCmd::new(args)).await?;
    if let Some(name) = delete {
        turn.run(GitCmd::new(["branch", "-D", "--end-of-options", name]))
            .await?;
    }
    Ok(())
}

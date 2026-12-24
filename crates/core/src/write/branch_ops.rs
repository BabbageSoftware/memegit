//! Creating, switching, renaming and deleting branches, and detaching HEAD.
//!
//! Every branch name is refused when it starts with `-` and is checked with
//! `git check-ref-format --branch` before the command that uses it runs; names are passed
//! after `--end-of-options`, so none can be read as an option. Nothing here discards
//! local changes: Git refuses a switch that would overwrite them. Each method holds one
//! write turn for its checks and its command. A branch checked out in another worktree is
//! refused, in words, before Git runs: switching to it, or deleting it.

use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::history_ops::{commit_id, refused, revision_arg};
use crate::write::worktree_ops::checked_out_elsewhere;
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result};

impl RepoWriter {
    /// Creates branch `name` at `start` (a branch, remote branch, tag or full commit id),
    /// then switches to it when `checkout`. From a remote branch, the new branch tracks
    /// it when Git's `branch.autoSetupMerge` says so (by default it does).
    pub async fn branch_create(&self, name: &str, start: &str, checkout: bool) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::BranchCreate,
            args: StepArgs::Create {
                name: name.into(),
                start: start.into(),
                checkout,
            },
        };
        self.step(spec, async |turn| {
            check_new_branch_name(turn, name).await?;
            let start = revision_arg(turn.repo(), start)?;
            let args: &[&str] = if checkout {
                &["switch", "--create", name, "--end-of-options", &start]
            } else {
                &["branch", "--end-of-options", name, &start]
            };
            turn.run(GitCmd::new(args.iter().copied()))
                .await
                .map(|_| ())
        })
        .await
    }

    /// Switches to local branch `name`. When there is none and `name` is a remote
    /// branch such as `origin/x`: switches to local `x` if it exists (wherever it
    /// points), otherwise creates `x` tracking `origin/x` and switches to it. Fails, and
    /// changes nothing, when local changes would be overwritten.
    pub async fn branch_switch(&self, name: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Switch,
            args: StepArgs::Switch { name: name.into() },
        };
        self.step(spec, async |turn| {
            check_branch_name(turn, name).await?;
            let repo = turn.repo();
            if has_ref(repo, &format!("refs/heads/{name}")) {
                return switch_to_local(turn, name).await;
            }
            let remote_ref = format!("refs/remotes/{name}");
            if !has_ref(repo, &remote_ref) {
                return Err(refused(format!("There is no branch named {name:?}.")));
            }
            let local = local_name_for_remote(repo, name);
            if local == "HEAD" {
                return Err(refused(format!(
                    "{name:?} only names the remote's default branch. Switch to that branch instead."
                )));
            }
            check_new_branch_name(turn, local).await?;
            if has_ref(repo, &format!("refs/heads/{local}")) {
                return switch_to_local(turn, local).await;
            }
            turn.run(GitCmd::new([
                "switch",
                "--create",
                local,
                "--track",
                "--end-of-options",
                remote_ref.as_str(),
            ]))
            .await
            .map(|_| ())
        })
        .await
    }

    /// Detaches HEAD at commit `oid` (a full 40-character id). Fails, and changes
    /// nothing, when local changes would be overwritten.
    pub async fn checkout_detached(&self, oid: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::CheckoutDetached,
            args: StepArgs::Commit(oid.into()),
        };
        self.step(spec, async |turn| {
            let id = commit_id(turn.repo(), oid)?;
            turn.run(GitCmd::new([
                "switch",
                "--detach",
                "--end-of-options",
                id.to_string().as_str(),
            ]))
            .await
            .map(|_| ())
        })
        .await
    }

    /// Renames local branch `old` to `new`; refuses when `new` exists. As in Git, the
    /// current branch can be renamed before it has commits.
    pub async fn branch_rename(&self, old: &str, new: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::BranchRename,
            args: StepArgs::Rename {
                old: old.into(),
                new: new.into(),
            },
        };
        self.step(spec, async |turn| {
            check_branch_name(turn, old).await?;
            check_new_branch_name(turn, new).await?;
            let repo = turn.repo();
            let unborn_current = repo.head()? == HeadState::Unborn(old.to_string());
            if !unborn_current && !has_ref(repo, &format!("refs/heads/{old}")) {
                return Err(refused(format!("There is no branch named {old:?}.")));
            }
            turn.run(GitCmd::new([
                "branch",
                "--move",
                "--end-of-options",
                old,
                new,
            ]))
            .await
            .map(|_| ())
        })
        .await
    }

    /// Deletes local branch `name`. Without `force`, a branch whose commits are not
    /// merged (into its upstream, or HEAD when it has none) is refused with `NotMerged`.
    /// The branch that is checked out is always refused.
    pub async fn branch_delete(&self, name: &str, force: bool) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::BranchDelete,
            args: StepArgs::Delete {
                name: name.into(),
                force,
            },
        };
        self.step(spec, async |turn| delete_branch(turn, name, force).await)
            .await
    }
}

/// Deletes local branch `name` inside `turn`, as [`RepoWriter::branch_delete`] says:
/// refused before Git runs when it is not a branch name, does not exist, is checked out
/// here or in another worktree; then `git branch -d` (`-D` when `force`).
pub(crate) async fn delete_branch(turn: &WriteTurn<'_>, name: &str, force: bool) -> Result<()> {
    check_branch_name(turn, name).await?;
    let repo = turn.repo();
    if !has_ref(repo, &format!("refs/heads/{name}")) {
        return Err(no_such_branch(name));
    }
    if repo.head()? == HeadState::Branch(name.to_string()) {
        return Err(refused(format!(
            "{name:?} is the branch checked out. Switch to another branch before deleting it."
        )));
    }
    // Known from the worktree list: the interface removes a linked worktree with
    // its branch (`worktree_remove`); the main worktree's branch is never deleted.
    match checked_out_elsewhere(repo, name)? {
        Some((path, true)) => {
            return Err(refused(format!(
                "{name} is checked out in the main worktree at {path}. Switch that \
                     worktree to another branch first."
            )));
        }
        Some((path, false)) => {
            return Err(refused(format!(
                "{name} is checked out in the worktree at {path}. Remove that worktree \
                     with its branch instead."
            )));
        }
        None => {}
    }
    let flag = if force { "-D" } else { "-d" };
    match turn
        .run(GitCmd::new(["branch", flag, "--end-of-options", name]))
        .await
    {
        Ok(_) => Ok(()),
        // Git's own refusal; its messages are in English (`LC_MESSAGES=C`).
        Err(e)
            if !force
                && e.detail
                    .as_deref()
                    .is_some_and(|d| d.to_lowercase().contains("not fully merged")) =>
        {
            Err(CoreError {
                kind: ErrorKind::NotMerged,
                message: format!(
                    "The branch {name:?} is not fully merged. Deleting it may lose commits."
                ),
                detail: e.detail,
                log_entry: e.log_entry,
            })
        }
        Err(e) => Err(e),
    }
}

/// The refusal of a branch that does not exist, by its short name `name`.
pub(crate) fn no_such_branch(name: &str) -> CoreError {
    refused(format!("There is no branch named {name:?}."))
}

/// Why branch `name` cannot be switched to: it is checked out in the worktree at `path`.
pub(crate) fn checked_out_in(name: &str, path: &str) -> String {
    format!("{name} is checked out in the worktree at {path}.")
}

/// Switches to local branch `name`; refused, before Git runs, when it is checked out in
/// another worktree.
async fn switch_to_local(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    if let Some((path, _)) = checked_out_elsewhere(turn.repo(), name)? {
        return Err(refused(checked_out_in(name, &path)));
    }
    turn.run(GitCmd::new([
        "switch",
        "--no-guess",
        "--end-of-options",
        name,
    ]))
    .await
    .map(|_| ())
}

/// Refuses a name for a branch about to be made: [`check_branch_name`], and not `HEAD`
/// or a name that starts with `refs/`.
pub(crate) async fn check_new_branch_name(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    if name == "HEAD" || name.starts_with("refs/") {
        return Err(invalid_name(name, None));
    }
    check_branch_name(turn, name).await
}

/// Refuses `name` unless `git check-ref-format --branch` accepts it unchanged (it
/// expands `@{-1}` and the like, which are refused) and it does not start with `-`.
pub(crate) async fn check_branch_name(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') {
        return Err(invalid_name(name, None));
    }
    let out = turn
        .run(GitCmd::new(["check-ref-format", "--branch", name]))
        .await
        .map_err(|e| invalid_name(name, e.detail))?;
    let normalized = String::from_utf8_lossy(&out.stdout);
    if normalized.trim_end_matches('\n') != name {
        return Err(invalid_name(name, None));
    }
    Ok(())
}

/// Whether the reference `full_name` exists.
pub(crate) fn has_ref(repo: &Repo, full_name: &str) -> bool {
    repo.gix_for_read()
        .is_ok_and(|gix| matches!(gix.try_find_reference(full_name), Ok(Some(_))))
}

/// The local branch name for remote branch `name` (`origin/x` → `x`): the part after
/// the longest configured remote name it starts with, or after its first `/`.
pub(crate) fn local_name_for_remote<'a>(repo: &Repo, name: &'a str) -> &'a str {
    // Unreadable configuration names no remote, as a repository without remotes.
    let remotes = repo
        .gix_for_read()
        .map(|gix| {
            gix.remote_names()
                .into_iter()
                .filter_map(|r| std::str::from_utf8(r.as_ref()).ok().map(str::to_string))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let remote = remotes
        .into_iter()
        .filter(|r| name.len() > r.len() + 1 && name.starts_with(&format!("{r}/")))
        .max_by_key(String::len);
    match remote {
        Some(remote) => &name[remote.len() + 1..],
        None => name.split_once('/').map_or(name, |(_, rest)| rest),
    }
}

fn invalid_name(name: &str, detail: Option<String>) -> CoreError {
    CoreError {
        kind: ErrorKind::GitFailed,
        message: format!("{name:?} is not a valid branch name."),
        detail,
        log_entry: None,
    }
}

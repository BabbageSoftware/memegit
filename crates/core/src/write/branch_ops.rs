//! Creating, switching, renaming and deleting branches, and detaching HEAD.
//!
//! Every branch name is refused when it starts with `-` and is checked with
//! `git check-ref-format --branch` before the command that uses it runs; names are passed
//! after `--end-of-options`, so none can be read as an option. Nothing here discards
//! local changes: Git refuses a switch that would overwrite them.

use crate::write::history_ops::{commit_id, refused, revision_arg};
use crate::write::{GitCmd, RepoWriter};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result};

impl RepoWriter {
    /// Creates branch `name` at `start` (a branch, remote branch, tag or full commit id),
    /// then switches to it when `checkout`. From a remote branch, the new branch tracks
    /// it when Git's `branch.autoSetupMerge` says so (by default it does).
    pub async fn branch_create(&self, name: &str, start: &str, checkout: bool) -> Result<()> {
        self.check_new_branch_name(name).await?;
        let start = revision_arg(self.repo(), start)?;
        let args: &[&str] = if checkout {
            &["switch", "--create", name, "--end-of-options", &start]
        } else {
            &["branch", "--end-of-options", name, &start]
        };
        self.run(GitCmd::new(args.iter().copied()))
            .await
            .map(|_| ())
    }

    /// Switches to local branch `name`. When there is none and `name` is a remote
    /// branch such as `origin/x`: switches to local `x` if it exists (wherever it
    /// points), otherwise creates `x` tracking `origin/x` and switches to it. Fails, and
    /// changes nothing, when local changes would be overwritten.
    pub async fn branch_switch(&self, name: &str) -> Result<()> {
        self.check_branch_name(name).await?;
        let repo = self.repo();
        if has_ref(repo, &format!("refs/heads/{name}")) {
            return self.switch_to_local(name).await;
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
        self.check_new_branch_name(local).await?;
        if has_ref(repo, &format!("refs/heads/{local}")) {
            return self.switch_to_local(local).await;
        }
        self.run(GitCmd::new([
            "switch",
            "--create",
            local,
            "--track",
            "--end-of-options",
            remote_ref.as_str(),
        ]))
        .await
        .map(|_| ())
    }

    /// Detaches HEAD at commit `oid` (a full 40-character id). Fails, and changes
    /// nothing, when local changes would be overwritten.
    pub async fn checkout_detached(&self, oid: &str) -> Result<()> {
        let id = commit_id(self.repo(), oid)?;
        self.run(GitCmd::new([
            "switch",
            "--detach",
            "--end-of-options",
            id.to_string().as_str(),
        ]))
        .await
        .map(|_| ())
    }

    /// Renames local branch `old` to `new`; refuses when `new` exists.
    pub async fn branch_rename(&self, old: &str, new: &str) -> Result<()> {
        self.check_branch_name(old).await?;
        self.check_new_branch_name(new).await?;
        if !has_ref(self.repo(), &format!("refs/heads/{old}")) {
            return Err(refused(format!("There is no branch named {old:?}.")));
        }
        self.run(GitCmd::new([
            "branch",
            "--move",
            "--end-of-options",
            old,
            new,
        ]))
        .await
        .map(|_| ())
    }

    /// Deletes local branch `name`. Without `force`, a branch whose commits are not
    /// merged (into its upstream, or HEAD when it has none) is refused with `NotMerged`.
    /// The branch that is checked out is always refused.
    pub async fn branch_delete(&self, name: &str, force: bool) -> Result<()> {
        self.check_branch_name(name).await?;
        let repo = self.repo();
        if !has_ref(repo, &format!("refs/heads/{name}")) {
            return Err(refused(format!("There is no branch named {name:?}.")));
        }
        if repo.head()? == HeadState::Branch(name.to_string()) {
            return Err(refused(format!(
                "{name:?} is the branch checked out. Switch to another branch before deleting it."
            )));
        }
        let flag = if force { "-D" } else { "-d" };
        match self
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
                })
            }
            Err(e) => Err(e),
        }
    }

    async fn switch_to_local(&self, name: &str) -> Result<()> {
        self.run(GitCmd::new([
            "switch",
            "--no-guess",
            "--end-of-options",
            name,
        ]))
        .await
        .map(|_| ())
    }

    /// Refuses a name for a branch about to be made: [`RepoWriter::check_branch_name`],
    /// and not `HEAD` or a name that starts with `refs/`.
    async fn check_new_branch_name(&self, name: &str) -> Result<()> {
        if name == "HEAD" || name.starts_with("refs/") {
            return Err(invalid_name(name, None));
        }
        self.check_branch_name(name).await
    }

    /// Refuses `name` unless `git check-ref-format --branch` accepts it unchanged (it
    /// expands `@{-1}` and the like, which are refused) and it does not start with `-`.
    async fn check_branch_name(&self, name: &str) -> Result<()> {
        if name.is_empty() || name.starts_with('-') {
            return Err(invalid_name(name, None));
        }
        let out = self
            .run(GitCmd::new(["check-ref-format", "--branch", name]))
            .await
            .map_err(|e| invalid_name(name, e.detail))?;
        let normalized = String::from_utf8_lossy(&out.stdout);
        if normalized.trim_end_matches('\n') != name {
            return Err(invalid_name(name, None));
        }
        Ok(())
    }
}

/// Whether the reference `full_name` exists.
fn has_ref(repo: &Repo, full_name: &str) -> bool {
    matches!(repo.gix().try_find_reference(full_name), Ok(Some(_)))
}

/// The local branch name for remote branch `name` (`origin/x` → `x`): the part after
/// the longest configured remote name it starts with, or after its first `/`.
fn local_name_for_remote<'a>(repo: &Repo, name: &'a str) -> &'a str {
    let gix = repo.gix();
    let remote = gix
        .remote_names()
        .into_iter()
        .filter_map(|r| std::str::from_utf8(r.as_ref()).ok().map(str::to_string))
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
    }
}

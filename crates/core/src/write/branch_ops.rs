//! Creating, switching, renaming and deleting branches, and detaching HEAD.
//!
//! Every branch name is refused when it starts with `-` and is checked with
//! `git check-ref-format --branch` before the command that uses it runs; names are passed
//! after `--end-of-options`, so none can be read as an option. Nothing here discards
//! local changes: Git refuses a switch that would overwrite them. Each method holds one
//! write turn for its checks and its command. A branch checked out in another worktree is
//! refused, in words, before Git runs: switching to it, or deleting it. The upstream
//! writes pass the branch after `--`, and use a remote only when it is, byte for byte, one
//! `git remote` listed in the same turn (`listed_remote`).

use crate::read::refs::upstream_settings;
use crate::steps::StepKind;
use crate::steps::refs::{LocalSetting, local_config};
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::history_ops::{commit_id, refused, revision_arg};
use crate::write::remote_ops::{
    branch_unreadable, find_branch, is_usable_remote, kept_branch, kept_remote, listed_remote,
    may_hold_a_secret, remote_names, tracking_ref,
};
use crate::write::worktree_ops::checked_out_elsewhere;
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result, is_branch_name};
use gix::bstr::ByteSlice;

impl RepoWriter {
    /// Creates branch `name` at `start` (a branch, remote branch, tag or full commit id),
    /// then switches to it when `checkout`. Only from the remote branch of its own name
    /// (`x` from `origin/x`, [`is_own_remote_branch`]) may the new branch track its start, as
    /// Git's `branch.autoSetupMerge` says (by default it does); from anything else it is made
    /// with `--no-track` and has no upstream, so a push never goes unasked to a branch with
    /// another name.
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
            check_created_branch_name(turn, name).await?;
            let start = revision_arg(turn.repo(), start)?;
            let args: &[&str] = match (checkout, is_own_remote_branch(turn.repo(), name, &start)) {
                (true, true) => &["switch", "--create", name, "--end-of-options", &start],
                (true, false) => &[
                    "switch",
                    "--create",
                    name,
                    "--no-track",
                    "--end-of-options",
                    &start,
                ],
                (false, true) => &["branch", "--end-of-options", name, &start],
                (false, false) => &["branch", "--no-track", "--end-of-options", name, &start],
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
            if ref_exists(turn.repo(), &format!("refs/heads/{name}"), || {
                branch_unreadable(name)
            })? {
                return switch_to_local(turn, name).await;
            }
            switch_for_remote(turn, name, || {
                refused(format!("There is no branch named {name:?}."))
            })
            .await
        })
        .await
    }

    /// Switches to the local branch for remote branch `name` (`origin/x`), as
    /// [`RepoWriter::branch_switch`] does when there is no local branch `name`; a local branch
    /// literally named `name` is never taken for it. Refused when `refs/remotes/<name>` does
    /// not exist (`There is no remote branch named "NAME".`).
    pub async fn remote_branch_switch(&self, name: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Switch,
            args: StepArgs::Switch { name: name.into() },
        };
        self.step(spec, async |turn| {
            check_branch_name(turn, name).await?;
            switch_for_remote(turn, name, || {
                refused(format!("There is no remote branch named {name:?}."))
            })
            .await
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
            check_created_branch_name(turn, new).await?;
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

    /// Makes branch `name` on remote `remote` the upstream of local branch `branch`: `git
    /// branch --set-upstream-to=REMOTE/NAME -- BRANCH` when this repository has that remote
    /// branch (`refs/remotes/REMOTE/NAME`, as the remote's fetch refspec maps it, and no
    /// local branch or tag of that name to be taken for it instead); else the two settings
    /// written with `git config --local --replace-all -- branch.BRANCH.remote REMOTE` and
    /// `… branch.BRANCH.merge refs/heads/NAME` (a branch the next push makes). A step that
    /// can be undone: undo puts both settings back as they were.
    ///
    /// Refused before anything is written when there is no such local branch, or it is a
    /// symbolic reference or starts with `-` ([`find_branch`]); unless `remote` is, byte for
    /// byte, one of the names `git remote` lists and may reach Git ([`listed_remote`]); and
    /// unless `name` passes `git check-ref-format --branch` and the app's shape check.
    pub async fn set_upstream(&self, branch: &str, remote: &str, name: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::SetUpstream,
            args: StepArgs::Upstream {
                branch: kept_branch(self.repo(), branch),
                // Only names inside the rules, which hold no password or token.
                remote: kept_remote(remote),
                name: if is_branch_name(name) {
                    name.into()
                } else {
                    String::new()
                },
            },
        };
        self.step(spec, async |turn| {
            find_branch(&turn.repo().gix_for_read()?, branch)?;
            let remotes = remote_names(turn, turn.cancel()).await?;
            check_upstream(turn, &remotes, branch, remote, name).await?;
            write_upstream(turn, branch, remote, name).await
        })
        .await
    }

    /// Matches the branches of `remote`, the repository's first remote, by name: each local
    /// branch with no upstream setting at all (neither `branch.<b>.remote` nor
    /// `branch.<b>.merge`) whose name is, byte for byte, that of one of `remote`'s branches
    /// fetched here gets it as its upstream, through the same validation and write as
    /// [`RepoWriter::set_upstream`]. A local or remote branch name those would refuse is
    /// skipped. The number of branches matched.
    ///
    /// Decided inside the write turn from what the core reads there, never from the
    /// interface: when `remote` is not, byte for byte, the repository's only remote, or no
    /// branch matches, nothing is written and no step is filed. Otherwise one step, which
    /// undo takes back (only the upstreams it set that are still as it set them). When one
    /// branch's write fails, those already set stay, are recorded, and the error is the
    /// write's own. Refused like every remote name that reaches Git ([`listed_remote`]).
    pub async fn match_upstreams(&self, remote: &str) -> Result<u32> {
        let spec = StepSpec {
            kind: StepKind::MatchUpstreams,
            args: StepArgs::Remote {
                name: kept_remote(remote),
            },
        };
        let turn = self.turn().await?;
        // In-process: no Git command runs, and no step is filed, unless there is a match.
        if matches_by_name(&turn.repo().gix_for_read()?, remote).is_empty() {
            return Ok(0);
        }
        // Still in the turn, before any step: the remotes as Git lists them, and each
        // branch through set_upstream's own checks. Only a refusal skips a branch; any other
        // failure stops here, with nothing written. Nothing left: no step, no history entry.
        let remotes = remote_names(&turn, turn.cancel()).await?;
        if remotes.as_slice() != [remote] {
            return Ok(0);
        }
        listed_remote(&remotes, remote)?;
        let mut passed = Vec::new();
        for branch in matches_by_name(&turn.repo().gix_for_read()?, remote) {
            match check_upstream(&turn, &remotes, &branch, remote, &branch).await {
                Ok(()) => passed.push(branch),
                Err(e) if is_refusal(&e) => {}
                Err(e) => return Err(e),
            }
        }
        if passed.is_empty() {
            return Ok(0);
        }
        // A write that fails stops the match: those already set stay, and the step's
        // after-record (taken whatever the body returns) holds them for undo.
        self.run_step(spec, turn, async |turn| {
            for branch in &passed {
                write_upstream(turn, branch, remote, branch).await?;
            }
            Ok(u32::try_from(passed.len()).unwrap_or(u32::MAX))
        })
        .await
    }

    /// Removes the upstream of local branch `branch`: `git branch --unset-upstream --
    /// BRANCH`. A step that can be undone: undo puts both settings back as they were.
    /// Refused before Git runs when there is no such local branch, or it is a symbolic
    /// reference or starts with `-` ([`find_branch`]), and when it has no upstream
    /// configured (`NAME has no upstream to remove.`).
    pub async fn unset_upstream(&self, branch: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::UnsetUpstream,
            args: StepArgs::Branch(kept_branch(self.repo(), branch)),
        };
        self.step(spec, async |turn| {
            let configured = {
                let gix = turn.repo().gix_for_read()?;
                find_branch(&gix, branch)?;
                upstream_settings(&gix, branch.as_bytes().as_bstr()).configured()
            };
            if !configured {
                return Err(refused(format!("{branch} has no upstream to remove.")));
            }
            // Git removes the two settings one after the other: a cancel is seen here, before
            // the command (then nothing is removed); the command runs with a token that never
            // fires, so it is never ended between the two.
            not_cancelled(turn)?;
            turn.run_cancellable(
                GitCmd::new(["branch", "--unset-upstream", "--", branch]),
                &CancelToken::new(),
            )
            .await
            .map(|_| ())
        })
        .await
    }
}

/// The failure of [`RepoWriter::match_upstreams`] after a fetch of `remote` that ended well,
/// as its own notice: `Fetched NAME, but could not match its branches by name.` (`that
/// remote` for a name that may hold a secret, as the fetch's sentences say), with the
/// failure's own sentence and detail as the detail, its kind and log entry kept.
pub fn match_failed(remote: &str, e: CoreError) -> CoreError {
    let name = if may_hold_a_secret(remote) {
        "that remote"
    } else {
        remote
    };
    CoreError {
        kind: e.kind,
        message: format!("Fetched {name}, but could not match its branches by name."),
        detail: Some(match e.detail {
            Some(detail) => format!("{}\n{detail}", e.message),
            None => e.message,
        }),
        log_entry: e.log_entry,
        access: None,
    }
}

/// Whether `e`, from [`check_upstream`], is a refusal (the name or remote fails a rule, or
/// Git answered no about the name) rather than a failure to check at all (Git could not be
/// run, was ended by a signal or exited with a code that is no answer, the run was
/// cancelled, a read failed): refusals are `GitFailed` and name no log entry, as a failing
/// Git run's error always does.
fn is_refusal(e: &CoreError) -> bool {
    e.kind == ErrorKind::GitFailed && e.log_entry.is_none()
}

/// Refuses making `remote/name` the upstream of local branch `branch` unless `branch` is a
/// local branch ([`find_branch`]), `remote` is, byte for byte, one of `remotes` (as `git
/// remote` listed them in this turn) and may reach Git ([`listed_remote`]), and `name`
/// passes `git check-ref-format --branch` and the app's shape check.
async fn check_upstream(
    turn: &WriteTurn<'_>,
    remotes: &[String],
    branch: &str,
    remote: &str,
    name: &str,
) -> Result<()> {
    find_branch(&turn.repo().gix_for_read()?, branch)?;
    listed_remote(remotes, remote)?;
    check_new_branch_name(turn, name).await
}

/// `Cancelled` when the write's token has fired, before an upstream write starts: from there
/// the write runs with a token that never fires, so a cancel cannot leave one of the two
/// settings without the other.
fn not_cancelled(turn: &WriteTurn<'_>) -> Result<()> {
    if turn.cancel().is_cancelled() {
        return Err(CoreError::new(
            ErrorKind::Cancelled,
            "The Git command was cancelled.",
        ));
    }
    Ok(())
}

/// Makes `remote/name` the upstream of `branch`, checked by [`check_upstream`]: `git branch
/// --set-upstream-to=REMOTE/NAME -- BRANCH` when this repository has that remote branch,
/// else the two settings written with `git config`. See [`RepoWriter::set_upstream`].
/// Either way Git writes the two settings one after the other, so a cancel is seen once,
/// before anything is written (then nothing is); from there the writes, and any putting
/// back, run with a token that never fires.
pub(crate) async fn write_upstream(
    turn: &WriteTurn<'_>,
    branch: &str,
    remote: &str,
    name: &str,
) -> Result<()> {
    let short = format!("{remote}/{name}");
    let tracking = format!("refs/remotes/{short}");
    let fetched = {
        let gix = turn.repo().gix_for_read()?;
        let exists = |full: &str| matches!(gix.try_find_reference(full), Ok(Some(_)));
        exists(&tracking)
            && tracking_ref(&gix, remote, &format!("refs/heads/{name}")) == tracking
            && !exists(&format!("refs/heads/{short}"))
            && !exists(&format!("refs/tags/{short}"))
    };
    not_cancelled(turn)?;
    let never = CancelToken::new();
    if fetched {
        let to = format!("--set-upstream-to={short}");
        return turn
            .run_cancellable(GitCmd::new(["branch", to.as_str(), "--", branch]), &never)
            .await
            .map(|_| ());
    }
    let merge = format!("refs/heads/{name}");
    let remote_key = format!("branch.{branch}.remote");
    let merge_key = format!("branch.{branch}.merge");
    // What the first write replaces, put back when the second fails: the branch never keeps
    // the new remote with its old merge value.
    let before: Vec<LocalSetting> = local_config(&turn.repo().gix_for_read()?, |section, sub| {
        section.eq_ignore_ascii_case(b"branch") && sub == Some(branch.as_bytes())
    })?
    .into_iter()
    .filter(|s| s.var.eq_ignore_ascii_case("remote"))
    .collect();
    let write = |key: &str, value: &str| {
        GitCmd::new(["config", "--local", "--replace-all", "--", key, value])
    };
    turn.run_cancellable(write(&remote_key, remote), &never)
        .await?;
    if let Err(e) = turn
        .run_cancellable(write(&merge_key, &merge), &never)
        .await
    {
        put_back(turn, &remote_key, &before).await;
        return Err(e);
    }
    Ok(())
}

/// Writes `branch.<b>.remote` (`key`) of the repository's own configuration back to
/// `before` (its entries in file order, read before a write replaced them). An upstream
/// value is untrusted: it is written back only when every entry is `.` or, byte for byte,
/// a configured remote's name that may reach Git (as [`carried_remote`] carries it), each
/// logged as `<value>`. Otherwise (no entry; an entry with no value, not text, or naming no
/// usable remote, an address with a password for one) the setting is unset: such a value
/// already meant "no upstream", which unsetting keeps, and it never reaches Git's command
/// line. Best effort: the failure that called for it is the one reported, and the step's
/// after-record holds what is left. Its commands run with a token that never fires, so a
/// cancel of the write cannot stop them.
///
/// [`carried_remote`]: crate::read::refs::carried_remote
async fn put_back(turn: &WriteTurn<'_>, key: &str, before: &[LocalSetting]) {
    let never = CancelToken::new();
    let remotes = match turn.repo().gix_for_read() {
        Ok(gix) => crate::read::refs::remote_names(&gix),
        Err(_) => Vec::new(),
    };
    let usable = |s: &LocalSetting| {
        s.text
            && s.value
                .as_deref()
                .is_some_and(|v| v == "." || remotes.iter().any(|r| r == v && is_usable_remote(r)))
    };
    if before.is_empty() || !before.iter().all(usable) {
        let _ = turn
            .run_cancellable(
                GitCmd::new(["config", "--local", "--unset-all", "--", key]),
                &never,
            )
            .await;
        return;
    }
    for (i, setting) in before.iter().enumerate() {
        let how = if i == 0 { "--replace-all" } else { "--add" };
        let value = setting.value.as_deref().unwrap_or_default();
        let mut cmd = GitCmd::new(["config", "--local", how, "--", key, value]);
        cmd.log_command_as = Some(format!("git config --local {how} -- {key} <value>"));
        if turn.run_cancellable(cmd, &never).await.is_err() {
            return;
        }
    }
}

/// The local branches [`RepoWriter::match_upstreams`] would give `remote`'s same-named
/// branch as their upstream, by name, read in-process: none unless `remote` is, byte for
/// byte, the repository's only remote; else each local branch whose name passes the
/// branch-name rule, that is not a symbolic reference, has no upstream setting at all, and
/// whose name is that of a branch of `remote` fetched here (its tracking reference, as the
/// fetch refspec maps it, exists and is not symbolic).
fn matches_by_name(gix: &gix::Repository, remote: &str) -> Vec<String> {
    let remotes = gix.remote_names();
    if remotes.len() != 1 || !remotes.iter().all(|r| r.as_bytes() == remote.as_bytes()) {
        return Vec::new();
    }
    let Ok(platform) = gix.references() else {
        return Vec::new();
    };
    let Ok(locals) = platform.local_branches() else {
        return Vec::new();
    };
    let direct = |full: &str| matches!(gix.try_find_reference(full), Ok(Some(r)) if r.target().try_id().is_some());
    let mut names: Vec<String> = locals
        .flatten()
        .filter_map(|r| {
            let name = std::str::from_utf8(r.name().shorten()).ok()?.to_string();
            let wanted = is_branch_name(&name)
                && r.target().try_id().is_some()
                && !upstream_settings(gix, name.as_bytes().as_bstr()).configured();
            wanted.then_some(name)
        })
        .filter(|name| {
            let tracking = format!("refs/remotes/{remote}/{name}");
            direct(&tracking)
                && tracking_ref(gix, remote, &format!("refs/heads/{name}")) == tracking
        })
        .collect();
    names.sort();
    names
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
                access: None,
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

/// Switches to the local branch for remote branch `name`: local `x` for `origin/x` if it
/// exists (wherever it points), else `x` made tracking it. `missing` when there is no
/// `refs/remotes/<name>`.
async fn switch_for_remote(
    turn: &WriteTurn<'_>,
    name: &str,
    missing: impl FnOnce() -> CoreError,
) -> Result<()> {
    let repo = turn.repo();
    let remote_ref = format!("refs/remotes/{name}");
    if !ref_exists(repo, &remote_ref, || {
        refused(format!(
            "The remote branch {name:?} could not be read, so nothing was done. Try again."
        ))
    })? {
        return Err(missing());
    }
    let local = local_name_for_remote(repo, name);
    if local == "HEAD" {
        return Err(refused(format!(
            "{name:?} only names the remote's default branch. Switch to that branch instead."
        )));
    }
    check_new_branch_name(turn, local).await?;
    if ref_exists(repo, &format!("refs/heads/{local}"), || {
        branch_unreadable(local)
    })? {
        return switch_to_local(turn, local).await;
    }
    // Only now is a local branch made: its name is bounded as every new one is (the rest
    // of `check_created_branch_name` was checked above).
    if name_part_too_long(local) {
        return Err(CoreError::new(ErrorKind::GitFailed, NAME_PART_TOO_LONG));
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
}

/// The longest part of the name of a branch being made, in bytes, a part being what lies
/// between two `/`: each part is a folder or the file under `refs/heads` that holds the
/// reference, and its file `NAME.lock` must fit the 255 bytes most file systems allow a
/// name. Git accepts longer parts, then fails with its own words, which repeat the name and
/// the repository's path.
pub const MAX_NAME_PART_BYTES: usize = 250;

/// The refusal of a name for a branch being made that has a part longer than
/// [`MAX_NAME_PART_BYTES`]: a fixed sentence, which does not repeat the name.
pub const NAME_PART_TOO_LONG: &str = "Each part of a branch name is at most 250 bytes long.";

/// Whether `name` has a `/`-separated part longer than [`MAX_NAME_PART_BYTES`].
pub fn name_part_too_long(name: &str) -> bool {
    name.split('/').any(|part| part.len() > MAX_NAME_PART_BYTES)
}

/// Refuses a name for a new local branch, one about to be made: a part longer than
/// [`MAX_NAME_PART_BYTES`] ([`NAME_PART_TOO_LONG`]), then as [`check_new_branch_name`]. Only
/// where a local branch is created (a new branch, a rename's new name, a worktree's new
/// branch, a remote switch that has to make the local branch, the reset's kept branch):
/// names that only refer to a branch, or name one on a remote, are not bounded.
pub(crate) async fn check_created_branch_name(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    if name_part_too_long(name) {
        return Err(CoreError::new(ErrorKind::GitFailed, NAME_PART_TOO_LONG));
    }
    check_new_branch_name(turn, name).await
}

/// Refuses a name for a branch about to be made, or named as a branch to make on a remote:
/// `HEAD`, a name that starts with `refs/`, or one [`check_branch_name`] refuses.
pub(crate) async fn check_new_branch_name(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    if name == "HEAD" || name.starts_with("refs/") {
        return Err(invalid_name(name, None));
    }
    check_branch_name(turn, name).await
}

/// The exit code of `git check-ref-format --branch` for a name it refuses (`fatal:`).
const REFUSED_NAME: i32 = 128;

/// Refuses `name` unless `git check-ref-format --branch` accepts it unchanged (it
/// expands `@{-1}` and the like, which are refused) and it does not start with `-`. Only
/// Git's answer about the name (exit code 128, or 1) is a refusal; Git ended by a signal or
/// with another code fails as the run's own failure.
pub(crate) async fn check_branch_name(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') {
        return Err(invalid_name(name, None));
    }
    let mut cmd = GitCmd::new(["check-ref-format", "--branch", name]);
    cmd.ok_codes = (0..=255).collect();
    // Git not running at all (or a cancel) is said as itself.
    let out = turn.run(cmd).await?;
    match out.code {
        0 => {}
        // Git's answer about the name: it refused it.
        REFUSED_NAME | 1 => {
            let detail = turn.runner().redact(&out.stderr);
            return Err(invalid_name(name, Some(detail)));
        }
        // Ended by a signal (-1) or with a code that is no answer about the name: a failure
        // to check, with its log entry, never a refusal (see `is_refusal`).
        _ => {
            let args = ["check-ref-format", "--branch", name].map(String::from);
            return Err(turn.failure(&out, &args));
        }
    }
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

/// Whether the reference `full_name` exists, as [`has_ref`], but a repository that cannot
/// be opened is its open error and a reference that cannot be read is `unreadable`'s:
/// neither is taken for a missing reference.
fn ref_exists(
    repo: &Repo,
    full_name: &str,
    unreadable: impl FnOnce() -> CoreError,
) -> Result<bool> {
    let gix = repo.gix_for_read()?;
    match gix.try_find_reference(full_name) {
        Ok(found) => Ok(found.is_some()),
        Err(_) => Err(unreadable()),
    }
}

/// Whether `start` (as [`revision_arg`] gives it) is the remote branch of branch `name`'s
/// own name: the reference it names is `refs/remotes/...`, and a remote configured in the
/// repository keeps its branch `name` there (`tracking_ref`), as `origin` keeps `x` in
/// `refs/remotes/origin/x`. Read in-process; unreadable is `false` (no upstream).
fn is_own_remote_branch(repo: &Repo, name: &str, start: &str) -> bool {
    let Ok(gix) = repo.gix_for_read() else {
        return false;
    };
    let Ok(Some(reference)) = gix.try_find_reference(start) else {
        return false;
    };
    let full = reference.name().as_bstr().to_owned();
    if !full.starts_with(b"refs/remotes/") {
        return false;
    }
    let branch = format!("refs/heads/{name}");
    crate::read::refs::remote_names(&gix)
        .iter()
        .any(|remote| tracking_ref(&gix, remote, &branch).as_bytes() == full.as_slice())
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

/// The refusal of `name` as a branch name: `GitFailed` with no log entry (so
/// `is_refusal` counts it as a refusal), with Git's redacted answer as `detail` when Git
/// gave one.
pub(crate) fn invalid_name(name: &str, detail: Option<String>) -> CoreError {
    CoreError {
        kind: ErrorKind::GitFailed,
        message: format!("{name:?} is not a valid branch name."),
        detail,
        log_entry: None,
        access: None,
    }
}

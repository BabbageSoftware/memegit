//! Clone, fetch, pull and push: the operations that talk to servers.
//!
//! Each runs one long `git` command with `--progress`, whose updates are parsed (see
//! [`progress`](crate::write::progress)) and paced before they reach `on_progress`.
//! Each can be cancelled through its [`CancelToken`], and a credential prompt that is
//! refused ends it as `PromptRefused` (the runner decides that).
//!
//! Every command here that talks to a server (clone, fetch, the fetch of a pull, push,
//! deleting a remote branch) runs with `-c protocol.ext.allow=never -c
//! protocol.fd.allow=never` (`NO_PROGRAM_TRANSPORTS`), so neither a pasted address nor
//! one stored in a repository's configuration (or a submodule's) can reach Git's
//! program-running transports. Names read from the repository (branches, remotes) are
//! passed after `--` or inside full refspecs, so none can be read as an option.
//!
//! The methods on [`RepoWriter`] hold one write turn for their checks, their command and
//! the reading of the outcome. Inside that turn only the list of remotes is read with
//! `git remote`; the rest of the configuration (the active remote, a branch's upstream,
//! a remote's fetch refspecs) is read in-process from a handle opened anew in the turn
//! ([`Repo::gix_for_read`](crate::Repo::gix_for_read)), not from the snapshot taken when
//! the repository was opened, so a setting changed since is seen.

use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use unicode_normalization::UnicodeNormalization;

use crate::platform::{self, DirIdentity};
use crate::prompt::{PromptAsker, PromptContext, PromptOperation};
use crate::read::upstream::{Upstream, validated as upstream_in};
use crate::read::worktrees;
use crate::write::branch_ops::{check_new_branch_name, write_upstream};
pub use crate::write::clone_url::{CloneUrl, check_clone_url, clone_folder_name};
pub use crate::write::github_remote::GithubRemote;
use crate::write::history_ops::{
    OpOutcome, ensure_not_stopped, refused, revision_arg, run_may_stop_cancellable,
};
use crate::write::net::{NetRun, NetTarget, net_plan};
use crate::write::progress::{Progress, Throttle, parse_line};
use crate::write::runner::SIGN_IN_FAILED;
use crate::write::{CancelToken, GitCmd, GitRunner, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result};
use gix::bstr::ByteSlice;

/// Placed before the subcommand of every command here.
pub(crate) const NO_PROGRAM_TRANSPORTS: [&str; 4] = [
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
];

/// Destinations of the clones running now in this process, so two clones can never share
/// one folder: each held by name (see [`claim_destination`]) and, once the folder exists,
/// by its identity on disk (see [`Claim::claim_identity`]).
static CLONING: Mutex<BTreeSet<Held>> = Mutex::new(BTreeSet::new());

/// One entry in [`CLONING`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Held {
    /// Canonical parent plus folder name, folded (see [`claim_key`]).
    Name(String),
    /// The folder's device and inode ([`platform::dir_identity`]).
    Dir(u64, u64),
}

/// Clones `url` into the folder `dest`, which must not exist (its parent must) or must
/// be an empty folder that is not a symbolic link. `url` passes [`CloneUrl::parse`]
/// first; a password in it is removed and never reaches Git (Git asks for it through
/// the credential prompt instead). Submodules are not cloned.
///
/// Refused while another clone in this process goes into the same folder, however its
/// path is spelled, or into a folder of the same parent whose name differs only by letter
/// case or Unicode normalisation form. A clone refused this way removes nothing.
///
/// On failure or cancellation, removes what this call created and nothing else: `dest`
/// itself when it did not exist before, otherwise only what is now inside it. Symbolic
/// links met while removing are removed, never followed.
pub async fn clone(
    runner: &GitRunner,
    url: &str,
    dest: &Path,
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<Repo> {
    clone_with_start(runner, url, dest, None, |_| {}, on_progress, cancel).await
}

/// [`clone`], calling `on_start` with the checked address once the destination is claimed
/// and prepared, just before Git runs; never when the clone is refused before that.
/// `op_id` names the operation in the credential prompts it raises.
pub async fn clone_with_start(
    runner: &GitRunner,
    url: &str,
    dest: &Path,
    op_id: Option<&str>,
    on_start: impl FnOnce(&CloneUrl),
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<Repo> {
    clone_claiming(
        runner,
        url,
        dest,
        ClaimName::Yes,
        op_id,
        on_start,
        on_progress,
        cancel,
    )
    .await
}

/// Whether [`clone_claiming`] claims the destination's name; only tests of the identity
/// claim on its own say `No`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClaimName {
    /// Claim the name as well as the folder's identity: every clone the app runs.
    Yes,
    /// Claim only the folder's identity, so a test can reach the identity claim alone.
    #[cfg_attr(not(test), allow(dead_code))]
    No,
}

/// The body of [`clone_with_start`].
// The arguments of `clone_with_start` plus `claim_name`, which only tests vary.
#[allow(clippy::too_many_arguments)]
async fn clone_claiming(
    runner: &GitRunner,
    url: &str,
    dest: &Path,
    claim_name: ClaimName,
    op_id: Option<&str>,
    on_start: impl FnOnce(&CloneUrl),
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<Repo> {
    let url = CloneUrl::parse(url)?;
    let mut claim = claim_destination(dest, claim_name)?;
    let dest = claim.dest.clone();
    let parent = dest.parent().expect("a claimed destination has a parent");
    let dest_arg = dest
        .to_str()
        .ok_or_else(|| refused("The destination folder's path is not valid UTF-8."))?;
    let made = prepare_destination(&dest)?;
    // Refused here, this call removes nothing, not even a folder it just created: another
    // clone that found that folder empty holds it now.
    claim.claim_identity()?;
    // Dropped before the claim: a clone dropped while it runs (the app shutting down)
    // leaves no partial folder that would refuse a later clone into it.
    let mut cleanup = Cleanup {
        dest: dest.clone(),
        made: Some(made),
    };

    let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
    args.extend(["clone", "--progress", "--", url.as_str(), dest_arg]);
    let mut cmd = net_plan(
        runner,
        None,
        NetRun::Clone,
        NetTarget::Address(url.as_str()),
    )
    .await
    .apply(GitCmd::new(args));
    // A clone the sign-in answers checks its files out in a second, plain run.
    let check_out = cmd.sign_in;
    cmd.remote_addresses = vec![url.as_str().to_string()];
    let (cmd, pacer) = with_progress(cmd, on_progress);
    let context = PromptContext {
        op_id: op_id.map(str::to_string),
        operation: PromptOperation::Clone,
        asker: PromptAsker::Clone {
            folder: dest
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            address: url.display(),
        },
    };
    on_start(&url);
    let checkout_context = context.clone();
    let result = runner.run(parent, cmd, context, cancel).await;
    flush(&pacer);
    let mut err = match result {
        // A finished clone is kept even if it cannot be opened: the error says why.
        Ok(_) => {
            cleanup.made = None;
            if check_out {
                crate::write::net::check_out_cloned(runner, &dest, checkout_context, cancel)
                    .await?;
            }
            return Repo::open(&dest);
        }
        Err(err) => err,
    };
    let target = dest.clone();
    cleanup.made = None;
    let removed = tokio::task::spawn_blocking(move || remove_created(&target, made))
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())));
    if let Err(e) = removed {
        let note = format!(
            "Could not remove the partly cloned files in {}: {e}",
            dest.display()
        );
        err.detail = Some(match err.detail {
            Some(detail) => format!("{detail}\n{note}"),
            None => note,
        });
    }
    // The folder is free again only once the cleanup is done.
    drop(claim);
    Err(err)
}

/// Removes what a clone made in `dest` ([`remove_created`]) when dropped while armed
/// (`made` set): for a clone whose future is dropped before it ends.
struct Cleanup {
    /// The clone's destination, as claimed.
    dest: PathBuf,
    /// What this clone made there; `None` once the clone finished or its own removal took
    /// over, so nothing is removed twice.
    made: Option<Made>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(made) = self.made.take() {
            let _ = remove_created(&self.dest, made);
        }
    }
}

/// A destination held in [`CLONING`], released when dropped.
struct Claim {
    /// The canonical parent joined with the folder name as given.
    dest: PathBuf,
    /// The entries in [`CLONING`] this claim holds.
    held: Vec<Held>,
}

impl Claim {
    /// Also holds the identity of the folder at `dest`, which exists now; refused when
    /// another clone holds it, and when `dest` is no longer a folder (replaced since it
    /// was prepared). Holds nothing more where the platform gives no identity.
    ///
    /// A known limit: an identity is a device and inode, held while that clone
    /// runs. Should its folder be deleted meanwhile and the volume give the same inode to
    /// a new folder, a clone into that new folder is refused as "already running" until
    /// the first clone ends. That takes a deletion during a clone and an inode reused at
    /// once; nothing is lost, and the refusal ends with the first clone.
    fn claim_identity(&mut self) -> Result<()> {
        let entry = match platform::dir_identity(&self.dest) {
            DirIdentity::Folder(device, inode) => Held::Dir(device, inode),
            DirIdentity::Unsupported => return Ok(()),
            DirIdentity::NotAFolder => {
                return Err(refused(format!(
                    "{} changed while the clone was being prepared and is no longer a \
                     folder. Choose another folder.",
                    self.dest.display()
                )));
            }
        };
        let mut cloning = CLONING.lock().unwrap_or_else(|e| e.into_inner());
        if !cloning.insert(entry.clone()) {
            return Err(busy(&self.dest));
        }
        self.held.push(entry);
        Ok(())
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut cloning = CLONING.lock().unwrap_or_else(|e| e.into_inner());
        for entry in &self.held {
            cloning.remove(entry);
        }
    }
}

/// `dest` folded so that spellings a case- or normalisation-insensitive volume (the macOS
/// default) reads as one folder give one key: Unicode-decomposed, case-folded (lower,
/// upper, then lower case again, so `ß` and `ss`, `ς` and `σ`, `ſ` and `s` meet), then
/// composed. Applied on every volume, so on a sensitive one two clones into folders whose
/// names differ only that way also run one at a time. An approximation of what a volume
/// treats as equal; the identity claim ([`Claim::claim_identity`]) is the exact one.
fn claim_key(dest: &Path) -> String {
    let decomposed: String = dest.to_string_lossy().nfd().collect();
    let folded = decomposed.to_lowercase().to_uppercase().to_lowercase();
    folded.nfc().collect()
}

/// The refusal for a destination another clone holds.
fn busy(dest: &Path) -> CoreError {
    refused(format!(
        "Another clone into {} is already running. Wait for it to finish, or choose \
         another folder.",
        dest.display()
    ))
}

/// Records `dest` (an absolute path) as being cloned into, keyed by its canonical parent
/// and its folder name (see [`claim_key`]) unless `claim_name` is `No`; refused when
/// another clone holds it.
fn claim_destination(dest: &Path, claim_name: ClaimName) -> Result<Claim> {
    let full_path = || refused("The destination must be a full path to a folder.");
    let (Some(parent), Some(name)) = (dest.parent(), dest.file_name()) else {
        return Err(full_path());
    };
    if !dest.is_absolute() {
        return Err(full_path());
    }
    let parent = platform::canonical(parent).map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: format!("The folder {} does not exist.", parent.display()),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })?;
    let dest = parent.join(name);
    if claim_name == ClaimName::No {
        return Ok(Claim {
            dest,
            held: Vec::new(),
        });
    }
    let key = Held::Name(claim_key(&dest));
    let mut cloning = CLONING.lock().unwrap_or_else(|e| e.into_inner());
    if !cloning.insert(key.clone()) {
        return Err(busy(&dest));
    }
    Ok(Claim {
        dest,
        held: vec![key],
    })
}

impl RepoWriter {
    /// Fetches every remote, one run per remote in the order `git remote` lists them
    /// (`git fetch --prune --progress -- <name>`, each through [`net_plan`]), removing
    /// remote branches that are gone from it. One remote failing does not stop the others:
    /// the error, once all have run, names the remotes that failed (see
    /// [`fetch_outcome`]). A cancellation stops at once. A repository with no remotes
    /// succeeds having done nothing. One step, which cannot be undone.
    pub async fn fetch_all(
        &self,
        op_id: Option<&str>,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Fetch,
            args: StepArgs::FetchAll,
        };
        self.step_cancellable(spec, cancel, async |turn| {
            let remotes = remote_names(turn, cancel).await?;
            let shared = Arc::new(Mutex::new(on_progress));
            let mut failed = Vec::new();
            for name in &remotes {
                if !is_usable_remote(name) {
                    failed.push((name.clone(), unusable_remote(name)));
                    continue;
                }
                let feed = shared.clone();
                let progress = move |update: Progress| {
                    (feed.lock().unwrap_or_else(|e| e.into_inner()))(update);
                };
                match fetch_one(turn, name, PromptOperation::Fetch, op_id, progress, cancel).await {
                    Ok(()) => {}
                    Err(e) if e.kind == ErrorKind::Cancelled => return Err(e),
                    Err(e) => failed.push((name.clone(), e)),
                }
            }
            fetch_outcome(remotes.len(), failed)
        })
        .await
    }

    /// Fetches remote `remote` only (`git fetch --prune --progress -- <remote>`, through
    /// [`net_plan`]). Refused before Git runs unless `remote` is, byte for byte, one of the
    /// names `git remote` lists and may reach Git (see [`listed_remote`]). One step, which
    /// cannot be undone.
    pub async fn fetch_remote(
        &self,
        op_id: Option<&str>,
        remote: &str,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Fetch,
            args: StepArgs::Remote {
                name: kept_remote(remote),
            },
        };
        self.step_cancellable(spec, cancel, async |turn| {
            let remotes = remote_names(turn, cancel).await?;
            listed_remote(&remotes, remote)?;
            fetch_one(
                turn,
                remote,
                PromptOperation::Fetch,
                op_id,
                on_progress,
                cancel,
            )
            .await
        })
        .await
    }

    /// Pulls into the current branch from its validated upstream
    /// ([`upstream_of`](crate::read::upstream::upstream_of)), as one step with two runs:
    /// for an upstream on a remote, first `git fetch --prune --progress -- <remote>`
    /// (through [`net_plan`]; when it fails nothing else runs), then, onto the upstream's
    /// remote-tracking branch, `git merge --ff` ([`PullMode::FfIfPossible`]), `git merge
    /// --ff-only` ([`PullMode::FfOnly`]) or `git rebase` ([`PullMode::Rebase`]). An upstream
    /// in this repository (`branch.<name>.remote` is `.`) fetches nothing and merges or
    /// rebases onto that branch. The person's `pull.rebase`, `pull.ff` and `merge.ff` do not
    /// decide: the mode does, said to Git explicitly. A branch with no commits yet takes the
    /// upstream's commit by `git merge --ff-only` in every mode.
    ///
    /// `Conflicts` when the merge or rebase stops with conflicted paths (the existing
    /// conflict flow follows); a stop without one is `GitFailed`, the operation left in
    /// progress as Git left it. A fast-forward that is not possible fails in Git's words.
    ///
    /// Refused before Git runs on a detached HEAD, on a branch with no valid upstream (`NAME
    /// has no upstream. Set one from its menu.`), and while a merge, rebase, cherry-pick or
    /// revert is in progress. Undo takes the branch back to where it was; what was fetched
    /// stays.
    pub async fn pull(
        &self,
        op_id: Option<&str>,
        mode: PullMode,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Pull,
            args: StepArgs::None,
        };
        self.step_cancellable(spec, cancel, async |turn| {
            pull_in_turn(turn, None, mode, op_id, on_progress, cancel).await
        })
        .await
    }

    /// Pulls local branch `branch`. Which way is chosen from HEAD before the write turn, and
    /// checked again inside it, before Git runs: when HEAD is on `branch` this is
    /// [`RepoWriter::pull`] with `mode` (its step is a `Pull`), refused in its turn if HEAD
    /// is no longer on `branch` then; otherwise a fast-forward, refused in its turn if
    /// `branch` has become the current branch. So it pulls `branch` or nothing, never
    /// another branch. A branch that is not checked out is pulled from its validated
    /// upstream by a fast-forward only, whatever `mode` says: for an upstream on a remote,
    /// fetches the upstream's branch (`git fetch --progress --write-fetch-head -- <remote>
    /// refs/heads/<from>`, through [`net_plan`]); for an upstream in this repository,
    /// fetches nothing and takes that branch's commit. Then it moves `branch` there with
    /// `git update-ref --no-deref -m <reason> refs/heads/<branch> <new> <old>`, which fails
    /// if the branch moved meanwhile. No checkout: HEAD, the index and the working tree are
    /// not touched. What was fetched stays, whatever the outcome.
    ///
    /// Fetch, then compare, then `update-ref` (not `git fetch <remote> <src>:<dst>`), so the
    /// refusals are the core's own words and never Git's text. When the commit pulled does
    /// not contain the branch, nothing moves: `NAME is already ahead of FROM: there is
    /// nothing to pull.` when the branch contains it, else `NAME cannot be pulled without
    /// switching to it: it and FROM have each got commits the other lacks. Switch to NAME,
    /// then pull.` Already there: succeeds and moves nothing.
    ///
    /// Refused before Git runs when there is no such branch, or it is a symbolic reference
    /// (see [`find_branch`]), when it has no valid upstream (`NAME has no upstream. Set one
    /// from its menu.`), when it became the current branch while the pull waited its turn,
    /// and when it is checked out in another worktree or being rebased here. The checkout
    /// checks run again after the fetch, just before the move.
    pub async fn pull_branch(
        &self,
        op_id: Option<&str>,
        branch: &str,
        mode: PullMode,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<OpOutcome> {
        if matches!(
            self.repo().head(),
            Ok(HeadState::Branch(current) | HeadState::Unborn(current)) if current == branch
        ) {
            let spec = StepSpec {
                kind: StepKind::Pull,
                args: StepArgs::None,
            };
            return self
                .step_cancellable(spec, cancel, async |turn| {
                    pull_in_turn(turn, Some(branch), mode, op_id, on_progress, cancel).await
                })
                .await;
        }
        let spec = StepSpec {
            kind: StepKind::PullBranch,
            args: StepArgs::Branch(kept_branch(self.repo(), branch)),
        };
        self.step_cancellable(spec, cancel, async |turn| {
            let (full, upstream) = {
                let gix = turn.repo().gix_for_read()?;
                let (full, _) = find_branch(&gix, branch)?;
                not_moved_here(turn, &gix, branch, &full, "while the pull waited its turn")?;
                let upstream = upstream_in(&gix, branch).ok_or_else(|| no_upstream(branch))?;
                (full, upstream)
            };
            let (fetched, from) = match &upstream {
                Upstream::Remote {
                    remote,
                    branch: from,
                } => {
                    let remotes = remote_names(turn, cancel).await?;
                    listed_remote(&remotes, remote).map_err(|_| no_upstream(branch))?;
                    let source = format!("refs/heads/{from}");
                    let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
                    args.extend([
                        "fetch",
                        "--progress",
                        "--write-fetch-head",
                        "--",
                        remote.as_str(),
                        source.as_str(),
                    ]);
                    let mut cmd = net_plan(
                        turn.runner(),
                        Some(turn.repo().workdir()),
                        NetRun::Fetch,
                        NetTarget::Remote(remote),
                    )
                    .await
                    .apply(GitCmd::new(args));
                    cmd.remote_addresses = remote_addresses(turn, std::slice::from_ref(remote))?;
                    let (cmd, pacer) = with_progress(cmd, on_progress);
                    let result = turn.run_as(cmd, PromptOperation::Pull, op_id, cancel).await;
                    flush(&pacer);
                    turn.note_remote_run(op_id, remote, false, result.is_ok());
                    result?;
                    let fetched = commit_id(turn, "FETCH_HEAD", cancel)
                        .await?
                        .ok_or_else(|| refused("The fetch brought no commit to pull."))?;
                    (fetched, format!("{remote}/{from}"))
                }
                Upstream::Local { branch: from } => {
                    let gix = turn.repo().gix_for_read()?;
                    let (_, id) = find_branch(&gix, from).map_err(|_| {
                        refused(format!(
                            "There is no branch {from} to pull into {branch} from."
                        ))
                    })?;
                    (id.to_string(), from.clone())
                }
            };
            let gix = turn.repo().gix_for_read()?;
            let (_, old) = find_branch(&gix, branch)?;
            let old = old.to_string();
            if old == fetched {
                return Ok(OpOutcome::Done);
            }
            if !is_ancestor(turn, &old, &fetched, cancel).await? {
                return Err(refused(
                    if is_ancestor(turn, &fetched, &old, cancel).await? {
                        format!("{branch} is already ahead of {from}: there is nothing to pull.")
                    } else {
                        format!(
                            "{branch} cannot be pulled without switching to it: it and \
                             {from} have each got commits the other lacks. Switch to \
                             {branch}, then pull."
                        )
                    },
                ));
            }
            // Someone may have checked it out while the fetch ran.
            not_moved_here(turn, &gix, branch, &full, "while its fetch ran")?;
            let reason = format!("GitPerseus: pull {branch} from {from} (fast-forward)");
            turn.run(GitCmd::new([
                "update-ref",
                "--no-deref",
                "-m",
                reason.as_str(),
                full.as_str(),
                fetched.as_str(),
                old.as_str(),
            ]))
            .await
            .map(|_| OpOutcome::Done)
        })
        .await
    }

    /// Pushes `branch` (a local branch's name; `None`: the current branch); never tags. A
    /// branch that is not checked out is pushed by the same rule, and HEAD, the index and
    /// the working tree are not touched. A named branch is found as `refs/heads/<branch>`
    /// before any Git command sees it (see [`find_branch`]); refused in words when there is
    /// none or its name starts with `-`.
    ///
    /// Where it goes: with `to`, to `to.remote` under `to.name`, with `--set-upstream` when
    /// `to.set_upstream` (refused before Git runs unless the remote is, byte for byte, one
    /// of the names `git remote` lists and may reach Git, and the name passes `git
    /// check-ref-format --branch` and the app's shape check). Without `to`, to the branch's
    /// validated upstream on a remote, as `git push --progress --porcelain
    /// --no-follow-tags -- REMOTE refs/heads/LOCAL:refs/heads/UPSTREAM`, the upstream left
    /// as it is; a branch with no upstream, or with one in this repository, is refused
    /// (`NAME has no upstream. Choose where to push it.`): the interface asks where.
    /// `remote.pushDefault` and `branch.<name>.pushRemote` are not read.
    /// [`RepoWriter::push_target`] says where a push goes.
    ///
    /// `forced`: force the push, replacing the remote branch only if it is still at the
    /// lease, the commit id the person saw when they confirmed
    /// (`--force-with-lease=<remote ref>:<lease>`, see [`PushTarget::tracking_oid`]). Never
    /// `--force`. It also carries the remote and the branch that were confirmed, and the
    /// local branch and its commit: the push is planned afresh (with the same `to`) and
    /// refused, with nothing pushed, when the plan's remote, branch, local branch or that
    /// branch's commit is not those (`The push changed since you confirmed it. Push again to
    /// see what it does now.`). The remote, the branch and the local branch are only
    /// compared: never passed to Git, logged or shown. The confirmed commit is what Git is
    /// told to send (`<commit>:refs/heads/<branch>`), so a commit made from outside after the
    /// check is not forced over the remote branch; when the push sets the upstream, it is
    /// written after the push succeeded, as [`RepoWriter::set_upstream`] writes it. If that
    /// write fails, the push still succeeded and its step is filed as the push that
    /// happened: the answer is `Some` notice, `Pushed BRANCH to REMOTE, but could not make
    /// it the upstream.` ([`upstream_not_set`]), and `None` otherwise. The lease
    /// and the confirmed commit are refused before Git runs unless both are object ids. A forced push the remote refuses because its branch moved fails as
    /// `GitFailed`, never `PushRejected`, so it is not offered again as is.
    ///
    /// `PushRejected` when a push that is not forced is refused because the remote
    /// branch has commits this one does not, as Git's `--porcelain` status line for the
    /// one ref pushed says (see [`push_status`]); never from standard error, which the
    /// remote side can write to.
    pub async fn push(
        &self,
        op_id: Option<&str>,
        branch: Option<&str>,
        to: Option<&PushTo>,
        forced: Option<&ForcedPush>,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<Option<CoreError>> {
        let lease = forced.map(|f| f.lease.as_str());
        if let Some(forced) = forced
            && !(is_object_id(&forced.lease) && is_object_id(&forced.source_oid))
        {
            return Err(refused(
                "Cannot force push: the expected commit id is not valid.",
            ));
        }
        let spec = StepSpec {
            kind: StepKind::Push,
            args: match branch {
                Some(name) => StepArgs::Branch(kept_branch(self.repo(), name)),
                None => StepArgs::None,
            },
        };
        self.step_cancellable(spec, cancel, async |turn| {
            // One handle for the branch and the destination, in this turn.
            let gix = crate::write::history_ops::check_handle(turn.repo())?;
            let branch = push_branch(&gix, branch)?;
            let remotes = remote_names(turn, cancel).await?;
            let plan = push_plan(&gix, &branch, to, &remotes)?;
            drop(gix);
            if let Some(to) = to {
                check_new_branch_name(turn, &to.name).await?;
            }
            if let Some(forced) = forced
                && (forced.remote != plan.remote
                    || forced.branch != plan.branch()
                    || forced.source != plan.source_branch()
                    || forced.source_oid != plan.source_oid)
            {
                return Err(refused(
                    "The push changed since you confirmed it. Push again to see what it does now.",
                ));
            }
            let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS.map(String::from).to_vec();
            args.extend(
                ["push", "--progress", "--porcelain", "--no-follow-tags"].map(String::from),
            );
            if plan.sets_upstream {
                args.push("--set-upstream".into());
            }
            if let Some(lease) = lease {
                args.push(format!("--force-with-lease={}:{lease}", plan.target));
            }
            // A forced push sends the commit the person confirmed (checked against the
            // branch above), never what the branch holds when Git runs: a commit made from
            // outside in between is not forced over the remote branch. Git sets no upstream
            // for a commit id: the branch's upstream is written once the push succeeded.
            let source = match forced {
                Some(forced) => forced.source_oid.as_str(),
                None => plan.source.as_str(),
            };
            args.extend([
                "--".to_string(),
                plan.remote.clone(),
                format!("{source}:{}", plan.target),
            ]);
            let Some(PushRefused { err, line }) = run_push(
                turn,
                args,
                &plan.remote,
                (source, &plan.target),
                op_id,
                on_progress,
                cancel,
            )
            .await?
            else {
                // The push went through: a failure now is told, never the push's.
                if forced.is_some()
                    && plan.sets_upstream
                    && let Err(e) =
                        write_upstream(turn, plan.source_branch(), &plan.remote, plan.branch())
                            .await
                {
                    return Ok(Some(upstream_not_set(
                        plan.source_branch(),
                        &plan.remote,
                        e,
                    )));
                }
                return Ok(None);
            };
            let remote_branch = format!(
                "{}/{}",
                plan.remote,
                plan.target
                    .strip_prefix("refs/heads/")
                    .unwrap_or(&plan.target)
            );
            let status = line
                .as_ref()
                .and_then(|(flag, summary)| classify(flag, summary));
            Err(match (status, lease) {
                (Some(PushStatus::Behind), None) => CoreError {
                    kind: ErrorKind::PushRejected,
                    message: format!(
                        "The push was refused: {remote_branch} has commits that this branch \
                         does not have. Pull first, or force push with a lease."
                    ),
                    detail: err.detail,
                    log_entry: err.log_entry,
                    access: None,
                },
                (Some(PushStatus::StaleLease), Some(lease)) => CoreError {
                    kind: ErrorKind::GitFailed,
                    message: format!(
                        "The forced push was refused: {remote_branch} is no longer at {}, \
                         the commit you confirmed. Fetch, look at what changed, and decide \
                         again.",
                        &lease[..lease.len().min(10)]
                    ),
                    detail: err.detail,
                    log_entry: err.log_entry,
                    access: None,
                },
                _ => err,
            })
        })
        .await
    }

    /// Where [`RepoWriter::push`] would push `branch` (`None`: the current branch) with
    /// `to` now, and the commit the remote branch was at when this repository last fetched
    /// it. Refused as `push` is (detached HEAD, no commits, no such branch, no upstream and
    /// no `to`, a `to` that is refused). Read in-process, without the write turn, so a fetch
    /// or push running meanwhile does not hold it up and no Git command runs: the remotes
    /// as the configuration lists them, and `to`'s name checked by [`is_branch_name`]
    /// (`push` asks Git itself again).
    ///
    /// [`is_branch_name`]: crate::is_branch_name
    pub async fn push_target(
        &self,
        branch: Option<&str>,
        to: Option<&PushTo>,
        // Nothing waits, so there is nothing to cancel; kept for the callers.
        _cancel: &CancelToken,
    ) -> Result<PushTarget> {
        let repo = self.repo();
        // One handle for every read the choice makes.
        let gix = crate::write::history_ops::check_handle(repo)?;
        let branch = push_branch(&gix, branch)?;
        let remotes = crate::read::refs::remote_names(&gix);
        let plan = push_plan(&gix, &branch, to, &remotes)?;
        if let Some(to) = to
            && !crate::is_branch_name(&to.name)
        {
            return Err(crate::write::branch_ops::invalid_name(&to.name, None));
        }
        // Only a full name: a short one would be looked up as Git abbreviates.
        let tracking_oid = plan
            .tracking
            .starts_with("refs/")
            .then(|| {
                gix.try_find_reference(plan.tracking.as_str())
                    .ok()
                    .flatten()
            })
            .flatten()
            .and_then(|mut r| r.peel_to_id().ok().map(|id| id.detach().to_string()));
        Ok(PushTarget {
            source: plan.source_branch().to_string(),
            source_oid: plan.source_oid.clone(),
            branch: plan.branch().to_string(),
            remote: plan.remote,
            tracking: plan
                .tracking
                .strip_prefix("refs/remotes/")
                .unwrap_or(&plan.tracking)
                .to_string(),
            tracking_oid,
            sets_upstream: plan.sets_upstream,
        })
    }

    /// Deletes branch `name` on remote `remote`:
    /// `git push --progress --porcelain --force-with-lease=refs/heads/NAME:SEEN_OID --
    /// REMOTE :refs/heads/NAME` (through [`net_plan`]), so a branch that moved on the server
    /// since the last fetch is not deleted. One step, which cannot be undone. An operation
    /// like [`RepoWriter::push`]: `op_id` and `on_progress` go to the run, and `cancel`
    /// stops it.
    ///
    /// Refused before Git runs unless `remote` is, byte for byte, one of the names `git
    /// remote` lists and may reach Git ([`listed_remote`]); for `HEAD` (the remote's pointer
    /// to its default branch); unless `name` is a branch name and this repository has the
    /// remote branch now (its copy, as the remote's fetch refspec maps `refs/heads/NAME`,
    /// not a symbolic reference); and unless `seen_oid` is the commit that copy is at now
    /// (`REMOTE/NAME has moved since you looked at it.`). A lease that no longer holds on
    /// the server fails in the core's words; any other refusal in Git's.
    pub async fn delete_remote_branch(
        &self,
        op_id: Option<&str>,
        remote: &str,
        name: &str,
        seen_oid: &str,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::DeleteRemoteBranch,
            args: StepArgs::RemoteBranch {
                remote: kept_remote(remote),
                name: if crate::is_branch_name(name) {
                    name.into()
                } else {
                    String::new()
                },
            },
        };
        self.step_cancellable(spec, cancel, async |turn| {
            let remotes = remote_names(turn, cancel).await?;
            listed_remote(&remotes, remote)?;
            // A listed name that could hold a secret is not quoted, as `listed_remote` and
            // the fetch's sentences do: `that remote` in its place.
            let secret = may_hold_a_secret(remote);
            let on = if secret { "that remote" } else { remote };
            // `REMOTE/NAME` at the start of a sentence.
            let full = if secret {
                format!("The branch {name} on that remote")
            } else {
                format!("{remote}/{name}")
            };
            if name == "HEAD" {
                return Err(refused(if secret {
                    "HEAD only points at the remote's default branch, so it is not deleted."
                        .to_string()
                } else {
                    format!(
                        "{remote}/HEAD only points at the remote's default branch, so it is \
                         not deleted."
                    )
                }));
            }
            let gone = || {
                refused(if secret {
                    format!(
                        "There is no branch {name} on that remote now: it may have been deleted \
                         already. Fetch to see the remote's branches."
                    )
                } else {
                    format!(
                        "There is no branch {remote}/{name} now: it may have been deleted \
                         already. Fetch to see the remote's branches."
                    )
                })
            };
            // A name outside the branch-name rule is never quoted: it is not a value the
            // core has checked.
            if !crate::is_branch_name(name) {
                return Err(refused(format!(
                    "There is no such branch on {on} now: it may have been deleted \
                     already. Fetch to see the remote's branches."
                )));
            }
            let target = format!("refs/heads/{name}");
            let now = {
                let gix = turn.repo().gix_for_read()?;
                let tracking = tracking_ref(&gix, remote, &target);
                let found = gix
                    .try_find_reference(tracking.as_str())
                    .ok()
                    .flatten()
                    .ok_or_else(gone)?;
                // A symbolic reference is a pointer, not the remote's branch.
                found
                    .target()
                    .try_id()
                    .map(|id| id.to_string())
                    .ok_or_else(gone)?
            };
            if !is_object_id(seen_oid) || seen_oid != now {
                return Err(refused(format!(
                    "{full} has moved since you looked at it (it is at {} now). Look \
                     at it again, then delete it if you still want to.",
                    &now[..now.len().min(7)]
                )));
            }
            let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS.map(String::from).to_vec();
            args.extend([
                "push".to_string(),
                "--progress".to_string(),
                "--porcelain".to_string(),
                format!("--force-with-lease={target}:{seen_oid}"),
                "--".to_string(),
                remote.to_string(),
                format!(":{target}"),
            ]);
            let Some(PushRefused { err, line }) = run_push(
                turn,
                args,
                remote,
                ("(delete)", &target),
                op_id,
                on_progress,
                cancel,
            )
            .await?
            else {
                return Ok(());
            };
            let status = line
                .as_ref()
                .and_then(|(flag, summary)| classify(flag, summary));
            Err(match status {
                Some(PushStatus::StaleLease) => CoreError {
                    kind: ErrorKind::GitFailed,
                    message: format!(
                        "{full} was not deleted: it has moved on the server since the \
                         last fetch. Fetch, look at what changed, and decide again."
                    ),
                    detail: err.detail,
                    log_entry: err.log_entry,
                    access: None,
                },
                _ => err,
            })
        })
        .await
    }
    /// Adds remote `name` with the GitHub address `url`, stored as [`GithubRemote::parse`]
    /// gives it; nothing is fetched. A refused address runs no Git command and is not kept
    /// in the step. `name` is refused before `git remote add` runs: see
    /// [`check_remote_name`]. A name outside [`is_remote_name`] may be an address pasted
    /// into the wrong field, with a token in it: it is not kept in the step either (whose
    /// title is then `Add remote`). Both go to Git after `--`.
    ///
    /// Adding a remote never moves the active remote: when there were remotes before and
    /// the one active then would not be active after the add (the new remote is `origin`,
    /// or sorts first, and nothing chosen names a configured remote), the same step also
    /// writes the remote active before into [`ACTIVE_REMOTE_KEY`] (`git config --local`),
    /// a name `git remote` listed before the add. With no remote before (the add leaves
    /// exactly one, as `git remote` listed in this turn), the same step writes the new
    /// remote into [`ACTIVE_REMOTE_KEY`]: the first remote is the active one, and a second
    /// remote added later never moves that mark by itself.
    pub async fn remote_add(&self, name: &str, url: &str) -> Result<()> {
        let remote = GithubRemote::parse(url);
        let spec = StepSpec {
            kind: StepKind::RemoteAdd,
            args: StepArgs::RemoteAdd {
                name: kept_remote(name),
                // Only an accepted address, which holds no password or token.
                url: remote.as_ref().map(|r| r.url.clone()).unwrap_or_default(),
            },
        };
        self.step(spec, async |turn| {
            let remote = remote?;
            check_remote_name(turn, name).await?;
            let remotes = remote_names(turn, &CancelToken::new()).await?;
            // The active remote before the add, kept when the add alone would move it.
            let kept = match active_remote(turn, &remotes)? {
                Some(before) => {
                    let mut after = remotes.clone();
                    after.push(name.to_string());
                    let gix = turn.repo().gix_for_read()?;
                    let moved =
                        crate::read::refs::active_remote(&gix, &after) != Some(before.clone());
                    moved.then_some(before)
                }
                None => None,
            };
            turn.run(GitCmd::new(["remote", "add", "--", name, &remote.url]))
                .await?;
            // The first remote: recorded as the active one.
            let active = kept.or_else(|| remotes.is_empty().then(|| name.to_string()));
            if let Some(active) = active {
                let mut cmd = GitCmd::new([
                    "config",
                    "--local",
                    "--replace-all",
                    "--",
                    ACTIVE_REMOTE_KEY,
                    active.as_str(),
                ]);
                // A remote configured by hand, outside the name rule: the key only.
                if !is_remote_name(&active) {
                    cmd.log_command_as = Some(format!(
                        "git config --local --replace-all -- {ACTIVE_REMOTE_KEY} <name>"
                    ));
                }
                turn.run(cmd).await?;
            }
            Ok(())
        })
        .await
    }

    /// Makes remote `name` the active remote: writes it to `perseus.activeRemote` in the
    /// repository's own configuration (every earlier value of the key replaced). Refused
    /// before Git writes anything unless `name` is, byte for byte, one of the names `git
    /// remote` lists (`There is no remote named "NAME".`), and when it starts with `-`
    /// (`The remote "NAME" cannot be used: its name starts with "-".`), and for `.`, which
    /// [`is_usable_remote`] leaves out. A name outside [`is_remote_name`] is not
    /// kept in the step (whose title is then `Change the active remote`) nor in the log
    /// (`<name>` in its place) and, when it could hold a secret ([`may_hold_a_secret`]),
    /// not quoted in the refusal.
    pub async fn remote_set_active(&self, name: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::RemoteSetActive,
            args: StepArgs::RemoteSetActive {
                name: kept_remote(name),
            },
        };
        self.step(spec, async |turn| {
            let remotes = remote_names(turn, &CancelToken::new()).await?;
            // Listed byte for byte, and not read by Git as an option.
            crate::write::remote_manage::refuse_unconfigured(&remotes, name)?;
            // Configured by hand (Git refuses to add it), but read as this repository.
            if !is_usable_remote(name) {
                return Err(refused(
                    "The remote \".\" cannot be used: Git reads \".\" as this repository.",
                ));
            }
            let mut cmd = GitCmd::new([
                "config",
                "--local",
                "--replace-all",
                "--",
                ACTIVE_REMOTE_KEY,
                name,
            ]);
            // A name configured by hand that the step does not keep ([`kept_remote`]), so
            // could hold a secret the scrub does not know: the log names the key only.
            if !is_remote_name(name) {
                cmd.log_command_as = Some(format!(
                    "git config --local --replace-all -- {ACTIVE_REMOTE_KEY} <name>"
                ));
            }
            turn.run(cmd).await.map(|_| ())
        })
        .await
    }
}

// Moved to the read side; re-exported here so callers keep their paths.
pub use crate::read::refs::ACTIVE_REMOTE_KEY;
pub(crate) use crate::read::refs::{choose_active_remote, is_usable_remote};

/// The active remote among `remotes` (from [`remote_names`], in this turn): the choice is
/// read in-process, as the references read reads it
/// ([`active_remote`](crate::read::refs::active_remote)), never by a Git command whose
/// output the operation log would keep.
pub(crate) fn active_remote(turn: &WriteTurn<'_>, remotes: &[String]) -> Result<Option<String>> {
    if remotes.is_empty() {
        return Ok(None);
    }
    let gix = turn.repo().gix_for_read()?;
    Ok(crate::read::refs::active_remote(&gix, remotes))
}

/// The longest remote name accepted, in bytes: the name is a folder's name under
/// `refs/remotes/`, and most file systems allow 255 bytes.
const MAX_REMOTE_NAME_BYTES: usize = 255;

/// The most characters of a refused name its refusal quotes.
const SHOWN_NAME_CHARS: usize = 40;

/// Whether `name` is a remote name GitPerseus adds: 1 to [`MAX_REMOTE_NAME_BYTES`] bytes of
/// letters, digits, `.`, `_` and `-`, not starting with `.` or `-`, not ending with `.`
/// or `.lock`, without `..`, and not `HEAD` in any letter case. Git accepts more (`]`,
/// `"`, `@`, format characters), but `git remote remove` cannot remove a name with `]`,
/// and the others read like revisions or hide what they are in a list.
pub(crate) fn is_remote_name(name: &str) -> bool {
    (1..=MAX_REMOTE_NAME_BYTES).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !name.starts_with(['.', '-'])
        && !name.ends_with('.')
        && !name.ends_with(".lock")
        && !name.contains("..")
        && !name.eq_ignore_ascii_case("HEAD")
}

/// `name` as a step's record keeps it (and so its title): as given when inside the
/// remote-name rule ([`is_remote_name`]), which holds no password or token; else empty.
/// Every step that names a remote keeps it through this one rule.
pub(crate) fn kept_remote(name: &str) -> String {
    if is_remote_name(name) {
        name.into()
    } else {
        String::new()
    }
}

/// Whether a refused name is not quoted back: longer than [`SHOWN_NAME_CHARS`], or with
/// `@`, `:`, `/`, whitespace or a control character, as an address (with a password or a
/// token) pasted into the name has.
pub(crate) fn may_hold_a_secret(name: &str) -> bool {
    name.chars().count() > SHOWN_NAME_CHARS
        || name
            .chars()
            .any(|c| matches!(c, '@' | ':' | '/') || c.is_whitespace() || c.is_control())
}

/// Refuses a name for a new remote that is not [`is_remote_name`], that makes
/// `refs/remotes/<name>/HEAD` a name `git check-ref-format` refuses (a second net), or
/// that is a configured remote's name in any letter case (on a file system that ignores
/// case, two such remotes would share their branches' folder).
pub(crate) async fn check_remote_name(turn: &WriteTurn<'_>, name: &str) -> Result<()> {
    let invalid = || {
        refused(if may_hold_a_secret(name) {
            "That is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\".".into()
        } else {
            format!(
                "{name:?} is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\"."
            )
        })
    };
    if !is_remote_name(name) {
        return Err(invalid());
    }
    let full = format!("refs/remotes/{name}/HEAD");
    turn.run(GitCmd::new(["check-ref-format", full.as_str()]))
        .await
        .map_err(|e| CoreError {
            detail: e.detail,
            ..invalid()
        })?;
    let configured = remote_names(turn, &CancelToken::new()).await?;
    if let Some(taken) = configured.iter().find(|r| r.eq_ignore_ascii_case(name)) {
        return Err(refused(if taken == name {
            format!("A remote named {name:?} already exists.")
        } else {
            format!(
                "A remote named {taken:?} already exists; names that differ only in letter \
                 case would share its branches."
            )
        }));
    }
    Ok(())
}

/// Where a push of a branch (the current one when none is named) goes: see
/// [`RepoWriter::push_target`].
#[derive(serde::Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    /// The local branch pushed, e.g. `main`: the one named, else the current branch.
    pub source: String,
    /// The commit `source` is at: what the push sends.
    pub source_oid: String,
    /// The remote pushed to: the upstream's, or the one the push was given.
    pub remote: String,
    /// The branch on the remote, e.g. `main`.
    pub branch: String,
    /// This repository's copy of that branch, e.g. `origin/main`.
    pub tracking: String,
    /// The commit `tracking` points at: where the remote branch was at the last fetch.
    /// `None` when there is no such copy (never fetched): a forced push is then not
    /// possible.
    pub tracking_oid: Option<String>,
    /// True when the push also sets the branch's upstream (`--set-upstream`): asked for
    /// with [`PushTo::set_upstream`].
    pub sets_upstream: bool,
}

/// Where a push goes when it is not to the branch's upstream: see [`RepoWriter::push`].
#[derive(serde::Deserialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PushTo {
    /// The remote, by its name: refused unless `git remote` lists it, byte for byte.
    pub remote: String,
    /// The branch's name on the remote, without `refs/heads/`: one it has, or a new one.
    pub name: String,
    /// Also make it the branch's upstream (`--set-upstream`).
    pub set_upstream: bool,
}

/// How a pull brings the upstream's commits into the current branch: see
/// [`RepoWriter::pull`]. The app's saved choice, never the person's `pull.*` settings.
#[derive(
    serde::Serialize, serde::Deserialize, specta::Type, Clone, Copy, Debug, Default, PartialEq, Eq,
)]
pub enum PullMode {
    /// `git merge --ff`: fast-forward when possible, else a merge commit.
    #[default]
    FfIfPossible,
    /// `git merge --ff-only`: refused when the branches have diverged.
    FfOnly,
    /// `git rebase`: the branch's own commits replayed on the upstream.
    Rebase,
}

/// A forced push, as the person confirmed it: see [`RepoWriter::push`].
#[derive(serde::Deserialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct ForcedPush {
    /// The commit id the remote branch must still be at: the confirmed
    /// [`PushTarget::tracking_oid`].
    pub lease: String,
    /// The confirmed [`PushTarget::remote`]; only compared with where the push goes now.
    pub remote: String,
    /// The confirmed [`PushTarget::branch`]; only compared with where the push goes now.
    pub branch: String,
    /// The confirmed [`PushTarget::source`]; only compared with what the push sends now.
    pub source: String,
    /// The confirmed [`PushTarget::source_oid`]: compared with the branch's commit now, then
    /// the commit the push sends.
    pub source_oid: String,
}

/// What [`push_plan`] decided.
struct PushPlan {
    /// The remote pushed to: byte for byte one `git remote` listed in this turn (or, for
    /// `push_target`, one the configuration lists).
    remote: String,
    /// `refs/heads/<branch>`.
    source: String,
    /// The commit `source` is at.
    source_oid: String,
    /// The full name of the branch on the remote.
    target: String,
    /// The full name of the remote-tracking branch for `target`.
    tracking: String,
    /// The push also sets the upstream: only when `PushTo::set_upstream` asked for it.
    sets_upstream: bool,
}

impl PushPlan {
    /// The local branch pushed, `source` without `refs/heads/`: [`PushTarget::source`].
    fn source_branch(&self) -> &str {
        self.source
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.source)
    }

    /// The branch on the remote, `target` without `refs/heads/`: [`PushTarget::branch`].
    fn branch(&self) -> &str {
        self.target
            .strip_prefix("refs/heads/")
            .unwrap_or(&self.target)
    }
}

/// The local branch [`RepoWriter::push`] pushes for `branch` (`None`: the current
/// branch), refused when there is none to push. One rule for every branch: the toolbar's
/// Push is the case of the current one.
fn push_branch(gix: &gix::Repository, branch: Option<&str>) -> Result<String> {
    let head = crate::repo::head_state(gix)?;
    Ok(match (branch, head) {
        (Some(name), head) => {
            match find_branch(gix, name) {
                Ok(_) => name.to_string(),
                // The current branch, with no commits yet.
                Err(_) if head == HeadState::Unborn(name.to_string()) => {
                    return Err(refused(format!(
                        "The branch {name:?} has no commits yet, so there is nothing to push."
                    )));
                }
                Err(e) => return Err(e),
            }
        }
        (None, HeadState::Branch(name)) => {
            current_push_branch(gix, &name)?;
            name
        }
        (None, HeadState::Detached(_)) => {
            return Err(refused(
                "HEAD is detached (not on a branch), so there is no branch to push. \
                 Switch to a branch, or create one here, first.",
            ));
        }
        (None, HeadState::Unborn(name)) => {
            return Err(refused(format!(
                "The branch {name:?} has no commits yet, so there is nothing to push."
            )));
        }
    })
}

/// Chooses the remote and branch [`RepoWriter::push`] pushes local branch `branch` (from
/// [`push_branch`]) to with `to`, among the configured `remotes`. `to`'s name is the
/// caller's to check.
fn push_plan(
    gix: &gix::Repository,
    branch: &str,
    to: Option<&PushTo>,
    remotes: &[String],
) -> Result<PushPlan> {
    let (remote, on_remote, sets_upstream) = match to {
        Some(to) => {
            listed_remote(remotes, &to.remote)?;
            (to.remote.clone(), to.name.clone(), to.set_upstream)
        }
        None => match upstream_in(gix, branch) {
            Some(Upstream::Remote {
                remote,
                branch: upstream,
            }) if remotes.contains(&remote) => (remote, upstream, false),
            _ => {
                return Err(refused(format!(
                    "{branch} has no upstream. Choose where to push it."
                )));
            }
        },
    };
    let source = format!("refs/heads/{branch}");
    // Read in-process: no Git command, so nothing for the operation log to keep.
    let source_oid = gix
        .try_find_reference(source.as_str())
        .map_err(|_| branch_unreadable(branch))?
        .ok_or_else(|| {
            refused(format!(
                "The branch {branch:?} has no commits yet, so there is nothing to push."
            ))
        })?
        .peel_to_id()
        .map_err(|_| branch_unreadable(branch))?
        .detach()
        .to_string();
    let target = format!("refs/heads/{on_remote}");
    let tracking = tracking_ref(gix, &remote, &target);
    Ok(PushPlan {
        remote,
        source,
        source_oid,
        target,
        tracking,
        sets_upstream,
    })
}

/// The current branch `name` (HEAD's, as [`HeadState::Branch`] gives it) as a push of the
/// current branch takes it, and its commit: it goes through the same refusals as a named
/// one ([`find_branch`]), checked on the branch HEAD names itself, not the one a chain of
/// links ends at. [`push_plan`] and the pull request read
/// ([`pr_context`](crate::read::pull_request::pr_context)) decide from this one rule.
pub(crate) fn current_push_branch(gix: &gix::Repository, name: &str) -> Result<gix::ObjectId> {
    let direct = gix
        .find_reference("HEAD")
        .ok()
        .and_then(|head| match head.target() {
            gix::refs::TargetRef::Symbolic(to) => Some(to.shorten().to_string()),
            gix::refs::TargetRef::Object(_) => None,
        })
        .unwrap_or_else(|| name.to_string());
    find_branch(gix, &direct).map(|(_, id)| id)
}

/// Where a push of local branch `branch` to `remote` goes, as the pull request read
/// ([`pr_context`](crate::read::pull_request::pr_context)) asks it: the full name of the
/// branch on the remote, its validated upstream's when that is on `remote`, else the same
/// name; and this repository's copy of that branch ([`tracking_ref`]). Only a validated
/// name reaches the result.
pub(crate) fn push_destination(
    gix: &gix::Repository,
    branch: &str,
    remote: &str,
) -> (String, String) {
    let on_remote = match upstream_in(gix, branch) {
        Some(Upstream::Remote {
            remote: r,
            branch: upstream,
        }) if r == remote => upstream,
        _ => branch.to_string(),
    };
    let target = format!("refs/heads/{on_remote}");
    let tracking = tracking_ref(gix, remote, &target);
    (target, tracking)
}

/// A push's one ref that Git did not update (exit code 1): see [`run_push`].
pub(crate) struct PushRefused {
    /// The runner's error, with the status line's summary added to its detail.
    pub err: CoreError,
    /// The flag and summary of the ref's one status line ([`status_line`]), if there is
    /// exactly one.
    pub line: Option<(String, String)>,
}

/// Runs `git push` with `args` (which end with `-- <remote> <source>:<target>`) to
/// `remote`, as [`RepoWriter::push`] and
/// [`RepoWriter::push_tag`](crate::write::RepoWriter::push_tag) run it: the app's SSH key
/// chosen from the remote's addresses, credentials prompted for as a push, progress paced
/// to `on_progress`, `cancel` able to stop it. `None` when Git updated the ref. Exit code
/// 1 failing as `GitFailed` gives [`PushRefused`], with the status line for `pair` read
/// from standard output and its summary joined to the detail; any other failure, and a
/// push GitHub refused the signed-in account ([`PUSH_DENIED`](crate::write::runner::PUSH_DENIED)),
/// is returned as the error.
pub(crate) async fn run_push(
    turn: &WriteTurn<'_>,
    args: Vec<String>,
    remote: &str,
    pair: (&str, &str),
    op_id: Option<&str>,
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<Option<PushRefused>> {
    let (source, target) = pair;
    let mut cmd = net_plan(
        turn.runner(),
        Some(turn.repo().workdir()),
        NetRun::Push,
        NetTarget::Remote(remote),
    )
    .await
    .apply(GitCmd::new(args));
    // What Git runs, for the failure's words.
    let args = cmd.args.clone();
    // 1: some ref was not updated. Its status line is read before failing.
    cmd.ok_codes = vec![0, 1];
    cmd.remote_addresses = remote_addresses(turn, &[remote.to_string()])?;
    let (cmd, pacer) = with_progress(cmd, on_progress);
    let result = turn.run_as(cmd, PromptOperation::Push, op_id, cancel).await;
    flush(&pacer);
    // Exit 1 (a ref not updated) is no push that went through.
    turn.note_remote_run(
        op_id,
        remote,
        true,
        matches!(&result, Ok(out) if out.code == 0),
    );
    let out = result?;
    if out.code == 0 {
        return Ok(None);
    }
    let mut err = turn.failure(&out, &args);
    // GitHub refused the account: the ruling's sentence exactly, with nothing of Git's or
    // the server's, and no caller's words in its place.
    if err.kind != ErrorKind::GitFailed || out.push_denied {
        return Err(err);
    }
    let line = status_line(&out.stdout, source, target);
    // Git prints some reasons only in its status table (a server's `ng` text, for
    // example): the one line's summary joins the detail, as text from the server.
    if let Some((flag, summary)) = &line {
        // The server's reason only chooses our own sentence; none of it is copied there.
        if lacks_workflow_scope(flag, summary) {
            err.message = NO_WORKFLOW_SCOPE.into();
        }
        let note = format!("Git's status for {target}: {}", shown_summary(summary));
        err.detail = Some(match err.detail {
            Some(detail) if !detail.is_empty() => format!("{detail}\n{note}"),
            _ => note,
        });
    }
    Ok(Some(PushRefused { err, line }))
}

/// The remote a push goes to: the active one (see [`choose_active_remote`]); refused when
/// there is none. Shared by [`RepoWriter::push`] and
/// [`RepoWriter::push_tag`](crate::write::RepoWriter::push_tag).
pub(crate) async fn push_remote(turn: &WriteTurn<'_>, cancel: &CancelToken) -> Result<String> {
    let remotes = remote_names(turn, cancel).await?;
    active_remote(turn, &remotes)?
        .ok_or_else(|| refused("There is no remote to push to. Add a remote first."))
}

/// This repository's copy of branch `target` (a full `refs/heads/` name) of remote
/// `remote`: where the first of the remote's fetch refspecs that maps it keeps it, read
/// in-process; `refs/remotes/<remote>/<branch>` when none does or the remote cannot be
/// read. Both of [`push_plan`]'s arms take it from here.
pub(crate) fn tracking_ref(gix: &gix::Repository, remote: &str, target: &str) -> String {
    fetched_into(gix, remote, target).unwrap_or_else(|| {
        let branch = target.strip_prefix("refs/heads/").unwrap_or(target);
        format!("refs/remotes/{remote}/{branch}")
    })
}

/// Where the first of remote `remote`'s fetch refspecs that maps branch `target` (a full
/// `refs/heads/` name) keeps it, read in-process; `None` when none does (a fetch never
/// writes it) or the remote cannot be read.
fn fetched_into(gix: &gix::Repository, remote: &str, target: &str) -> Option<String> {
    gix.try_find_remote(remote.as_bytes().as_bstr())
        .and_then(|found| found.ok())
        .and_then(|found| {
            let group = gix::refspec::MatchGroup {
                specs: found
                    .refspecs(gix::remote::Direction::Fetch)
                    .iter()
                    .map(|spec| spec.to_ref())
                    .filter(|spec| spec.source().is_some() && spec.destination().is_some())
                    .collect(),
            };
            let item = gix::refspec::match_group::Item {
                full_ref_name: target.as_bytes().as_bstr(),
                target: None,
                object: None,
            };
            let out = group.match_lhs(std::iter::once(item));
            let rhs = out.mappings.into_iter().next()?.rhs?;
            let full = gix::refs::FullName::try_from(rhs.into_owned()).ok()?;
            Some(full.as_bstr().to_string())
        })
}

/// [`RepoWriter::pull`], in its write turn. With `expected`, refused before Git runs
/// unless HEAD is on that branch now (`NAME is no longer the current branch, so it was not
/// pulled. Pull again.`).
async fn pull_in_turn(
    turn: &WriteTurn<'_>,
    expected: Option<&str>,
    mode: PullMode,
    op_id: Option<&str>,
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<OpOutcome> {
    let head = turn.repo().head()?;
    if let Some(expected) = expected
        && !matches!(
            &head,
            HeadState::Branch(on) | HeadState::Unborn(on) if on == expected
        )
    {
        return Err(refused(format!(
            "{expected} is no longer the current branch, so it was not pulled. Pull again."
        )));
    }
    let (branch, unborn) = match head {
        HeadState::Branch(name) => (name, false),
        // A branch with no commits yet (a clone of an empty repository) pulls too.
        HeadState::Unborn(name) => (name, true),
        HeadState::Detached(_) => {
            return Err(refused(
                "HEAD is detached (not on a branch), so there is no upstream to pull \
                     from. Switch to a branch first.",
            ));
        }
    };
    let upstream =
        upstream_in(&turn.repo().gix_for_read()?, &branch).ok_or_else(|| no_upstream(&branch))?;
    ensure_not_stopped(turn).await?;
    let onto = match &upstream {
        Upstream::Remote {
            remote,
            branch: from,
        } => {
            let remotes = remote_names(turn, cancel).await?;
            listed_remote(&remotes, remote).map_err(|_| no_upstream(&branch))?;
            fetch_one(
                turn,
                remote,
                PromptOperation::Pull,
                op_id,
                on_progress,
                cancel,
            )
            .await?;
            let gix = turn.repo().gix_for_read()?;
            // Only a copy the fetch just wrote: one its refspecs do not map may be stale.
            let tracking = fetched_into(&gix, remote, &format!("refs/heads/{from}"));
            let Some(tracking) =
                tracking.filter(|t| gix.try_find_reference(t.as_str()).ok().flatten().is_some())
            else {
                return Err(refused(format!(
                    "{remote} has no branch {from} that this repository fetches, so there is \
                     nothing to pull into {branch}."
                )));
            };
            tracking
        }
        Upstream::Local { branch: from } => {
            let full = format!("refs/heads/{from}");
            let gix = turn.repo().gix_for_read()?;
            if gix
                .try_find_reference(full.as_str())
                .ok()
                .flatten()
                .is_none()
            {
                return Err(refused(format!(
                    "There is no branch {from} to pull into {branch} from."
                )));
            }
            full
        }
    };
    let onto = revision_arg(turn.repo(), &onto)?;
    let args: &[&str] = match (mode, unborn) {
        // Nothing to merge into or replay: the upstream's commit is taken as it is.
        (_, true) | (PullMode::FfOnly, false) => {
            &["merge", "--ff-only", "--no-edit", "--end-of-options"]
        }
        (PullMode::FfIfPossible, false) => &["merge", "--ff", "--no-edit", "--end-of-options"],
        (PullMode::Rebase, false) => &["rebase", "--end-of-options"],
    };
    let mut cmd = GitCmd::new(args.iter().copied());
    cmd.args.push(onto);
    run_may_stop_cancellable(turn, cmd, cancel).await
}

/// Fetches remote `name` (a name [`listed_remote`] accepted): `git fetch --prune --progress
/// -- <name>`, through [`net_plan`], its prompts those of `operation`.
async fn fetch_one(
    turn: &WriteTurn<'_>,
    name: &str,
    operation: PromptOperation,
    op_id: Option<&str>,
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<()> {
    let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
    args.extend(["fetch", "--prune", "--progress", "--", name]);
    let mut cmd = net_plan(
        turn.runner(),
        Some(turn.repo().workdir()),
        NetRun::Fetch,
        NetTarget::Remote(name),
    )
    .await
    .apply(GitCmd::new(args));
    cmd.remote_addresses = remote_addresses(turn, &[name.to_string()])?;
    let (cmd, pacer) = with_progress(cmd, on_progress);
    let result = turn.run_as(cmd, operation, op_id, cancel).await;
    flush(&pacer);
    turn.note_remote_run(op_id, name, false, result.is_ok());
    result.map(|_| ())
}

/// What a fetch of `total` remotes ends with, given the ones that `failed` (name and
/// error, in order): success when none failed; with one remote in all, its own error;
/// otherwise the first failure's kind, a message naming every remote that failed (`Could
/// not fetch fork: <why>.`, or `Could not fetch fork and backup.`), and each one's words
/// in the detail.
///
/// When any remote failed as `SignInFailed`, the error is `SignInFailed` (so its notice
/// offers `Connect…`), with the first such failure's log entry, and its message is the
/// sign-in sentence followed by `Could not fetch <every remote that failed>.`: no words of
/// Git's for the sign-in failure (it has none), the others' words in the detail as before.
fn fetch_outcome(total: usize, failed: Vec<(String, CoreError)>) -> Result<()> {
    let Some((_, first)) = failed.first() else {
        return Ok(());
    };
    if total == 1 {
        return Err(failed.into_iter().next().expect("one failure").1);
    }
    let sign_in = failed
        .iter()
        .find(|(_, e)| e.kind == ErrorKind::SignInFailed)
        .map(|(_, e)| e.log_entry);
    let kind = if sign_in.is_some() {
        ErrorKind::SignInFailed
    } else {
        first.kind
    };
    let log_entry = sign_in.unwrap_or(first.log_entry);
    // A name that could hold a secret is not quoted, as `listed_remote` does.
    let failed: Vec<(String, CoreError)> = failed
        .into_iter()
        .map(|(name, e)| {
            if may_hold_a_secret(&name) {
                ("a remote whose name is not shown".to_string(), e)
            } else {
                (name, e)
            }
        })
        .collect();
    let names: Vec<&str> = failed.iter().map(|(name, _)| name.as_str()).collect();
    let message = match failed.as_slice() {
        _ if kind == ErrorKind::SignInFailed => {
            format!("{SIGN_IN_FAILED} Could not fetch {}.", and_list(&names))
        }
        [(name, e)] => format!("Could not fetch {name}: {}", e.message),
        _ => format!("Could not fetch {}.", and_list(&names)),
    };
    let detail = failed
        .iter()
        .map(|(name, e)| match &e.detail {
            Some(detail) if !detail.is_empty() => format!("{name}: {}\n{detail}", e.message),
            _ => format!("{name}: {}", e.message),
        })
        .collect::<Vec<_>>()
        .join("\n");
    Err(CoreError {
        kind,
        message,
        detail: Some(detail),
        log_entry,
        access: None,
    })
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Refuses `name` unless it is, byte for byte, one of `remotes` (from [`remote_names`], in
/// this turn) and may reach Git ([`is_usable_remote`]); a name that could hold a secret
/// ([`may_hold_a_secret`]) is not quoted.
pub(crate) fn listed_remote(remotes: &[String], name: &str) -> Result<()> {
    if !remotes.iter().any(|r| r == name) {
        return Err(refused(if may_hold_a_secret(name) {
            "There is no remote with that name.".into()
        } else {
            format!("There is no remote named {name:?}.")
        }));
    }
    if !is_usable_remote(name) {
        return Err(unusable_remote(name));
    }
    Ok(())
}

/// The refusal of a configured remote whose name may not reach Git: see
/// [`is_usable_remote`].
fn unusable_remote(name: &str) -> CoreError {
    if name == "." {
        return refused("The remote \".\" cannot be used: Git reads \".\" as this repository.");
    }
    refused(if may_hold_a_secret(name) {
        "That remote cannot be used: its name starts with \"-\".".into()
    } else {
        format!("The remote {name:?} cannot be used: its name starts with \"-\".")
    })
}

/// The refusal of a pull of branch `branch`, which has no valid upstream.
fn no_upstream(branch: &str) -> CoreError {
    refused(format!("{branch} has no upstream. Set one from its menu."))
}

/// The refusal for a local branch `name` whose reference could not be read (a damaged
/// file, a read error): a read failure, not a missing branch or one with no commits.
pub(crate) fn branch_unreadable(name: &str) -> CoreError {
    refused(format!(
        "The branch {name:?} could not be read, so nothing was done. Try again."
    ))
}

/// Local branch `name`, as the interface names it: its full name `refs/heads/<name>` and
/// its commit, read in-process. Refused when that is not a valid reference name or there
/// is no such branch (`There is no such branch now: it may have been renamed or
/// deleted.`, which does not quote what was sent), when the branch's name starts with
/// `-` (Git could read it as an option), and when it is a symbolic reference (Git would
/// push or move the branch it names, which can be the checked-out one). So only a branch that exists reaches Git, by its
/// full name.
pub(crate) fn find_branch(gix: &gix::Repository, name: &str) -> Result<(String, gix::ObjectId)> {
    let gone = || refused("There is no such branch now: it may have been renamed or deleted.");
    let full = format!("refs/heads/{name}");
    if name.is_empty() || gix::refs::FullName::try_from(full.as_str()).is_err() {
        return Err(gone());
    }
    let mut found = gix
        .try_find_reference(full.as_str())
        .map_err(|_| branch_unreadable(name))?
        .ok_or_else(gone)?;
    // A symbolic reference: Git would read and move the branch it names, which can be the
    // one checked out.
    let symbolic = found.target().try_id().is_none();
    let id = found
        .peel_to_id()
        .ok()
        .map(|id| id.detach())
        .ok_or_else(gone)?;
    if name.starts_with('-') {
        return Err(refused(format!(
            "The branch {name:?} cannot be used here: its name starts with \"-\"."
        )));
    }
    if symbolic {
        return Err(refused(format!(
            "The branch {name:?} is a link to another branch (a symbolic reference), so it is \
             not pushed or pulled from here."
        )));
    }
    Ok((full, id))
}

/// `name` as a step keeps it: only the name of a branch that exists now, which holds no
/// password or token; empty otherwise.
pub(crate) fn kept_branch(repo: &Repo, name: &str) -> String {
    let found = repo
        .gix_for_read()
        .is_ok_and(|gix| find_branch(&gix, name).is_ok());
    if found {
        name.to_string()
    } else {
        String::new()
    }
}

/// Where a branch is checked out: see [`checked_out`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckedOut {
    /// In this repository's own worktree (HEAD on it, or a rebase of it in progress).
    Here,
    /// In another worktree of the repository.
    Elsewhere,
}

/// Whether branch `full` (`refs/heads/<name>`) is checked out in a worktree of the
/// repository, as Git itself refuses to move one: some worktree's HEAD is on it, or a
/// rebase there is rebasing it. Read from the worktree list ([`worktrees::holding`]),
/// in-process; a bare main repository's HEAD checks nothing out.
pub(crate) fn checked_out(gix: &gix::Repository, full: &str) -> Option<CheckedOut> {
    let name = full.strip_prefix("refs/heads/")?;
    let holder = worktrees::holding(gix, name)?;
    Some(if holder.info.is_current {
        CheckedOut::Here
    } else {
        CheckedOut::Elsewhere
    })
}

/// Refuses to move branch `name` (`full`) under a worktree: when it is the current
/// branch (with commits or not; it became so `when`, as the pull chose its way before),
/// being rebased here, or checked out in another worktree.
fn not_moved_here(
    turn: &WriteTurn<'_>,
    gix: &gix::Repository,
    name: &str,
    full: &str,
    when: &str,
) -> Result<()> {
    if let HeadState::Branch(current) | HeadState::Unborn(current) = turn.repo().head()?
        && current == name
    {
        return Err(refused(format!(
            "{name} became the current branch {when}. Pull again."
        )));
    }
    match checked_out(gix, full) {
        None => Ok(()),
        Some(CheckedOut::Here) => Err(refused(format!(
            "{name} is being rebased here: finish or abort the rebase first."
        ))),
        Some(CheckedOut::Elsewhere) => Err(refused(format!(
            "{name} is checked out in another worktree, so it is not moved from here. Pull \
             it there."
        ))),
    }
}

/// The commit `rev` names now (`<rev>^{commit}`); `None` when it names none.
async fn commit_id(
    turn: &WriteTurn<'_>,
    rev: &str,
    cancel: &CancelToken,
) -> Result<Option<String>> {
    let spec = format!("{rev}^{{commit}}");
    let mut cmd = GitCmd::new([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        spec.as_str(),
    ]);
    cmd.ok_codes = vec![0, 1];
    let out = turn.run_cancellable(cmd, cancel).await?;
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((out.code == 0 && is_object_id(&id)).then_some(id))
}

/// Whether commit `ancestor` is reachable from commit `of` (both full ids), from `git
/// merge-base --is-ancestor`.
async fn is_ancestor(
    turn: &WriteTurn<'_>,
    ancestor: &str,
    of: &str,
    cancel: &CancelToken,
) -> Result<bool> {
    let mut cmd = GitCmd::new(["merge-base", "--is-ancestor", ancestor, of]);
    cmd.ok_codes = vec![0, 1];
    let out = turn.run_cancellable(cmd, cancel).await?;
    Ok(out.code == 0)
}

/// Why Git did not update the one ref a push sent, from its `--porcelain` status line.
#[derive(Debug, PartialEq, Eq)]
enum PushStatus {
    /// `[rejected] (non-fast-forward)` or `[rejected] (fetch first)`: the remote branch
    /// has commits the pushed one does not.
    Behind,
    /// `[rejected] (stale info)`: a lease that no longer holds.
    StaleLease,
}

/// The most characters of a status line's summary shown in an error's detail.
const MAX_SUMMARY_CHARS: usize = 300;

/// The flag and summary of the status line for pushing `source` to `target`, read from
/// `git push --porcelain`'s standard output (`<flag>\t<source>:<target>\t<summary>`),
/// when there is **exactly one** such line; `None` when there is none or more than one.
///
/// Standard output is never cut by the runner, and the remote side cannot write to it:
/// over SSH the transport's output is the protocol stream, and the server's messages
/// reach standard error, which is never read here. Two things can still add a line that
/// looks like a status line: the reason the server gives in `[remote rejected]
/// (<reason>)`, which may hold a line break (so a forged line comes after Git's), and a
/// line break in the remote's URL, which Git prints as `To <url>` (so a forged line
/// comes before Git's). Either way there are then two lines for the pair, and nothing is
/// decided from them.
fn status_line(stdout: &[u8], source: &str, target: &str) -> Option<(String, String)> {
    let text = String::from_utf8_lossy(stdout);
    let prefix = format!("{source}:{target}\t");
    let mut found = text.split('\n').filter_map(|line| {
        let (flag, rest) = line.split_once('\t')?;
        let summary = rest.strip_prefix(&prefix)?;
        Some((flag.to_string(), summary.to_string()))
    });
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

/// Shown when GitHub refused a push because it changes a workflow file and the sign-in
/// that answered it lacks the `workflow` permission ([`lacks_workflow_scope`]).
pub const NO_WORKFLOW_SCOPE: &str = "GitHub refused the push: it changes a workflow file under \
     .github/workflows, and the sign-in used lacks the workflow permission. If you are \
     connected to GitHub in GitPerseus, connect again in the GitHub section of Settings, then \
     push again.";

/// Whether a ref's status line (its flag and summary, from [`status_line`]) is GitHub's
/// refusal of a push that creates or changes a file under `.github/workflows` from a
/// token without the `workflow` scope: `!` and `[remote rejected] (<reason>)`, the reason
/// ending with ``without `workflow` scope``. GitHub words it so for an OAuth App's token
/// and a personal access token alike. The reason is the server's text: it only decides
/// this.
pub(crate) fn lacks_workflow_scope(flag: &str, summary: &str) -> bool {
    flag == "!"
        && summary
            .strip_prefix("[remote rejected] (")
            .and_then(|rest| rest.strip_suffix(')'))
            .is_some_and(|reason| reason.ends_with("without `workflow` scope"))
}

/// Why Git did not update the ref, from its status line's flag and summary: only Git's
/// own non-fast-forward family counts; anything else (`[remote rejected] (…)`, whose
/// reason comes from the server, included) is `None`.
fn classify(flag: &str, summary: &str) -> Option<PushStatus> {
    match (flag, summary) {
        ("!", "[rejected] (non-fast-forward)" | "[rejected] (fetch first)") => {
            Some(PushStatus::Behind)
        }
        ("!", "[rejected] (stale info)") => Some(PushStatus::StaleLease),
        _ => None,
    }
}

/// `summary` as an error's detail shows it: it may hold the server's text, so control and
/// format characters are dropped and it is cut at [`MAX_SUMMARY_CHARS`] characters.
pub(crate) fn shown_summary(summary: &str) -> String {
    let clean: String = summary
        .chars()
        .filter(|c| !c.is_control() && !crate::write::clone_url::is_format_char(*c))
        .collect();
    match clean.char_indices().nth(MAX_SUMMARY_CHARS) {
        Some((cut, _)) => format!("{}…", &clean[..cut]),
        None => clean,
    }
}

/// Test helper: the decision for pushing `source` to `target`.
#[cfg(test)]
fn push_status(stdout: &[u8], source: &str, target: &str) -> Option<PushStatus> {
    status_line(stdout, source, target).and_then(|(flag, summary)| classify(&flag, &summary))
}

/// A full commit id in hex: 40 (SHA-1) or 64 (SHA-256) lower-case hex digits.
pub(crate) fn is_object_id(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The names of the configured remotes, from `git remote`.
pub(crate) async fn remote_names(
    turn: &WriteTurn<'_>,
    cancel: &CancelToken,
) -> Result<Vec<String>> {
    let out = turn
        .run_cancellable(GitCmd::new(["remote"]), cancel)
        .await?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// The notice of a push that succeeded but whose upstream could not be written after it
/// ([`RepoWriter::push`]): `Pushed BRANCH to REMOTE, but could not make it the upstream.`
/// (`that remote` for a name that may hold a secret, as the fetch's sentences say), the
/// failure's own sentence and detail as its detail, its kind and log entry kept.
pub fn upstream_not_set(branch: &str, remote: &str, e: CoreError) -> CoreError {
    let remote = if may_hold_a_secret(remote) {
        "that remote"
    } else {
        remote
    };
    CoreError {
        kind: e.kind,
        message: format!("Pushed {branch} to {remote}, but could not make it the upstream."),
        detail: Some(match e.detail {
            Some(detail) => format!("{}\n{detail}", e.message),
            None => e.message,
        }),
        log_entry: e.log_entry,
        access: None,
    }
}

/// Every address the remotes `names` fetch from and push to, `url.<base>.insteadOf` and
/// `pushInsteadOf` applied, read in-process; for choosing whether a command gets the app's
/// own SSH key (see [`GitCmd::remote_addresses`]). Never shown or logged.
pub(crate) fn remote_addresses(turn: &WriteTurn<'_>, names: &[String]) -> Result<Vec<String>> {
    let gix = turn.repo().gix_for_read()?;
    let mut out = Vec::new();
    for name in names {
        let Ok(remote) = gix.find_remote(name.as_bytes().as_bstr()) else {
            continue;
        };
        for direction in [gix::remote::Direction::Fetch, gix::remote::Direction::Push] {
            out.extend(remote.urls(direction).map(|u| u.to_bstring().to_string()));
        }
    }
    Ok(out)
}

/// Paces the progress updates of one command; shared with its stderr callback.
type Pacer<F> = Arc<Mutex<Throttle<F>>>;

/// `cmd` with its standard error read as progress, delivered to `on_progress` through a
/// [`Throttle`]. Call [`flush`] on the result once the command has ended.
fn with_progress<F: Fn(Progress) + Send + 'static>(
    mut cmd: GitCmd,
    on_progress: F,
) -> (GitCmd, Pacer<F>) {
    let pacer = Arc::new(Mutex::new(Throttle::trailing(on_progress)));
    let feed = pacer.clone();
    cmd.on_stderr_line = Some(Box::new(move |line: &str| {
        if let Some(update) = parse_line(line) {
            feed.lock().unwrap_or_else(|e| e.into_inner()).push(update);
        }
    }));
    (cmd, pacer)
}

/// Delivers the last progress update held back.
fn flush<F: Fn(Progress)>(pacer: &Mutex<Throttle<F>>) {
    pacer.lock().unwrap_or_else(|e| e.into_inner()).flush();
}

/// What [`prepare_destination`] found, so a failed clone removes only its own work.
#[derive(Clone, Copy)]
enum Made {
    /// The folder did not exist; this call created it.
    Folder,
    /// The folder existed and was empty; only its contents are this call's.
    Contents,
}

/// Checks `dest` and creates it when missing.
fn prepare_destination(dest: &Path) -> Result<Made> {
    let io = |message: String, e: std::io::Error| CoreError {
        kind: ErrorKind::Io,
        message,
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    };
    match std::fs::symlink_metadata(dest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Fails when the parent is missing, or when something appeared meanwhile.
            std::fs::create_dir(dest).map_err(|e| match e.kind() {
                std::io::ErrorKind::AlreadyExists => already_there(dest),
                _ => io(
                    format!("Could not create the folder {}.", dest.display()),
                    e,
                ),
            })?;
            Ok(Made::Folder)
        }
        Err(e) => Err(io(format!("Could not read {}.", dest.display()), e)),
        Ok(meta) if meta.file_type().is_symlink() => Err(refused(format!(
            "{} is a link to another place. Choose a folder that does not exist yet, or an \
             empty folder.",
            dest.display()
        ))),
        Ok(meta) if !meta.is_dir() => Err(refused(format!(
            "{} exists and is not a folder.",
            dest.display()
        ))),
        Ok(_) => {
            let mut entries = std::fs::read_dir(dest)
                .map_err(|e| io(format!("Could not read the folder {}.", dest.display()), e))?;
            if entries.next().is_some() {
                return Err(not_free(dest));
            }
            Ok(Made::Contents)
        }
    }
}

/// The refusal for a destination that is taken.
fn not_free(dest: &Path) -> CoreError {
    refused(format!(
        "The folder {} is not empty. Choose a folder that does not exist yet, or an empty \
         folder.",
        dest.display()
    ))
}

/// The refusal for a destination that could not be made because something is there that
/// the look before did not find: made meanwhile, or a name the volume takes as the same
/// one (differing only in letter case or accents). Whether it is empty is not known, so
/// it does not say "not empty".
fn already_there(dest: &Path) -> CoreError {
    refused(format!(
        "{} cannot be made: something with that name, or a name that differs only in letter \
         case or accents, is already there. Choose another folder.",
        dest.display()
    ))
}

/// Removes what a failed clone into `dest` left, as recorded by `made`. Does nothing
/// when `dest` is no longer a real folder (replaced by a link, for example).
fn remove_created(dest: &Path, made: Made) -> std::io::Result<()> {
    match std::fs::symlink_metadata(dest) {
        Ok(meta) if meta.is_dir() => {}
        _ => return Ok(()),
    }
    match made {
        // `remove_dir_all` removes links it meets; it never follows them.
        Made::Folder => std::fs::remove_dir_all(dest),
        Made::Contents => {
            for entry in std::fs::read_dir(dest)? {
                let entry = entry?;
                // The entry's own type: a link to a folder is a link, removed as a file.
                if entry.file_type()?.is_dir() {
                    std::fs::remove_dir_all(entry.path())?;
                } else {
                    std::fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::oplog::OpLog;

    /// A folder that could not be made because something the look did not find
    /// is there is not said to be "not empty".
    #[test]
    fn a_destination_found_taken_at_creation_is_not_said_to_be_not_empty() {
        let said = already_there(Path::new("/x/Repo")).message;
        assert!(!said.contains("not empty"), "{said}");
        assert_eq!(
            said,
            "/x/Repo cannot be made: something with that name, or a name that differs only \
             in letter case or accents, is already there. Choose another folder."
        );
    }
    use crate::write::EnvSource;

    /// `git args` in `dir` with no user or system config.
    fn git(dir: &Path, args: &[&str]) {
        let out = crate::test_env::git(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}");
    }

    /// A runner with no user or system config, `home` its children's home.
    fn runner(home: &Path) -> GitRunner {
        let env = crate::test_env::git_env(home);
        let oplog = Arc::new(OpLog::new(|_| {}));
        GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            oplog,
            None,
            None,
        )
    }

    /// Runs `future` on a runtime of its own.
    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    /// A repository with one commit in `base/source`; its `file://` address.
    fn source(base: &Path) -> String {
        let src = base.join("source");
        std::fs::create_dir(&src).unwrap();
        git(&src, &["init", "-q", "-b", "main"]);
        std::fs::write(src.join("a.txt"), "a\n").unwrap();
        git(&src, &["add", "a.txt"]);
        git(
            &src,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "-m",
                "a",
            ],
        );
        // On Windows `file:///C:/…`, the form a drive's path takes in one.
        if cfg!(windows) {
            format!("file:///{}", src.display().to_string().replace('\\', "/"))
        } else {
            format!("file://{}", src.display())
        }
    }

    /// Only the first porcelain line for exactly the pushed pair decides; text a server
    /// put into a `[remote rejected]` reason cannot add a line that counts.
    #[test]
    fn push_status_reads_only_the_first_line_for_the_pushed_ref() {
        let status = |out: &str| push_status(out.as_bytes(), "refs/heads/main", "refs/heads/main");
        let to = "To /srv/r.git\n";
        assert_eq!(
            status(&format!(
                "{to}!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)\nDone\n"
            )),
            Some(PushStatus::Behind)
        );
        assert_eq!(
            status(&format!(
                "{to}!\trefs/heads/main:refs/heads/main\t[rejected] (non-fast-forward)\nDone\n"
            )),
            Some(PushStatus::Behind)
        );
        assert_eq!(
            status(&format!(
                "{to}!\trefs/heads/main:refs/heads/main\t[rejected] (stale info)\nDone\n"
            )),
            Some(PushStatus::StaleLease)
        );
        // A reason holding a line break and a forged line after it.
        let forged = format!(
            "{to}!\trefs/heads/main:refs/heads/main\t[remote rejected] (no\n\
             !\trefs/heads/main:refs/heads/main\t[rejected] (non-fast-forward))\nDone\n"
        );
        assert_eq!(status(&forged), None);
        // Another ref, another flag, extra text, or nothing: not a rejection.
        for out in [
            "!\trefs/heads/other:refs/heads/main\t[rejected] (non-fast-forward)\n",
            "!\trefs/heads/main:refs/heads/other\t[rejected] (non-fast-forward)\n",
            " \trefs/heads/main:refs/heads/main\t[rejected] (non-fast-forward)\n",
            "!\trefs/heads/main:refs/heads/main\t[rejected] (non-fast-forward) x\n",
            "!\trefs/heads/main:refs/heads/main\t\u{1b}[31m[rejected]\u{1b}[m (fetch first)\n",
            "! [rejected]        main -> main (non-fast-forward)\n",
            "",
        ] {
            assert_eq!(status(out), None, "{out:?}");
        }
    }

    /// Exactly one line for the pushed pair decides: a forged line before Git's own (from
    /// a line break in the remote's URL, printed as `To <url>`) or two identical lines
    /// decide nothing.
    #[test]
    fn push_status_needs_exactly_one_line_for_the_pushed_ref() {
        let status = |out: &str| push_status(out.as_bytes(), "refs/heads/main", "refs/heads/main");
        let forged_before = "To /srv/x\n!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)\n\
                             !\trefs/heads/main:refs/heads/main\t[remote rejected] (pre-receive hook declined)\n\
                             Done\n";
        assert_eq!(status(forged_before), None);
        let twice = "To /srv/r.git\n!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)\n\
                     !\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)\nDone\n";
        assert_eq!(status(twice), None);
        // Lines for other refs do not count against the one.
        let other = "To /srv/r.git\n!\trefs/heads/x:refs/heads/x\t[rejected] (fetch first)\n\
                     !\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)\nDone\n";
        assert_eq!(status(other), Some(PushStatus::Behind));
    }

    /// A summary shown in a detail loses control and format characters and is bounded.
    #[test]
    fn a_shown_summary_is_plain_and_bounded() {
        assert_eq!(
            shown_summary("[remote rejected] (no\u{1b}[31m \u{202e}way)"),
            "[remote rejected] (no[31m way)"
        );
        let long = "x".repeat(MAX_SUMMARY_CHARS + 50);
        let shown = shown_summary(&long);
        assert_eq!(shown.chars().count(), MAX_SUMMARY_CHARS + 1);
        assert!(shown.ends_with('…'));
    }

    /// GitHub's refusal for a token without the `workflow` scope is recognised from the
    /// one status line for the pushed pair, by the end of its reason only.
    #[test]
    fn a_push_refused_for_the_workflow_scope_is_recognised() {
        let lacks = |out: &str| {
            status_line(out.as_bytes(), "refs/heads/f", "refs/heads/f")
                .is_some_and(|(flag, summary)| lacks_workflow_scope(&flag, &summary))
        };
        let line = |reason: &str| {
            format!(
                "To https://github.com/o/r\n!\trefs/heads/f:refs/heads/f\t[remote rejected] ({reason})\nDone\n"
            )
        };
        let oauth = "refusing to allow an OAuth App to create or update workflow \
                     `.github/workflows/ci.yml` without `workflow` scope";
        let token = "refusing to allow a Personal Access Token to create or update workflow \
                     `.github/workflows/release.yml` without `workflow` scope";
        assert!(lacks(&line(oauth)));
        assert!(lacks(&line(token)));
        // The words in the middle of another reason, or another kind of refusal.
        assert!(!lacks(&line(&format!("{oauth}; also something else"))));
        assert!(!lacks(&line("pre-receive hook declined")));
        assert!(!lacks(&format!(
            "!\trefs/heads/f:refs/heads/f\t[rejected] ({oauth})\n"
        )));
        assert!(!lacks(&format!(
            " \trefs/heads/f:refs/heads/f\t[remote rejected] ({oauth})\n"
        )));
        // Another pair's line does not count.
        assert!(!lacks(&format!(
            "!\trefs/heads/g:refs/heads/g\t[remote rejected] ({oauth})\n"
        )));
        // Two lines for the pair (one forged) decide nothing.
        let twice = format!(
            "!\trefs/heads/f:refs/heads/f\t[remote rejected] (x\n\
             !\trefs/heads/f:refs/heads/f\t[remote rejected] ({oauth})\n"
        );
        assert!(!lacks(&twice));
        // None of the reason is in the message.
        assert!(!NO_WORKFLOW_SCOPE.contains("ci.yml"));
    }

    /// Names a case-insensitive APFS volume reads as one folder get one name key.
    #[test]
    fn the_name_key_folds_case_beyond_lower_case() {
        let key = |name: &str| claim_key(&Path::new("/p").join(name));
        for (a, b) in [
            ("stra\u{df}e", "strasse"),
            ("\u{3c2}", "\u{3c3}"),
            ("\u{b5}", "\u{3bc}"),
            ("\u{17f}", "s"),
            ("\u{3d0}", "\u{3b2}"),
            ("\u{3d1}", "\u{3b8}"),
            ("\u{fb00}", "ff"),
            ("\u{345}", "\u{3b9}"),
            ("\u{1e9b}", "\u{1e61}"),
            ("Repo", "repo"),
            ("caf\u{e9}", "cafe\u{301}"),
        ] {
            assert_eq!(key(a), key(b), "{a:?} and {b:?}");
        }
        assert_ne!(key("repo"), key("repos"));
    }

    /// The identity claim on its own (no name claim): a clone issued, through another
    /// spelling of the same folder, while the first holds it and before its Git starts,
    /// finds the folder empty and is refused; it removes nothing and the first finishes.
    #[test]
    fn the_identity_claim_alone_lets_one_of_two_clones_into_one_folder_proceed() {
        let dir = tempfile::tempdir().unwrap();
        let base = crate::platform::canonical(dir.path()).unwrap();
        let url = source(&base);
        std::fs::create_dir(base.join("sub")).unwrap();
        let dest = base.join("repo");
        let other = base.join("sub/../repo");
        let runner = runner(&base);
        let second = std::cell::RefCell::new(None);

        let first = run(clone_claiming(
            &runner,
            &url,
            &dest,
            ClaimName::No,
            None,
            |_| {
                // The first holds its claims and has made the folder; Git has not run.
                let result = std::thread::scope(|s| {
                    s.spawn(|| {
                        run(clone_claiming(
                            &runner,
                            &url,
                            &other,
                            ClaimName::No,
                            None,
                            |_| panic!("the second clone must not start"),
                            |_| {},
                            &CancelToken::new(),
                        ))
                    })
                    .join()
                    .unwrap()
                });
                assert!(dest.is_dir(), "the refused clone removed nothing");
                assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 0);
                *second.borrow_mut() = Some(result);
            },
            |_| {},
            &CancelToken::new(),
        ));

        let first = first.unwrap();
        assert!(first.workdir().join("a.txt").exists());
        let err = second.into_inner().unwrap().unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
        assert!(err.message.contains("already running"), "{err:?}");
    }

    /// A folder replaced by something else between its preparation and the identity claim
    /// gives no identity: the clone is refused and removes nothing.
    #[test]
    fn a_folder_replaced_after_preparation_is_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let base = crate::platform::canonical(dir.path()).unwrap();
        let dest = base.join("repo");
        let mut claim = claim_destination(&dest, ClaimName::Yes).unwrap();
        assert!(matches!(prepare_destination(&dest).unwrap(), Made::Folder));
        std::fs::remove_dir(&dest).unwrap();
        std::fs::write(&dest, "someone else's file\n").unwrap();

        let err = claim.claim_identity().unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
        assert!(err.message.contains("Choose another folder"), "{err:?}");
        drop(claim);
        assert_eq!(std::fs::read(&dest).unwrap(), b"someone else's file\n");
    }

    /// The other order: A creates the folder, B finds it empty and claims its identity
    /// first, so A is refused, and A's folder stays (B now owns it).
    #[test]
    fn a_clone_refused_at_the_identity_claim_keeps_the_folder_it_created() {
        let dir = tempfile::tempdir().unwrap();
        let base = crate::platform::canonical(dir.path()).unwrap();
        std::fs::create_dir(base.join("sub")).unwrap();
        let dest = base.join("repo");

        let mut a = claim_destination(&dest, ClaimName::No).unwrap();
        assert!(matches!(prepare_destination(&dest).unwrap(), Made::Folder));
        let mut b = claim_destination(&base.join("sub/../repo"), ClaimName::No).unwrap();
        assert!(matches!(
            prepare_destination(&b.dest).unwrap(),
            Made::Contents
        ));
        b.claim_identity().unwrap();

        let err = a.claim_identity().unwrap_err();
        assert!(err.message.contains("already running"), "{err:?}");
        drop(a);
        assert!(dest.is_dir());

        // Free again once B's claim is released.
        drop(b);
        let mut again = claim_destination(&dest, ClaimName::No).unwrap();
        again.claim_identity().unwrap();
    }
}

//! The two writes of the pull request panel: fetching what a checkout needs (the home
//! remote's branches, or a fork's head as `pr/N`), and the step that records a merge made
//! on GitHub.
//!
//! A fetch is a run that talks to a server: built through `net_plan`, one remote per run,
//! the remote a name `git remote` lists, after `--`. The branch `pr/N` and the refspec are
//! built from the number only. The merge's record names the number and the base only.

use std::sync::{Arc, Mutex};

use crate::prompt::PromptOperation;
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::checked_out_in;
use crate::write::history_ops::refused;
use crate::write::net::{NetRun, NetTarget, net_plan};
use crate::write::progress::{Progress, Throttle, parse_line};
use crate::write::remote_ops::{
    NO_PROGRAM_TRANSPORTS, kept_remote, listed_remote, may_hold_a_secret, remote_addresses,
    remote_names,
};
use crate::write::worktree_ops::checked_out_elsewhere;
use crate::write::{CancelToken, GitCmd, RepoWriter};
use crate::{CoreError, HeadState, Result};

/// The largest pull request number: nine digits.
const MAX_NUMBER: u32 = 999_999_999;

/// What [`RepoWriter::pr_fetch`] fetches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrFetch {
    /// The remote's branches: `git fetch --prune -- REMOTE`.
    Remote,
    /// Pull request `N`'s head into the local branch `pr/N`.
    Head(u32),
}

/// The local branch a fork's head is checked out as: `pr/N`.
pub fn pr_branch(number: u32) -> String {
    format!("pr/{number}")
}

/// The refusal of a pull request's checkout whose branch `head` on `remote` is still not
/// there after a fetch. A remote name that could hold a secret ([`may_hold_a_secret`]) is
/// not quoted.
pub fn not_fetched(remote: &str, head: &str) -> String {
    if may_hold_a_secret(remote) {
        format!(
            "The branch {head} of this pull request is not fetched. Fetch its remote, then try \
             again."
        )
    } else {
        format!("{remote}/{head} is not fetched. Fetch {remote}, then try again.")
    }
}

impl RepoWriter {
    /// Fetches from `remote` (a name `git remote` lists) what a pull request's checkout
    /// needs: its branches (`fetch --prune --progress -- REMOTE`, as the toolbar's Fetch),
    /// or pull request `N`'s head (`fetch --progress -- REMOTE
    /// refs/pull/N/head:refs/heads/pr/N`, never forced). The head is refused before Git
    /// runs when `pr/N` is checked out here or in another worktree, which Git would refuse
    /// to fetch into.
    pub async fn pr_fetch(
        &self,
        op_id: Option<&str>,
        remote: &str,
        what: PrFetch,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let args = match what {
            PrFetch::Remote => StepArgs::Remote {
                name: kept_remote(remote),
            },
            PrFetch::Head(number) => StepArgs::PullHead { number },
        };
        let spec = StepSpec {
            kind: StepKind::Fetch,
            args,
        };
        self.step_cancellable(spec, cancel, async |turn| {
            let remotes = remote_names(turn, cancel).await?;
            listed_remote(&remotes, remote)?;
            let refspec;
            let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
            match what {
                PrFetch::Remote => {
                    args.extend(["fetch", "--prune", "--progress", "--", remote]);
                }
                PrFetch::Head(number) => {
                    if !(1..=MAX_NUMBER).contains(&number) {
                        return Err(refused("This is not a pull request's number."));
                    }
                    let branch = pr_branch(number);
                    let repo = turn.repo();
                    let here = crate::repo::head_state(&repo.gix_for_read()?)?;
                    if matches!(&here, HeadState::Branch(b) if *b == branch) {
                        return Err(refused(format!(
                            "{branch} is checked out. Switch to another branch, then check out #{number} again."
                        )));
                    }
                    if let Some((path, _)) = checked_out_elsewhere(repo, &branch)? {
                        return Err(refused(checked_out_in(&branch, &path)));
                    }
                    refspec = format!("refs/pull/{number}/head:refs/heads/{branch}");
                    args.extend(["fetch", "--progress", "--", remote, refspec.as_str()]);
                }
            }
            let mut cmd = net_plan(
                turn.runner(),
                Some(turn.repo().workdir()),
                NetRun::Fetch,
                NetTarget::Remote(remote),
            )
            .await
            .apply(GitCmd::new(args));
            cmd.remote_addresses = remote_addresses(turn, &[remote.to_string()])?;
            let pacer = Arc::new(Mutex::new(Throttle::trailing(on_progress)));
            let feed = pacer.clone();
            cmd.on_stderr_line = Some(Box::new(move |line: &str| {
                if let Some(update) = parse_line(line) {
                    feed.lock().unwrap_or_else(|e| e.into_inner()).push(update);
                }
            }));
            let result = turn
                .run_as(cmd, PromptOperation::Fetch, op_id, cancel)
                .await;
            pacer.lock().unwrap_or_else(|e| e.into_inner()).flush();
            result.map(|_| ())
        })
        .await
    }

    /// Records, as a step that cannot be undone, a merge of pull request `number` into
    /// `base` (when the list kept it) that was asked of GitHub outside this repository's
    /// turn; `outcome` is how it ended, and is returned. Nothing local changes. The log's
    /// line names the number and the base only.
    pub async fn pr_merge_record(
        &self,
        number: u32,
        base: Option<&str>,
        outcome: std::result::Result<(), CoreError>,
    ) -> Result<()> {
        let base = base.unwrap_or("");
        let spec = StepSpec {
            kind: StepKind::PullRequestMerge,
            args: StepArgs::PullMerge {
                number,
                base: base.into(),
            },
        };
        let words = if base.is_empty() {
            format!("Merge #{number} on GitHub")
        } else {
            format!("Merge #{number} into {base} on GitHub")
        };
        self.step(spec, async |turn| match outcome {
            Ok(()) => {
                turn.log_line(&words, Some(0), "", false).await;
                Ok(())
            }
            Err(error) => {
                turn.log_line(&words, None, &error.message, false).await;
                Err(error)
            }
        })
        .await
    }
}

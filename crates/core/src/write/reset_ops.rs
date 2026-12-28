//! Resetting the current branch to a commit after the person chose what happens to the
//! work it would lose: kept on a new branch (the uncommitted changes stashed), stashed, or
//! discarded. One write turn holds every check and every part, so nothing runs in
//! between; each part is a step of its own, filed as the write of its kind files it, so
//! Cmd+Z walks them back one at a time: the reset, then the stash, then the branch.
//!
//! Everything sent is untrusted: the commit is checked as a full id of a commit, the new
//! branch's name as `branch_create` checks one, and every refusal is a fixed sentence that
//! repeats nothing that was sent.

use serde::{Deserialize, Serialize};

use crate::read::commits::parse_oid;
use crate::repo::is_branch_name;
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::{check_new_branch_name, has_ref};
use crate::write::history_ops::{
    ResetMode, commit_id, read_status, refuse_folder_where_a_tracked_file_was, refused,
    reset_in_turn, stopped,
};
use crate::write::stash_ops::{stash_in_turn, stash_spec};
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Result};

/// What happens to the work a reset would lose.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum ResetPlan {
    /// The branch's commits are kept on a new branch `name`, made where the branch is now
    /// and not switched to; uncommitted changes go to a stash; then the hard reset.
    Keep {
        /// The new branch's name.
        name: String,
    },
    /// Uncommitted changes, untracked files included, go to a stash; then the hard reset.
    Stash,
    /// The hard reset alone: uncommitted changes are discarded.
    Discard,
}

/// The refusal of a commit id that is not 40 lowercase hexadecimal digits.
pub const NOT_AN_ID: &str = "That is not a full commit id.";
/// The refusal of a commit id that names no commit in the repository.
pub const NOT_A_COMMIT: &str = "That commit is not in this repository.";
/// The refusal of a new branch name Git does not accept.
pub const BAD_NAME: &str = "That is not a valid branch name.";
/// The refusal of a new branch name a branch already has.
pub const NAME_TAKEN: &str = "A branch with that name already exists.";
/// The refusal while HEAD is detached.
pub const NOT_ON_BRANCH: &str = "HEAD is not on a branch. Switch to a branch to reset it.";
/// The refusal on a branch with no commit yet.
pub const NO_COMMIT_YET: &str = "There is no commit on the current branch yet.";

/// The parts done before one failed.
#[derive(Clone, Copy)]
struct Done {
    /// The new branch was made.
    branch: bool,
    /// The uncommitted changes are in the newest stash entry.
    stash: bool,
}

impl Done {
    /// What was done, and that the rest did not happen, in the app's words.
    fn sentence(self, stash_failed: bool) -> &'static str {
        match (self.branch, self.stash, stash_failed) {
            (true, _, true) => {
                "The new branch was created; your changes were not stashed and the reset did \
                 not happen."
            }
            (true, true, false) => {
                "The new branch was created and your changes are in the newest stash; the \
                 reset did not happen."
            }
            (true, false, false) => "The new branch was created; the reset did not happen.",
            (false, true, _) => "Your changes are in the newest stash; the reset did not happen.",
            (false, false, _) => "Your changes were not stashed and the reset did not happen.",
        }
    }
}

/// `e`, the failure of a part after `done`, said in fixed sentences: its own words move to
/// the detail, and its log entry is kept.
fn after_parts(done: Done, stash_failed: bool, e: CoreError) -> CoreError {
    let detail = match e.detail {
        Some(detail) => format!("{}\n{detail}", e.message),
        None => e.message,
    };
    CoreError {
        kind: e.kind,
        message: done.sentence(stash_failed).into(),
        detail: Some(detail),
        log_entry: e.log_entry,
        access: None,
    }
}

/// What the checks before the first part found.
struct Checked {
    /// The current branch's name.
    branch: String,
    /// Its commit now.
    tip: String,
    /// There are uncommitted changes (staged, unstaged or untracked).
    dirty: bool,
}

impl RepoWriter {
    /// Resets the current branch hard to commit `oid` (a full id) after doing with the
    /// work it would lose what `plan` says. In one write turn: the checks, each refused
    /// in a fixed sentence before the first part, so a refusal changes nothing and files
    /// no step (HEAD on a branch with a commit; no operation stopped; `oid` a commit; for
    /// `Keep`, a name Git accepts for a new branch and no branch has; for `Keep` and
    /// `Stash`, no tracked file that became a folder holding files). Then the parts, each
    /// a step: for `Keep`, `git branch --end-of-options <name> <tip>`; for `Keep` and
    /// `Stash`, only when there are uncommitted changes, `git stash push
    /// --include-untracked --message=Before resetting BRANCH to SHORTID --`; then `git
    /// reset --hard`. `Discard` is [`RepoWriter::reset`]'s hard reset, with its checks,
    /// copies and step. A part that fails stops the rest; its error says what was done.
    pub async fn reset_to(&self, oid: &str, plan: &ResetPlan) -> Result<()> {
        let target = parse_oid(oid).map_err(|_| CoreError::new(ErrorKind::Internal, NOT_AN_ID))?;
        if let ResetPlan::Keep { name } = plan
            && !is_branch_name(name)
        {
            return Err(refused(BAD_NAME));
        }
        let target = target.to_string();
        let turn = self.turn().await?;
        let mut tell = false;
        // Each part a step in this one turn (`run_step_in`): nothing runs in between.
        let result = async {
            let checked = check(&turn, &target, plan).await?;
            let mut done = Done {
                branch: false,
                stash: false,
            };
            if let ResetPlan::Keep { name } = plan {
                let spec = StepSpec {
                    kind: StepKind::BranchCreate,
                    args: StepArgs::Create {
                        name: name.clone(),
                        start: checked.tip.clone(),
                        checkout: false,
                    },
                };
                let tip = checked.tip.as_str();
                let (made, changed) = self
                    .run_step_in(spec, &turn, async |turn| {
                        turn.run(GitCmd::new([
                            "branch",
                            "--end-of-options",
                            name.as_str(),
                            tip,
                        ]))
                        .await
                        .map(|_| ())
                    })
                    .await;
                tell |= changed;
                made?;
                done.branch = true;
            }
            if checked.dirty && !matches!(plan, ResetPlan::Discard) {
                let message = format!("Before resetting {} to {}", checked.branch, &target[..7]);
                let (stashed, changed) = self
                    .run_step_in(stash_spec(Some(&message)), &turn, async |turn| {
                        stash_in_turn(turn, Some(&message)).await
                    })
                    .await;
                tell |= changed;
                if let Err(e) = stashed {
                    return Err(after_parts(done, true, e));
                }
                done.stash = true;
            }
            let reset = StepSpec {
                kind: StepKind::ResetHard,
                args: StepArgs::Reset {
                    oid: target.clone(),
                },
            };
            let (reset_done, changed) = self
                .run_step_in(reset, &turn, async |turn| {
                    reset_in_turn(turn, &target, ResetMode::Hard).await
                })
                .await;
            tell |= changed;
            match reset_done {
                Err(e) if done.branch || done.stash => Err(after_parts(done, false, e)),
                other => other,
            }
        }
        .await;
        drop(turn);
        if tell || self.steps.take_pending() {
            self.steps.notify();
        }
        result
    }
}

/// Every refusal of [`RepoWriter::reset_to`] that can be known before its first part, in
/// `turn`, against a fresh look.
async fn check(turn: &WriteTurn<'_>, target: &str, plan: &ResetPlan) -> Result<Checked> {
    let repo = turn.repo();
    let branch = match repo.head()? {
        HeadState::Branch(branch) => branch,
        HeadState::Unborn(_) => return Err(refused(NO_COMMIT_YET)),
        _ => return Err(refused(NOT_ON_BRANCH)),
    };
    let tip = repo
        .gix_for_read()?
        .find_reference(format!("refs/heads/{branch}").as_str())
        .ok()
        .and_then(|mut r| r.peel_to_id().ok().map(|id| id.detach()))
        .ok_or_else(|| refused(NO_COMMIT_YET))?;
    let status = read_status(turn).await?;
    if let Some(message) = stopped(&status) {
        return Err(refused(message));
    }
    commit_id(repo, target).map_err(|_| refused(NOT_A_COMMIT))?;
    if let ResetPlan::Keep { name } = plan {
        match check_new_branch_name(turn, name).await {
            Ok(()) => {}
            // Git's answer about the name: refused, in words that do not repeat it.
            Err(e) if e.kind == ErrorKind::GitFailed && e.log_entry.is_none() => {
                return Err(refused(BAD_NAME));
            }
            Err(e) => return Err(e),
        }
        if has_ref(repo, &format!("refs/heads/{name}")) {
            return Err(refused(NAME_TAKEN));
        }
    }
    // The discard's own reset makes this check inside its step, as a hard reset does.
    if !matches!(plan, ResetPlan::Discard) {
        refuse_folder_where_a_tracked_file_was(turn).await?;
    }
    let dirty = !status.staged.is_empty() || !status.unstaged.is_empty();
    Ok(Checked {
        branch,
        tip: tip.to_string(),
        dirty,
    })
}

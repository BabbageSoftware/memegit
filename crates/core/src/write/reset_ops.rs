//! Resetting the current branch to a commit after the person chose what happens to the
//! work it would lose: kept on a new branch (the uncommitted changes stashed), stashed, or
//! discarded. One write turn holds every check and every part, so nothing runs in
//! between; each part is a step of its own, filed as the write of its kind files it, so
//! Cmd+Z walks them back one at a time: the reset, then the stash, then the branch.
//!
//! Everything sent is untrusted: the commit is checked as a full id of a commit, the new
//! branch's name as `branch_create` checks one, and every refusal is a fixed sentence that
//! repeats nothing that was sent.

use std::collections::BTreeSet;

use gix::ObjectId;
use serde::{Deserialize, Serialize};

use crate::read::commits::{ChangeKind, parse_oid};
use crate::read::status::Status;
use crate::repo::is_branch_name;
use crate::steps::files::{copy_fits, ignored_in_the_way};
use crate::steps::record::unsupported_in;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::steps::{CoverRequest, StepKind};
use crate::write::branch_ops::{
    NAME_PART_TOO_LONG, check_created_branch_name, has_ref, name_part_too_long,
};
use crate::write::history_ops::{
    commit_id, read_status, refuse_folder_where_a_tracked_file_was, refused, reset_in_turn, stopped,
};
use crate::write::stash_ops::{stash_in_turn, stash_spec};
use crate::write::{GitCmd, RepoWriter, ResetMode, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result};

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
/// The refusal when HEAD is on another branch than the one the question was about.
pub const NOT_THAT_BRANCH: &str = "HEAD is no longer on that branch. Nothing was changed.";
/// The refusal when the branch is at another commit than the one the question saw.
pub const BRANCH_MOVED: &str =
    "The branch has moved since the question was asked. Nothing was changed.";
/// The refusal of a new branch name a tag or a remote branch has: Git would accept it,
/// and then the name would mean two things.
pub const NAME_AMBIGUOUS: &str = "A tag or a remote branch already has that name.";
/// The refusal of `Keep` and `Stash` while the index holds an intent-to-add entry.
pub const INTENT_TO_ADD: &str = "A file was added with \"git add -N\", which Git cannot \
     stash. Stage or remove it first. Nothing was changed.";
/// The refusal of `Keep` and `Stash` when ignored files are in the way of the target's
/// files and undo could not keep a copy of them.
pub const IN_THE_WAY_TOO_LARGE: &str = "Ignored files are in the way of files in the target \
     and are too large to keep a copy of. Move them away first. Nothing was changed.";
/// [`IN_THE_WAY_TOO_LARGE`] in a repository where undo keeps no copy at all (a sparse
/// checkout or a split index).
pub const IN_THE_WAY_NO_UNDO: &str = "Ignored files are in the way of files in the target, \
     and undo cannot keep a copy of them in this repository. Move them away first. Nothing \
     was changed.";
/// The refusal of `Keep` and `Stash` when more untracked files are where the target has
/// files than [`IN_THE_WAY_LIMIT`]: which of them are ignored, and so overwritten, was not
/// asked of each.
pub const IN_THE_WAY_UNCOUNTED: &str = "Too many untracked files are where the target has \
     files to check each one. Move them away first. Nothing was changed.";
/// The most paths under untracked folders whose ignore rules a reset look or check asks.
pub const IN_THE_WAY_LIMIT: usize = 10_000;
/// The failure of the new branch part, the first part: nothing else was done.
pub const BRANCH_FAILED: &str = "The new branch could not be created. Nothing was changed.";
/// How many of the ignored files in the way the look names.
pub const IN_THE_WAY_NAMED: usize = 5;

/// What the stash part left, read after it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StashLeft {
    /// Not run: no change to stash, or `Discard`.
    NotRun,
    /// A new stash entry holds the changes.
    Made,
    /// It failed or was cancelled before a new entry was made.
    Failed,
}

/// What the reset part left, read after it failed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ResetLeft {
    /// The branch is not at the target: it did not happen (or did not run).
    NotDone,
    /// The branch is at the target: it happened, and Git then failed.
    Done,
    /// The branch did not move, but files differ from HEAD although the tree was clean
    /// before the part: Git stopped after rewriting some of them.
    Partial,
}

/// The parts done, read from the repository after one failed or was cancelled, said in
/// the app's words. Never says a part did not happen when it did.
fn sentence(branch: bool, stash: StashLeft, reset: ResetLeft) -> String {
    let reset = match reset {
        ResetLeft::NotDone => "the reset did not happen",
        ResetLeft::Done => "the reset happened, but Git reported an error as it finished",
        ResetLeft::Partial => {
            // Its own sentence after where the work is; the step filed lets Cmd+Z put the
            // files back.
            const PARTIAL: &str = "The reset may not have finished: some files were changed.";
            return match (branch, stash) {
                (true, StashLeft::Made) => format!(
                    "The new branch was created and your changes are in the newest stash. \
                     {PARTIAL}"
                ),
                (true, _) => format!("The new branch was created. {PARTIAL}"),
                (false, StashLeft::Made) => {
                    format!("Your changes are in the newest stash. {PARTIAL}")
                }
                (false, _) => PARTIAL.into(),
            };
        }
    };
    match (branch, stash) {
        (true, StashLeft::Made) => {
            format!("The new branch was created and your changes are in the newest stash; {reset}.")
        }
        (true, StashLeft::Failed) => {
            format!("The new branch was created; your changes were not stashed and {reset}.")
        }
        (true, StashLeft::NotRun) => format!("The new branch was created; {reset}."),
        (false, StashLeft::Made) => format!("Your changes are in the newest stash; {reset}."),
        (false, StashLeft::Failed) => format!("Your changes were not stashed and {reset}."),
        (false, StashLeft::NotRun) => {
            let mut words = reset.to_string();
            words[..1].make_ascii_uppercase();
            format!("{words}.")
        }
    }
}

/// What [`RepoWriter::reset_to`] did, for the interface's notice: read from what the parts
/// left, not from the look the question showed.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct ResetDone {
    /// The new branch made (`Keep`): its name.
    pub kept: Option<String>,
    /// A new stash entry holds the changes.
    pub stashed: bool,
}

/// Whether any file a stash would save differs from HEAD now, read fresh (changes inside
/// submodules not counted, as a stash leaves them); true when that cannot be read.
async fn files_differ(turn: &WriteTurn<'_>, target: ObjectId, limits: (u64, u32)) -> bool {
    let Ok(status) = read_status(turn).await else {
        return true;
    };
    match work(turn.repo(), &status, target, limits, 0) {
        Ok(work) => work.stashable > 0,
        Err(_) => true,
    }
}

/// The newest stash entry's commit, if there is one, read fresh.
fn newest_stash(repo: &Repo) -> Option<ObjectId> {
    let gix = repo.gix_for_read().ok()?;
    let mut stash = gix.find_reference("refs/stash").ok()?;
    stash.peel_to_id().ok().map(|id| id.detach())
}

/// The commit `refs/heads/NAME` is at, if it exists, read fresh.
fn branch_at(repo: &Repo, name: &str) -> Option<ObjectId> {
    let gix = repo.gix_for_read().ok()?;
    let mut branch = gix
        .find_reference(format!("refs/heads/{name}").as_str())
        .ok()?;
    branch.peel_to_id().ok().map(|id| id.detach())
}

/// `e`, the failure of a part after the parts that left `branch` and `stash`, said in fixed sentences: its own words move to
/// the detail, and its log entry is kept. A cancel after a part was done is told, not
/// dropped as a cancel before anything ran is: it becomes `GitFailed`, which the
/// interface shows, with `Cancelled.` first in the detail.
fn after_parts(branch: bool, stash: StashLeft, reset: ResetLeft, e: CoreError) -> CoreError {
    in_words(&sentence(branch, stash, reset), e)
}

/// `e` said as `message`: `e`'s own words move to the detail, its log entry is kept, and a
/// cancel becomes `GitFailed` (see [`after_parts`]).
fn in_words(message: &str, e: CoreError) -> CoreError {
    let own = match e.detail {
        Some(detail) => format!("{}\n{detail}", e.message),
        None => e.message,
    };
    let (kind, detail) = match e.kind {
        ErrorKind::Cancelled => (ErrorKind::GitFailed, format!("Cancelled.\n{own}")),
        kind => (kind, own),
    };
    CoreError {
        kind,
        message: message.into(),
        detail: Some(detail),
        log_entry: e.log_entry,
        access: None,
    }
}

/// What the work in the working tree and the index is, as `Keep` and `Stash` see it: what
/// a stash saves, what it cannot, and what the hard reset after it overwrites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Work {
    /// The paths with changes a stash saves (staged, unstaged, untracked; conflicted).
    pub(crate) stashable: u32,
    /// The paths of submodules with changes: a stash leaves them, and the reset of `Keep`
    /// and `Stash` (`--no-recurse-submodules`) does not touch their work.
    pub(crate) in_submodules: u32,
    /// The index holds an intent-to-add entry (`git add -N`), which Git cannot stash.
    pub(crate) intent_to_add: bool,
    /// The ignored paths the reset overwrites, sorted.
    pub(crate) in_the_way: Vec<String>,
    /// More untracked paths were where the target has files than the ignore rules were
    /// asked about ([`IN_THE_WAY_LIMIT`]): `in_the_way` may miss some.
    pub(crate) in_the_way_more: bool,
    /// Undo can keep a copy of `in_the_way`: within the limits one step copies, every
    /// file readable, in a repository where undo keeps copies; false when the list is
    /// incomplete.
    pub(crate) in_the_way_kept: bool,
}

/// [`Work`] in `repo` now (`status` read fresh), for a reset to `target`; `limits`: the
/// most bytes and files one step copies; `asked`: the most paths under untracked folders
/// whose ignore rules are asked ([`IN_THE_WAY_LIMIT`]). The one enumeration of what is in
/// the way: the look's facts and the check before the first part both come from it, and
/// the promised reset's copy, taken after the stash, is the same set (the stash took the
/// rest).
pub(crate) fn work(
    repo: &Repo,
    status: &Status,
    target: ObjectId,
    (limit, file_limit): (u64, u32),
    asked: usize,
) -> Result<Work> {
    let gix = repo.gix_for_read()?;
    let unreadable = |e: &dyn std::fmt::Display| CoreError {
        detail: Some(e.to_string()),
        ..CoreError::new(ErrorKind::Io, "Could not read the index.")
    };
    let index = gix.index_or_empty().map_err(|e| unreadable(&e))?;
    let head_tree = gix.head_commit().ok().and_then(|c| c.tree().ok());
    // A submodule's path: a commit entry in the index, or in HEAD's tree (a staged removal).
    let gitlink = |path: &str| {
        index
            .entry_by_path(path.into())
            .is_some_and(|e| e.mode == gix::index::entry::Mode::COMMIT)
            || head_tree.as_ref().is_some_and(|tree| {
                tree.lookup_entry_by_path(path)
                    .ok()
                    .flatten()
                    .is_some_and(|e| e.mode().is_commit())
            })
    };
    let paths: BTreeSet<&str> = status
        .staged
        .iter()
        .chain(&status.unstaged)
        .map(|c| c.path.as_str())
        .chain(status.conflicted.iter().map(String::as_str))
        .collect();
    let in_submodules = paths
        .iter()
        .filter(|p| !p.ends_with('/') && gitlink(p))
        .count();
    let stashable = paths.len() - in_submodules;
    let intent_to_add = index
        .entries()
        .iter()
        .any(|e| e.flags.contains(gix::index::entry::Flags::INTENT_TO_ADD));
    let untracked: Vec<String> = status
        .unstaged
        .iter()
        .filter(|c| c.kind == ChangeKind::Untracked)
        .map(|c| c.path.clone())
        .collect();
    let found = ignored_in_the_way(repo, target, &untracked, asked)?;
    let in_the_way = found.paths;
    let in_the_way_kept = !found.more
        && (in_the_way.is_empty()
            || (!unsupported_in(&gix) && copy_fits(repo, &in_the_way, limit, file_limit)));
    Ok(Work {
        stashable: u32::try_from(stashable).unwrap_or(u32::MAX),
        in_submodules: u32::try_from(in_submodules).unwrap_or(u32::MAX),
        intent_to_add,
        in_the_way,
        in_the_way_more: found.more,
        in_the_way_kept,
    })
}

/// What the checks before the first part found.
struct Checked {
    /// The current branch's name.
    branch: String,
    /// Its commit now.
    tip: String,
    /// There are uncommitted changes a stash saves (staged, unstaged or untracked; not
    /// those inside submodules).
    dirty: bool,
    /// Undo keeps copies in this repository: the reset of `Keep` and `Stash` is then made
    /// as a promised write, refused rather than run when its copy cannot be kept.
    undo_kept: bool,
}

impl RepoWriter {
    /// Resets branch `branch`, which HEAD must be on at commit `at` (both as the question
    /// showed them), hard to commit `oid` (a full id) after doing with the work it would
    /// lose what `plan` says. In one write turn: the checks, each refused in a fixed
    /// sentence before the first part, so a refusal changes nothing and files no step
    /// (HEAD on `branch` at `at`; `oid` a commit; for `Keep`, a name Git accepts for a new
    /// branch, each part at most 250 bytes, that no branch, tag or remote branch has; for
    /// `Keep` and `Stash`: no operation stopped, no conflicted file, no intent-to-add entry,
    /// no tracked file that became a folder holding files, and the ignored files in the way
    /// of the target's files, if any, all found and within what undo keeps a copy of). Then
    /// the parts, each a step: for `Keep`, `git branch --end-of-options <name> <at>`; for
    /// `Keep` and `Stash`, only when there are changes a stash saves, `git stash push
    /// --include-untracked --message=Before resetting BRANCH to SHORTID --`; then `git reset
    /// --hard --no-recurse-submodules`, for `Keep` and `Stash` made as a promised write so
    /// that its copy of what it overwrites is kept or it does not run. `Discard` is
    /// [`RepoWriter::reset`]'s hard reset, with its checks, copies and step, and refuses
    /// nothing more than it but a HEAD not on `branch` at `at`. A part that fails, or is
    /// cancelled, stops the rest; what was done is then read from the repository and said.
    /// A cancel that lands after the last part finished is a success. Returns what was done.
    pub async fn reset_to(
        &self,
        oid: &str,
        plan: &ResetPlan,
        branch: &str,
        at: &str,
    ) -> Result<ResetDone> {
        let not_an_id = || CoreError::new(ErrorKind::Internal, NOT_AN_ID);
        let target = parse_oid(oid).map_err(|_| not_an_id())?;
        let at = parse_oid(at).map_err(|_| not_an_id())?;
        if let ResetPlan::Keep { name } = plan
            && name_part_too_long(name)
        {
            return Err(refused(NAME_PART_TOO_LONG));
        }
        if let ResetPlan::Keep { name } = plan
            && !is_branch_name(name)
        {
            return Err(refused(BAD_NAME));
        }
        let limits = (self.steps.store.limit(), self.steps.store.file_limit());
        let target_id = target;
        let target = target.to_string();
        let turn = self.turn().await?;
        let mut tell = false;
        // Each part a step in this one turn (`run_step_in`): nothing runs in between.
        let result = async {
            let checked = check(&turn, target_id, plan, branch, at, limits).await?;
            let repo = turn.repo();
            let mut kept = None;
            if let ResetPlan::Keep { name } = plan {
                let spec = StepSpec {
                    kind: StepKind::BranchCreate,
                    args: StepArgs::Create {
                        name: name.clone(),
                        start: checked.tip.clone(),
                        checkout: false,
                    },
                };
                // At the tip the question saw, checked above.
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
                if let Err(e) = made {
                    // Read what is there: a cancel may land after Git made the branch.
                    if branch_at(repo, name) == Some(at) {
                        return Err(after_parts(true, StashLeft::NotRun, ResetLeft::NotDone, e));
                    }
                    // Nothing was done: a cancel stays silent, as any cancel before a part.
                    if e.kind == ErrorKind::Cancelled {
                        return Err(e);
                    }
                    return Err(in_words(BRANCH_FAILED, e));
                }
                kept = Some(name.clone());
            }
            let saves = !matches!(plan, ResetPlan::Discard);
            let mut stash = StashLeft::NotRun;
            if checked.dirty && saves {
                let message = format!("Before resetting {} to {}", checked.branch, &target[..7]);
                let before = newest_stash(repo);
                let (stashed, changed) = self
                    .run_step_in(stash_spec(Some(&message)), &turn, async |turn| {
                        stash_in_turn(turn, Some(&message)).await
                    })
                    .await;
                tell |= changed;
                if let Err(e) = stashed {
                    // Read what is there: the entry may have been made before Git stopped.
                    let left = if newest_stash(repo) != before {
                        StashLeft::Made
                    } else {
                        StashLeft::Failed
                    };
                    if kept.is_none() && left == StashLeft::Failed {
                        return Err(e);
                    }
                    return Err(after_parts(kept.is_some(), left, ResetLeft::NotDone, e));
                }
                stash = StashLeft::Made;
            }
            let reset = StepSpec {
                kind: StepKind::ResetHard,
                args: StepArgs::Reset {
                    oid: target.clone(),
                },
            };
            // After saving the work, the reset may not lose what it overwrites: its copy
            // is kept for undo or the reset does not run (a promised write). So the reset of
            // `Keep` and `Stash` is never filed as one that cannot be undone, and Cmd+Z never
            // steps past it to pop the stash onto the moved branch. The one exception is a
            // repository where undo keeps no copies (`undo_kept` false): there no step can
            // be undone, and `check` refused when anything is in the way.
            //
            // The promise goes on the store all writes share, replacing any the dialog's
            // question left for the same reset (`askCover`). That is safe only because the
            // next hard reset to this commit is the one below, in this turn: nothing may run
            // between this line and that step.
            if saves && checked.undo_kept {
                self.steps.store.promise(
                    CoverRequest::ResetHard {
                        oid: target.clone(),
                    },
                    true,
                );
            }
            let (reset_done, changed) = self
                .run_step_in(reset, &turn, async |turn| {
                    if saves {
                        reset_hard_after_checks(turn, &target).await
                    } else {
                        reset_in_turn(turn, &target, ResetMode::Hard).await
                    }
                })
                .await;
            tell |= changed;
            let done = ResetDone {
                kept: kept.clone(),
                stashed: stash == StashLeft::Made,
            };
            let Err(e) = reset_done else {
                return Ok(done);
            };
            // Read what is there: the branch at the target means the reset happened (unless
            // it was there already); else, for `Keep` and `Stash`, whose tree was clean
            // before the part, a file that differs from HEAD means Git stopped part-way.
            // `Discard` started from changed files: its cancel is told as any hard reset's.
            let left = if target_id != at && branch_at(repo, &checked.branch) == Some(target_id) {
                ResetLeft::Done
            } else if saves && files_differ(&turn, target_id, limits).await {
                ResetLeft::Partial
            } else {
                ResetLeft::NotDone
            };
            match (left, e.kind) {
                // Cancelled as it finished: it is done.
                (ResetLeft::Done, ErrorKind::Cancelled) => Ok(done),
                (ResetLeft::NotDone, _) if kept.is_none() && stash == StashLeft::NotRun => Err(e),
                (left, _) => Err(after_parts(kept.is_some(), stash, left, e)),
            }
        }
        .await;
        let moves = self.take_head_moves();
        drop(turn);
        if tell || self.steps.take_pending() {
            self.steps.notify();
        }
        self.tell_left_behind(moves);
        result
    }
}

/// The hard reset of `Keep` and `Stash`, within `turn`, after [`check`] made the hard
/// reset's own check (a tracked file that became a folder) and the work was saved: `git
/// reset --quiet --hard --no-recurse-submodules <oid> --`, so that a `submodule.recurse`
/// set true does not reset the submodules' work too (a stash leaves it in place).
async fn reset_hard_after_checks(turn: &WriteTurn<'_>, oid: &str) -> Result<()> {
    let id = commit_id(turn.repo(), oid)?.to_string();
    turn.run(GitCmd::new([
        "reset",
        "--quiet",
        "--hard",
        "--no-recurse-submodules",
        "--end-of-options",
        id.as_str(),
        "--",
    ]))
    .await
    .map(|_| ())
}

/// Every refusal of [`RepoWriter::reset_to`] that can be known before its first part, in
/// `turn`, against a fresh look: HEAD on `expected` at `at`, then the rest.
async fn check(
    turn: &WriteTurn<'_>,
    target: ObjectId,
    plan: &ResetPlan,
    expected: &str,
    at: ObjectId,
    limits: (u64, u32),
) -> Result<Checked> {
    let repo = turn.repo();
    let branch = match repo.head()? {
        HeadState::Branch(branch) => branch,
        HeadState::Unborn(_) => return Err(refused(NO_COMMIT_YET)),
        _ => return Err(refused(NOT_ON_BRANCH)),
    };
    if branch != expected {
        return Err(refused(NOT_THAT_BRANCH));
    }
    let tip = repo
        .gix_for_read()?
        .find_reference(format!("refs/heads/{branch}").as_str())
        .ok()
        .and_then(|mut r| r.peel_to_id().ok().map(|id| id.detach()))
        .ok_or_else(|| refused(NO_COMMIT_YET))?;
    if tip != at {
        return Err(refused(BRANCH_MOVED));
    }
    let saves = !matches!(plan, ResetPlan::Discard);
    let status = read_status(turn).await?;
    // A stash cannot hold unmerged entries; the discard, as a hard reset, clears them.
    if saves && let Some(message) = stopped(&status) {
        return Err(refused(message));
    }
    commit_id(repo, &target.to_string()).map_err(|_| refused(NOT_A_COMMIT))?;
    if let ResetPlan::Keep { name } = plan {
        match check_created_branch_name(turn, name).await {
            Ok(()) => {}
            Err(e) if e.message == NAME_PART_TOO_LONG => return Err(e),
            // Git's answer about the name: refused, in words that do not repeat it.
            Err(e) if e.kind == ErrorKind::GitFailed && e.log_entry.is_none() => {
                return Err(refused(BAD_NAME));
            }
            Err(e) => return Err(e),
        }
        if has_ref(repo, &format!("refs/heads/{name}")) {
            return Err(refused(NAME_TAKEN));
        }
        if has_ref(repo, &format!("refs/tags/{name}"))
            || has_ref(repo, &format!("refs/remotes/{name}"))
        {
            return Err(refused(NAME_AMBIGUOUS));
        }
    }
    let gix = repo.gix_for_read()?;
    let undo_kept = !unsupported_in(&gix);
    if !saves {
        // The discard's own reset makes the folder check inside its step, as a hard reset
        // does; it stashes nothing.
        return Ok(Checked {
            branch,
            tip: tip.to_string(),
            dirty: false,
            undo_kept,
        });
    }
    refuse_folder_where_a_tracked_file_was(turn).await?;
    let work = work(repo, &status, target, limits, IN_THE_WAY_LIMIT)?;
    if work.intent_to_add {
        return Err(refused(INTENT_TO_ADD));
    }
    if work.in_the_way_more {
        return Err(refused(IN_THE_WAY_UNCOUNTED));
    }
    if !work.in_the_way_kept {
        return Err(refused(if undo_kept {
            IN_THE_WAY_TOO_LARGE
        } else {
            IN_THE_WAY_NO_UNDO
        }));
    }
    Ok(Checked {
        branch,
        tip: tip.to_string(),
        dirty: work.stashable > 0,
        undo_kept,
    })
}

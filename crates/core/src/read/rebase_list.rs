//! The commits an interactive rebase would rewrite, read in-process on demand for its
//! dialog: no `git` is run, nothing is written, no write turn is held.
//!
//! The range is every commit reachable from HEAD and not from the base: from a commit of
//! the current branch, its parent (none for a root commit); onto a reference, that
//! reference's commit. A merge in the range, more than [`MAX_COMMITS`] commits, a
//! detached HEAD, a commit not on the current branch and an operation in progress are
//! refused in the app's own words; the write ([`RepoWriter::rebase_interactive`]) makes
//! the same look again inside its write turn and refuses when it differs.
//!
//! The read is bounded: the walk from HEAD stops after `MAX_COMMITS + 1` commits. Only
//! when it stops there without meeting the commit the dialog starts from is that commit
//! looked for further, to tell "too many" from "not on the branch": a walk from HEAD over
//! the commits dated no earlier than a day before that commit, which ends at the commit
//! when it is on the branch.
//!
//! [`RepoWriter::rebase_interactive`]: crate::write::RepoWriter::rebase_interactive

use gix::hash::ObjectId;
use gix::revision::walk::Sorting;
use gix::traverse::commit::simple::CommitTimeOrder;
use serde::{Deserialize, Serialize};

use super::commits::parse_oid;
use super::{lossy, read_error, status};
use crate::write::history_ops::{refused, revision_arg};
use crate::{HeadState, Repo, Result};

/// The most commits one interactive rebase rewrites.
pub const MAX_COMMITS: usize = 200;

/// How far commit dates may run backwards along a history before the search for the
/// remote branches that reach a commit could miss one (as for undo's publication check).
const CLOCK_SKEW_SECONDS: i64 = 24 * 60 * 60;

/// Where the dialog was opened from.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum RebaseFrom {
    /// `Rebase interactively from here…` on this commit (a full id): it and every commit
    /// after it up to the current branch's tip.
    Commit(String),
    /// `Rebase interactively onto NAME…` (a full reference name or a full commit id): the
    /// current branch's commits that it lacks, replayed on it.
    Onto(String),
}

/// What the dialog lists.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct RebaseList {
    /// The current branch's short name.
    pub branch: String,
    /// The commit the list is replayed on, a full id: from a commit, its parent; onto a
    /// reference, that reference's commit. `None` when the oldest commit listed is a root
    /// commit (from a commit only).
    pub base: Option<String>,
    /// HEAD's commit when the list was read, a full id.
    pub tip: String,
    /// Newest first, as the graph shows them. Never empty.
    pub commits: Vec<RebaseCommit>,
    /// The first remote-tracking branch (the branch's upstream first, then the others by
    /// name) that reaches a listed commit; `None` when none does.
    pub published_on: Option<String>,
}

/// One listed commit.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct RebaseCommit {
    /// The full id.
    pub id: String,
    /// The first 7 characters of the id.
    pub short_id: String,
    /// The message's first line.
    pub subject: String,
    /// The whole message, as stored (bytes that are not UTF-8 replaced).
    pub message: String,
    /// Whether the message is stored as UTF-8: valid UTF-8 with no `encoding` header, or
    /// one that names UTF-8. When it is not, `message` is not its bytes; the commit can be
    /// picked, moved, dropped or fixed up, not reworded or joined.
    pub utf8: bool,
    /// The first remote-tracking branch, in the order of [`RebaseList::published_on`],
    /// that reaches this commit; `None` when none does.
    pub remote: Option<String>,
}

/// Refused when not on a branch.
pub const DETACHED: &str =
    "HEAD is not on a branch. Switch to a branch to rebase its commits interactively.";
/// Refused when the commit is not on the current branch.
pub const NOT_ON_BRANCH: &str = "That commit is not on the current branch.";
/// Refused when the range is longer than [`MAX_COMMITS`].
pub const TOO_MANY: &str =
    "That is more than 200 commits. GitPerseus rebases up to 200 interactively.";
/// Refused when the range holds a merge commit.
pub const HOLDS_MERGE: &str =
    "These commits include a merge. GitPerseus does not rebase merges interactively.";

/// The commits [`RebaseFrom`] names, as the dialog lists them.
pub fn rebase_list(repo: &Repo, from: &RebaseFrom) -> Result<RebaseList> {
    if let Some(kind) = status::in_progress(repo.git_dir()) {
        return Err(refused(format!(
            "A {} is in progress. Continue or abort it first.",
            crate::write::history_ops::op_name(kind)
        )));
    }
    let look = look(repo, from)?;
    let gix = repo.gix_for_read()?;
    let commits = describe(&gix, &look)?;
    let published_on = first_remote(&commits);
    Ok(RebaseList {
        branch: look.branch,
        base: look.base.map(|id| id.to_string()),
        tip: look.tip.to_string(),
        commits,
        published_on,
    })
}

/// A commit `Rebase interactively from here…` can start from, for the palette's picker.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct RebaseStart {
    /// The full id.
    pub id: String,
    /// The first 7 characters of the id.
    pub short_id: String,
    /// The message's first line.
    pub subject: String,
}

/// The commits of the current branch an interactive rebase can start from, newest first:
/// from HEAD's commit down to the first merge (not included: a range with a merge is
/// refused) or the root, at most [`MAX_COMMITS`]. Refused as [`rebase_list`] refuses a
/// detached HEAD or an operation in progress.
pub fn rebase_starts(repo: &Repo) -> Result<Vec<RebaseStart>> {
    if let Some(kind) = status::in_progress(repo.git_dir()) {
        return Err(refused(format!(
            "A {} is in progress. Continue or abort it first.",
            crate::write::history_ops::op_name(kind)
        )));
    }
    let gix = repo.gix_for_read()?;
    match crate::repo::head_state(&gix)? {
        HeadState::Branch(_) => {}
        HeadState::Unborn(_) => return Ok(Vec::new()),
        HeadState::Detached(_) => return Err(refused(DETACHED)),
    }
    let unreadable =
        |e: &dyn std::fmt::Display| read_error("Could not read the branch's commits.", e);
    let mut id = gix.head_id().map_err(|e| unreadable(&e))?.detach();
    let mut starts = Vec::new();
    while starts.len() < MAX_COMMITS {
        let commit = gix.find_commit(id).map_err(|e| unreadable(&e))?;
        let parents: Vec<ObjectId> = commit.parent_ids().map(|p| p.detach()).collect();
        if parents.len() > 1 {
            break;
        }
        let message = commit.message_raw_sloppy();
        starts.push(RebaseStart {
            id: id.to_string(),
            short_id: id.to_hex_with_len(7).to_string(),
            subject: first_line(message),
        });
        match parents.first() {
            Some(parent) => id = *parent,
            None => break,
        }
    }
    Ok(starts)
}

/// A message's first line, without `\r`.
fn first_line(message: &gix::bstr::BStr) -> String {
    message
        .split(|b| *b == b'\n')
        .next()
        .map(|line| lossy(line.into()).trim_end_matches('\r').to_string())
        .unwrap_or_default()
}

/// The range as the write compares it: the branch, HEAD's commit, the base and the
/// commits, newest first.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Look {
    /// The short name of the branch HEAD is on.
    pub branch: String,
    /// HEAD's commit.
    pub tip: ObjectId,
    /// The commit the range stops at (not in it); `None` when the range reaches a root.
    pub base: Option<ObjectId>,
    /// The commits in the range, newest first.
    pub ids: Vec<ObjectId>,
}

/// Reads the range [`RebaseFrom`] names, refusing what the dialog refuses. In-process.
pub(crate) fn look(repo: &Repo, from: &RebaseFrom) -> Result<Look> {
    let gix = repo.gix_for_read()?;
    let branch = match crate::repo::head_state(&gix)? {
        HeadState::Branch(name) => name,
        HeadState::Unborn(_) => {
            return Err(refused(
                "The current branch has no commits yet: there is nothing to rebase.",
            ));
        }
        HeadState::Detached(_) => return Err(refused(DETACHED)),
    };
    let tip = gix
        .head_id()
        .map_err(|e| read_error("Could not read HEAD.", e))?
        .detach();
    let (base, start) = match from {
        RebaseFrom::Commit(oid) => {
            let id = parse_oid(oid)?;
            let commit = gix
                .find_commit(id)
                .map_err(|_| refused(format!("There is no commit {oid} in this repository.")))?;
            let parents: Vec<ObjectId> = commit.parent_ids().map(|p| p.detach()).collect();
            if parents.len() > 1 {
                return Err(refused(HOLDS_MERGE));
            }
            (parents.first().copied(), Some(id))
        }
        RebaseFrom::Onto(rev) => (Some(onto_commit(repo, &gix, rev)?), None),
    };
    let walk = gix
        .rev_walk([tip])
        .with_hidden(base)
        .all()
        .map_err(|e| read_error("Could not read the branch's commits.", e))?;
    let mut ids = Vec::new();
    let mut merge = false;
    let mut found = start.is_none();
    for info in walk {
        let info = info.map_err(|e| read_error("Could not read the branch's commits.", e))?;
        merge |= info.parent_ids.len() > 1;
        found |= Some(info.id) == start;
        ids.push(info.id);
        if ids.len() > MAX_COMMITS || merge && found {
            break;
        }
    }
    let too_many = ids.len() > MAX_COMMITS;
    if !found && !(too_many && on_branch(&gix, tip, start.expect("found when none"))?) {
        return Err(refused(NOT_ON_BRANCH));
    }
    if merge && found {
        return Err(refused(HOLDS_MERGE));
    }
    if too_many {
        return Err(refused(TOO_MANY));
    }
    if ids.is_empty() {
        let name = match from {
            RebaseFrom::Onto(rev) => crate::steps::spec::rev(rev),
            RebaseFrom::Commit(_) => String::new(),
        };
        return Err(refused(format!(
            "{branch} has no commits that {name} lacks: there is nothing to rebase."
        )));
    }
    Ok(Look {
        branch,
        tip,
        base,
        ids,
    })
}

/// The `encoding` header of `commit`, unless it names UTF-8.
pub(crate) fn encoding(commit: &gix::Commit<'_>) -> Option<String> {
    let decoded = commit.decode().ok()?;
    let name = lossy(decoded.encoding?);
    let utf8 = name.eq_ignore_ascii_case("utf-8") || name.eq_ignore_ascii_case("utf8");
    (!utf8).then_some(name)
}

/// Whether `commit`'s message is stored as UTF-8: valid UTF-8, and no `encoding` header
/// other than UTF-8.
pub(crate) fn stored_as_utf8(commit: &gix::Commit<'_>) -> bool {
    std::str::from_utf8(commit.message_raw_sloppy()).is_ok() && encoding(commit).is_none()
}

/// Whether `commit` is reachable from `tip`, walking from `tip` only over the commits dated
/// no earlier than [`CLOCK_SKEW_SECONDS`] before it.
fn on_branch(gix: &gix::Repository, tip: ObjectId, commit: ObjectId) -> Result<bool> {
    let unreadable =
        |e: &dyn std::fmt::Display| read_error("Could not read the branch's commits.", e);
    let time = gix
        .find_commit(commit)
        .map_err(|e| unreadable(&e))?
        .time()
        .map(|t| t.seconds)
        .unwrap_or(i64::MIN);
    let walk = gix
        .rev_walk([tip])
        .sorting(Sorting::ByCommitTimeCutoff {
            order: CommitTimeOrder::NewestFirst,
            seconds: time.saturating_sub(CLOCK_SKEW_SECONDS),
        })
        .all()
        .map_err(|e| unreadable(&e))?;
    for info in walk {
        if info.map_err(|e| unreadable(&e))?.id == commit {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Each commit of `look` with its texts and the first remote-tracking branch that
/// reaches it.
fn describe(gix: &gix::Repository, look: &Look) -> Result<Vec<RebaseCommit>> {
    let unreadable = |e: &dyn std::fmt::Display| read_error("Could not read a commit.", e);
    let mut commits = Vec::with_capacity(look.ids.len());
    let mut oldest_time = i64::MAX;
    for id in &look.ids {
        let commit = gix.find_commit(*id).map_err(|e| unreadable(&e))?;
        let message = commit.message_raw_sloppy();
        oldest_time = oldest_time.min(commit.time().map(|t| t.seconds).unwrap_or(i64::MIN));
        let subject = first_line(message);
        commits.push(RebaseCommit {
            id: id.to_string(),
            short_id: id.to_hex_with_len(7).to_string(),
            subject,
            message: lossy(message),
            utf8: stored_as_utf8(&commit),
            remote: None,
        });
    }
    let index: std::collections::HashMap<ObjectId, usize> = look
        .ids
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, i))
        .collect();
    let cutoff = oldest_time.saturating_sub(CLOCK_SKEW_SECONDS);
    // The range has no merge, so a branch that reaches one commit reaches every older
    // one: what a branch reaches is the newest commit it reaches and all below it.
    let mut unnamed_from = look.ids.len();
    for (name, remote_tip) in remote_tips(gix, &look.branch) {
        if unnamed_from == 0 {
            break;
        }
        let walk = gix
            .rev_walk([remote_tip])
            .with_hidden(look.base)
            .sorting(Sorting::ByCommitTimeCutoff {
                order: CommitTimeOrder::NewestFirst,
                seconds: cutoff,
            })
            .all();
        let Ok(walk) = walk else { continue };
        let mut newest = None::<usize>;
        for info in walk {
            let Ok(info) = info else { break };
            if let Some(&at) = index.get(&info.id) {
                newest = Some(newest.map_or(at, |n| n.min(at)));
                if at == 0 {
                    break;
                }
            }
        }
        if let Some(newest) = newest.filter(|n| *n < unnamed_from) {
            for commit in &mut commits[newest..unnamed_from] {
                commit.remote = Some(name.clone());
            }
            unnamed_from = newest;
        }
    }
    Ok(commits)
}

/// The first branch named among `commits` in the order they were named: the oldest
/// commit's, since the first branch in order that reaches anything reaches the oldest.
fn first_remote(commits: &[RebaseCommit]) -> Option<String> {
    commits.last().and_then(|c| c.remote.clone())
}

/// The remote-tracking branches with their commits: `branch`'s upstream first, then
/// every other one by name. A symbolic one (`origin/HEAD`) is left out.
fn remote_tips(gix: &gix::Repository, branch: &str) -> Vec<(String, ObjectId)> {
    let upstream = format!("refs/heads/{branch}")
        .as_str()
        .try_into()
        .ok()
        .and_then(|full: &gix::refs::FullNameRef| {
            gix.branch_remote_tracking_ref_name(full, gix::remote::Direction::Fetch)?
                .ok()
        })
        .map(|name| name.as_bstr().to_owned());
    let Ok(platform) = gix.references() else {
        return Vec::new();
    };
    let Ok(iter) = platform.remote_branches() else {
        return Vec::new();
    };
    let mut tips = Vec::new();
    for mut reference in iter.flatten() {
        if reference.target().try_name().is_some() {
            continue;
        }
        let Ok(id) = reference.peel_to_id() else {
            continue;
        };
        let first = upstream.as_ref() == Some(&reference.name().as_bstr().to_owned());
        tips.push((
            !first,
            lossy(reference.name().shorten()),
            reference.name().as_bstr().to_owned(),
            id.detach(),
        ));
    }
    tips.sort_by(|a, b| (a.0, &a.2).cmp(&(b.0, &b.2)));
    tips.into_iter()
        .map(|(_, name, _, id)| (name, id))
        .collect()
}

/// The commit `rev` (a reference name or a full commit id) leads to, checked as a merge
/// or a rebase checks what it is given ([`revision_arg`]).
pub(crate) fn onto_commit(repo: &Repo, gix: &gix::Repository, rev: &str) -> Result<ObjectId> {
    let arg = revision_arg(repo, rev)?;
    let not_a_commit = || refused(format!("{rev:?} does not point at a commit."));
    if let Ok(id) = parse_oid(&arg) {
        return Ok(id);
    }
    let mut reference = gix
        .try_find_reference(arg.as_str())
        .ok()
        .flatten()
        .ok_or_else(not_a_commit)?;
    let id = reference.peel_to_id().map_err(|_| not_a_commit())?.detach();
    gix.find_object(id)
        .ok()
        .and_then(|object| object.peel_to_commit().ok())
        .map(|commit| commit.id)
        .ok_or_else(not_a_commit)
}

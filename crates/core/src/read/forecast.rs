//! What a merge, rebase, cherry-pick, revert or reset would do to the current branch,
//! worked out in-process from the commit graph and the configuration: no `git` is run,
//! nothing is written.
//!
//! It rests on the walk that counts a branch against its upstream ([`refs::walk`]), here
//! bounded by [`WALK_LIMIT`] and giving up at the edge of a shallow clone. Like those
//! counts it trusts commit dates: in a history whose dates run backwards a count can be
//! off.

use gix::bstr::ByteSlice;
use gix::hash::ObjectId;
use gix::revwalk::graph::Commit;
use serde::{Deserialize, Serialize};

use super::commits::parse_oid;
use super::refs::{self, WalkLimits};
use super::{read_error, status};
use crate::write::FastForward;
use crate::{CoreError, ErrorKind, Repo, Result};

/// The action a forecast is asked about.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ForecastKind {
    /// Merging `rev` into the current branch, with the fast-forward choice given.
    Merge,
    /// Rebasing the current branch onto `rev`.
    Rebase,
    /// Cherry-picking the commit `rev` onto the current branch.
    CherryPick,
    /// Reverting the commit `rev` on the current branch.
    Revert,
    /// Resetting the current branch to `rev`.
    Reset,
}

/// What the action would do to the current branch. Ids are full 40-character ids.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum Forecast {
    /// It would change nothing.
    Nothing,
    /// The branch would point at existing commit `to`: `leaves` commits stop being part of it, `joins` become part of it.
    Moves {
        /// The full id of the commit the branch would point at.
        to: String,
        /// How many of the branch's commits would stop being part of it.
        leaves: u32,
        /// How many commits would become part of the branch.
        joins: u32,
    },
    /// One new commit on top of HEAD with these parents (HEAD's commit first), bringing in `joins` commits.
    Adds {
        /// The new commit's parents as full ids, HEAD's commit first.
        parents: Vec<String>,
        /// How many commits it would bring into the branch: 1 for a cherry-pick or a
        /// revert; for a merge, the commits HEAD does not have.
        joins: u32,
    },
    /// Up to `commits` commits of the branch would be copied on top of `onto`.
    Copies {
        /// The full id of the commit the copies would go on top of.
        onto: String,
        /// The branch's commits that `onto` does not have: the most that would be copied.
        commits: u32,
    },
    /// Git would most likely find nothing to do and stop.
    Moot,
    /// Not worked out.
    Unknown,
}

/// Commits the forecast's walk reads before it gives up.
pub const WALK_LIMIT: usize = 10_000;

/// `rev` is a full reference name or a full commit id; a tag is followed to its commit.
///
/// An error when `rev` names nothing or something other than a commit. `Unknown` when the
/// current branch has no commit, when a merge, rebase, cherry-pick or revert is stopped
/// half way, and when the walk gave up (past [`WALK_LIMIT`] commits, or at the edge of a
/// shallow clone). A merge of two histories that share no commit is `Unknown` too: Git
/// refuses it. So is a merge that would move the branch to a tag not stored in its own
/// place (`refs/tags/` and the name written in the tag) when `fast_forward` allows it:
/// Git makes a merge commit there.
///
/// `fast_forward` is what the merge would be told, as the app runs it; other kinds
/// ignore it. `merge.ff` is not read: the app's merge passes `--no-ff` or `--ff`.
pub fn forecast(
    repo: &Repo,
    kind: ForecastKind,
    rev: &str,
    fast_forward: FastForward,
) -> Result<Forecast> {
    let gix = repo.gix_for_read()?;
    let target = target_commit(&gix, rev)?;
    let head = gix
        .head()
        .map_err(|e| read_error("Could not read HEAD.", e))?;
    let Some(head_id) = head.id().map(|id| id.detach()) else {
        return Ok(Forecast::Unknown);
    };
    let branch = head.referent_name().map(|name| name.shorten().to_owned());
    if status::in_progress(repo.git_dir()).is_some() {
        return Ok(Forecast::Unknown);
    }

    let cache = gix.commit_graph_if_enabled().ok().flatten();
    let mut graph = gix.revision_graph::<Commit<u8>>(cache.as_ref());
    let walk = refs::walk(
        &mut graph,
        head_id,
        target,
        WalkLimits {
            commits: Some(WALK_LIMIT),
            stop_at_missing: true,
        },
    )?;
    if walk.gave_up {
        return Ok(Forecast::Unknown);
    }
    let (ahead, behind) = (walk.ahead, walk.behind);
    let config = gix.config_snapshot();
    let config = config.plumbing();
    let (head_hex, target_hex) = (head_id.to_string(), target.to_string());

    Ok(match kind {
        ForecastKind::CherryPick if behind == 0 => Forecast::Moot,
        ForecastKind::Revert if behind > 0 => Forecast::Moot,
        ForecastKind::CherryPick | ForecastKind::Revert => Forecast::Adds {
            parents: vec![head_hex],
            joins: 1,
        },
        ForecastKind::Reset if target == head_id => Forecast::Nothing,
        ForecastKind::Reset => Forecast::Moves {
            to: target_hex,
            leaves: ahead,
            joins: behind,
        },
        ForecastKind::Merge => {
            let merge_options = branch.as_ref().is_some_and(|b| {
                config
                    .string_implicit_by("branch", Some(b.as_bstr()), "mergeoptions")
                    .is_some()
            });
            // A value Git cannot read makes Git stop: no forecast.
            let verify = config
                .boolean_by("merge", None, "verifySignatures")
                .unwrap_or(Some(true))
                .unwrap_or(false);
            // Git refuses to merge histories that share no commit.
            if merge_options || verify || !walk.shared {
                Forecast::Unknown
            } else if behind == 0 {
                Forecast::Nothing
            } else if ahead == 0 && fast_forward == FastForward::WhenPossible {
                // Git makes a merge commit for a tag that is not in its own place.
                if tag_out_of_place(&gix, rev) {
                    return Ok(Forecast::Unknown);
                }
                Forecast::Moves {
                    to: target_hex,
                    leaves: 0,
                    joins: behind,
                }
            } else {
                Forecast::Adds {
                    parents: vec![head_hex, target_hex],
                    joins: behind,
                }
            }
        }
        ForecastKind::Rebase => {
            if ahead == 0 && behind == 0 {
                Forecast::Nothing
            } else if ahead == 0 {
                Forecast::Moves {
                    to: target_hex,
                    leaves: 0,
                    joins: behind,
                }
            } else if behind == 0 && !walk.ahead_merge {
                Forecast::Nothing
            } else if behind == 0 && rebase_merges(config) {
                Forecast::Unknown
            } else {
                Forecast::Copies {
                    onto: target_hex,
                    commits: ahead,
                }
            }
        }
    })
}

/// Whether `rebase.rebaseMerges` is set to anything but a false value.
fn rebase_merges(config: &gix::config::File) -> bool {
    !matches!(
        config.boolean_by("rebase", None, "rebaseMerges"),
        Ok(None) | Ok(Some(false))
    )
}

/// Whether `rev` is a reference to a tag object whose own name `N` is not stored as that
/// same tag object at `refs/tags/N` (a tag renamed with `git tag new old; git tag -d old`).
fn tag_out_of_place(gix: &gix::Repository, rev: &str) -> bool {
    if parse_oid(rev).is_ok() {
        return false;
    }
    let Ok(Some(mut reference)) = gix.try_find_reference(rev) else {
        return false;
    };
    let Ok(id) = reference.follow_to_object() else {
        return false;
    };
    let Ok(object) = id.object() else {
        return false;
    };
    if object.kind != gix::object::Kind::Tag {
        return false;
    }
    let Ok(tag) = object.into_tag().decode().map(|tag| tag.name.to_owned()) else {
        return true;
    };
    let mut own_place = b"refs/tags/".to_vec();
    own_place.extend_from_slice(&tag);
    let stored = own_place
        .to_str()
        .ok()
        .and_then(|name| gix.try_find_reference(name).ok().flatten())
        .and_then(|mut stored| stored.follow_to_object().ok());
    stored.is_none_or(|stored| stored != id)
}

/// The commit `rev` names, a full reference name or a full commit id, tags followed.
fn target_commit(gix: &gix::Repository, rev: &str) -> Result<ObjectId> {
    let unknown = || {
        CoreError::new(
            ErrorKind::Internal,
            format!("There is no branch, tag or commit named {rev:?}."),
        )
    };
    let id = match parse_oid(rev) {
        Ok(id) => id,
        // Names that start with "-" are never looked up, as the writes never pass them.
        Err(_) if rev.is_empty() || rev.starts_with('-') => return Err(unknown()),
        Err(_) => gix
            .try_find_reference(rev)
            .map_err(|_| unknown())?
            .ok_or_else(unknown)?
            .peel_to_id()
            .map_err(|_| unknown())?
            .detach(),
    };
    let object = gix
        .try_find_object(id)
        .map_err(|e| read_error(format!("Could not read {rev:?}."), e))?
        .ok_or_else(unknown)?;
    let commit = object.peel_to_commit().map_err(|_| {
        CoreError::new(
            ErrorKind::Internal,
            format!("{rev:?} does not point at a commit."),
        )
    })?;
    Ok(commit.id)
}

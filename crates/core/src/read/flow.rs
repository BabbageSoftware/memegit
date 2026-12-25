//! Git flow's settings (`gitflow.*`), read in-process from the repository's
//! configuration, every scope, last value winning as the `git flow` tool reads them; what
//! kind of git flow branch a branch is; and the plan for finishing one.

use gix::bstr::ByteSlice;
use gix::hash::ObjectId;
use gix::revwalk::graph::Commit;
use serde::{Deserialize, Serialize};

use super::commits::ChangeKind;
use super::refs::{self, WalkLimits, walk};
use super::status::{self, GitStatus};
use super::{lossy, worktrees};
use crate::repo::head_state;
use crate::repo::{is_branch_name, is_tag_name};
use crate::write::branch_ops::{checked_out_in, no_such_branch};
use crate::write::history_ops::{refused, stopped};
use crate::{CoreError, HeadState, Repo, Result};

/// The git flow settings of a repository, as set, with what they make of it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct Flow {
    /// `gitflow.branch.master`, as set; empty when unset.
    pub production: String,
    /// `gitflow.branch.develop`, as set; empty when unset.
    pub development: String,
    /// `gitflow.prefix.feature`, as set; empty when unset.
    pub feature: String,
    /// `gitflow.prefix.release`, as set; empty when unset.
    pub release: String,
    /// `gitflow.prefix.hotfix`, as set; empty when unset.
    pub hotfix: String,
    /// `gitflow.prefix.versiontag`; empty when unset or set to nothing.
    pub version_tag: String,
    /// Whether the settings are complete and their branches exist.
    pub state: FlowState,
}

/// What the git flow settings make of a repository.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum FlowState {
    /// Both branches are set, differ and exist, and neither begins with a feature,
    /// release or hotfix prefix; those prefixes are set, none begins with another; every
    /// name and prefix can be a reference name Git cannot read as an option.
    Ready,
    /// All of `Ready` holds except that this branch does not exist (the production branch
    /// when neither does).
    MissingBranch(String),
    /// Anything else, with at least one branch key set.
    Incomplete,
}

/// The kinds of branch git flow starts and finishes.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlowKind {
    /// Under `gitflow.prefix.feature`; finished into the development branch.
    Feature,
    /// Under `gitflow.prefix.release`; finished into the production branch, tagged, then
    /// into the development branch.
    Release,
    /// Under `gitflow.prefix.hotfix`; finished as a release is.
    Hotfix,
}

/// The settings, or `None` when neither branch key is set. `is_local` says whether a
/// local branch of that short name exists.
pub(crate) fn read(gix: &gix::Repository, is_local: impl Fn(&str) -> bool) -> Option<Flow> {
    let config = gix.config_snapshot();
    let plumbing = config.plumbing();
    // A value that is not UTF-8 is shown lossily and never counted as valid.
    let get = |sub: &str, key: &str| {
        plumbing
            .string_by("gitflow", Some(sub.into()), key)
            .map(|value| (lossy(value.as_ref()), value.to_str().is_ok()))
    };
    let production = get("branch", "master");
    let development = get("branch", "develop");
    if production.is_none() && development.is_none() {
        return None;
    }
    let values = [
        production,
        development,
        get("prefix", "feature"),
        get("prefix", "release"),
        get("prefix", "hotfix"),
        get("prefix", "versiontag"),
    ]
    .map(|value| value.unwrap_or((String::new(), true)));
    let text = values.iter().all(|(_, utf8)| *utf8);
    let [
        production,
        development,
        feature,
        release,
        hotfix,
        version_tag,
    ] = values.map(|(value, _)| value);

    let prefixes = [feature.as_str(), release.as_str(), hotfix.as_str()];
    let each_prefix_valid = prefixes
        .iter()
        .all(|p| !p.is_empty() && is_branch_name(&format!("{p}x")));
    // Two prefixes overlap when one begins with the other.
    let overlap = prefixes.iter().enumerate().any(|(i, p)| {
        prefixes[i + 1..]
            .iter()
            .any(|q| p.starts_with(q) || q.starts_with(p))
    });
    let valid = text
        && is_branch_name(&production)
        && is_branch_name(&development)
        && production != development
        && each_prefix_valid
        && !overlap
        && under_prefix(&prefixes, &production).is_none()
        && under_prefix(&prefixes, &development).is_none()
        && (version_tag.is_empty() || is_tag_name(&format!("{version_tag}1")));

    let state = if !valid {
        FlowState::Incomplete
    } else if !is_local(&production) {
        FlowState::MissingBranch(production.clone())
    } else if !is_local(&development) {
        FlowState::MissingBranch(development.clone())
    } else {
        FlowState::Ready
    };
    Some(Flow {
        production,
        development,
        feature,
        release,
        hotfix,
        version_tag,
        state,
    })
}

/// The kind of `branch` and what follows its prefix, only when `flow.state` is `Ready`
/// and something follows the prefix.
pub fn kind_of(flow: &Flow, branch: &str) -> Option<(FlowKind, String)> {
    if flow.state != FlowState::Ready {
        return None;
    }
    kind_by_prefix(flow, branch)
}

/// The kind of `branch` and what follows its prefix, whatever the settings' state; never
/// for the production or the development branch, whatever its name.
fn kind_by_prefix(flow: &Flow, branch: &str) -> Option<(FlowKind, String)> {
    if branch == flow.production || branch == flow.development {
        return None;
    }
    let prefixes = [
        flow.feature.as_str(),
        flow.release.as_str(),
        flow.hotfix.as_str(),
    ];
    under_prefix(&prefixes, branch).map(|(at, rest)| {
        (
            [FlowKind::Feature, FlowKind::Release, FlowKind::Hotfix][at],
            rest,
        )
    })
}

/// The first of `prefixes` (feature, release, hotfix) that `branch` begins with and has
/// something after, by its place, with what follows it.
pub(crate) fn under_prefix(prefixes: &[&str; 3], branch: &str) -> Option<(usize, String)> {
    prefixes.iter().enumerate().find_map(|(at, prefix)| {
        branch
            .strip_prefix(prefix)
            .filter(|rest| !rest.is_empty())
            .map(|rest| (at, rest.to_string()))
    })
}

/// One step of finishing a git flow branch, run by the interface through the app's own
/// writes.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum FinishStep {
    /// Switch to local branch `branch` (its short name).
    Switch {
        /// The short name of the local branch to switch to: one of the branches the finish
        /// merges the flow branch into, listed whether that merge is still to do or done.
        branch: String,
    },
    /// Merge `rev`, the flow branch's full reference name, into `into` (a short name), the
    /// branch HEAD is on by then: the merge is refused when it is not; always a merge
    /// commit.
    Merge {
        /// The flow branch's full reference name (`refs/heads/` and its short name).
        rev: String,
        /// The short name of the branch the merge goes into.
        into: String,
    },
    /// Make the annotated tag `name` on the commit `target` (the production branch's full
    /// reference name) resolves to when the step runs; `branch` is that branch's short name.
    Tag {
        /// The tag's name: the version tag prefix, then what follows the flow branch's
        /// prefix (`1.4.0`).
        name: String,
        /// The production branch's short name.
        branch: String,
        /// The production branch's full reference name, resolved when the step runs.
        target: String,
    },
    /// Delete the flow branch `branch` (its short name), once the core has checked it is
    /// merged everywhere it must be.
    Delete {
        /// The flow branch's short name.
        branch: String,
    },
}

/// What is left of finishing a git flow branch, worked out from the repository as it is
/// now: the settings, the references and which commit contains which. Nothing about a
/// finish in progress is kept anywhere else.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct FinishPlan {
    /// The kind of the branch.
    pub kind: FlowKind,
    /// What follows the branch's prefix: `1.4.0`, `login`.
    pub name: String,
    /// The branch's short name: `release/1.4.0`.
    pub branch: String,
    /// The production branch the settings name.
    pub production: String,
    /// The development branch the settings name.
    pub development: String,
    /// The tag a release or hotfix is finished with (the version tag prefix followed by
    /// its name), whether or not it exists; `None` for a feature.
    pub tag: Option<String>,
    /// What is left to do, in order.
    pub steps: Vec<FinishStep>,
    /// What is already done, in the order of the steps it stands for: `merged into main`,
    /// `tag 1.4.0 exists`.
    pub done: Vec<String>,
    /// Why none of the steps can run now; `None` when they can.
    pub refusal: Option<String>,
    /// What is said without refusing: a branch merged into that is behind its upstream.
    pub notes: Vec<String>,
}

/// The longest walk that decides whether a branch contains a flow branch's tip.
pub(crate) const CONTAINS_LIMIT: usize = 10_000;

/// Whether a branch contains a flow branch's tip, as a bounded walk tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Contains {
    /// The branch has every commit of the tip's.
    Yes,
    /// It does not, or the branch does not exist.
    No,
    /// The walk gave up; the branch's tip, for a write that must know.
    Unknown(ObjectId),
}

/// The plan for finishing `branch`: see [`FinishPlan`]. Refused with `NAME is not a
/// feature, release or hotfix branch.` when the settings are not complete (a branch they
/// name may be missing: the plan then says so as its refusal) or `branch` is no flow
/// branch; refused when `branch` does not exist. Starts no write.
///
/// It reads only what the finish touches, so its cost does not grow with the number of
/// branches: the settings; HEAD; the tips of `branch` and of the branches it is merged
/// into, and the one tag; the worktrees, for the branches it must name; the status (`git`
/// runs only as [`status::status`] says); and the upstream of each branch a listed merge
/// goes into, counted as the references read counts it ([`refs::upstream_counts`]).
pub fn finish_plan(repo: &Repo, git: &GitStatus, branch: &str) -> Result<FinishPlan> {
    let gix = repo.gix_for_read()?;
    let settings = read_settings(&gix);
    let flow = settings
        .as_ref()
        .filter(|flow| flow.state != FlowState::Incomplete)
        .ok_or_else(|| not_a_flow_branch(branch))?;
    let (kind, name) = is_branch_name(branch)
        .then(|| kind_by_prefix(flow, branch))
        .flatten()
        .ok_or_else(|| not_a_flow_branch(branch))?;
    let tip = local_tip(&gix, branch).ok_or_else(|| no_such_branch(branch))?;
    let head_state = head_state(&gix)?;
    let head = match &head_state {
        HeadState::Branch(name) => Some(name.as_str()),
        _ => None,
    };
    let rev = format!("refs/heads/{branch}");
    let tag = (kind != FlowKind::Feature).then(|| format!("{}{name}", flow.version_tag));

    let mut steps = Vec::new();
    let mut done = Vec::new();
    // Whether the switch to the production branch is listed: the switch to the
    // development branch then stays, wherever HEAD is.
    let mut switches_to_production = false;
    for (target, contains) in merged_into(&gix, flow, kind, tip, CONTAINS_LIMIT)? {
        // A walk that gives up lists the merge: Git then says there is nothing to merge.
        let merged = contains == Contains::Yes;
        let switch = FinishStep::Switch {
            branch: target.clone(),
        };
        let merge = FinishStep::Merge {
            rev: rev.clone(),
            into: target.clone(),
        };
        match &tag {
            Some(tag) if target == flow.production => {
                let tagged = tag_exists(&gix, tag);
                if (!merged || !tagged) && head != Some(target.as_str()) {
                    switches_to_production = true;
                    steps.push(switch);
                }
                if merged {
                    done.push(format!("merged into {target}"));
                } else {
                    steps.push(merge);
                }
                if tagged {
                    done.push(format!("tag {tag} exists"));
                } else {
                    steps.push(FinishStep::Tag {
                        name: tag.clone(),
                        branch: target.clone(),
                        target: format!("refs/heads/{target}"),
                    });
                }
            }
            _ => {
                // The development branch.
                if switches_to_production || head != Some(target.as_str()) {
                    steps.push(switch);
                }
                if merged {
                    done.push(format!("merged into {target}"));
                } else {
                    steps.push(merge);
                }
            }
        }
    }
    steps.push(FinishStep::Delete {
        branch: branch.to_string(),
    });

    let refusal = match &flow.state {
        FlowState::MissingBranch(missing) => Some(format!(
            "Git flow names a branch that does not exist: {missing}"
        )),
        _ => {
            let status = status::status(repo, git)?;
            stopped(&status)
                .or_else(|| {
                    tracked_changes(&status).then(|| "Commit or stash your changes first.".into())
                })
                .or_else(|| held_elsewhere(&gix, &steps, branch))
        }
    };

    let word = match kind {
        FlowKind::Feature => "feature",
        FlowKind::Release => "release",
        FlowKind::Hotfix => "hotfix",
    };
    let cache = gix.commit_graph_if_enabled().ok().flatten();
    let mut graph = gix.revision_graph::<Commit<u8>>(cache.as_ref());
    let notes = steps
        .iter()
        .filter_map(|step| match step {
            FinishStep::Merge { into, .. } => Some(into),
            _ => None,
        })
        .filter_map(|into| {
            let (upstream, behind) = behind_upstream(&gix, &mut graph, into)?;
            let commits = if behind == 1 { "commit" } else { "commits" };
            Some(format!(
                "{into} is {behind} {commits} behind {upstream}. Pull it first, or the {word} is \
                 merged into an old {into}."
            ))
        })
        .collect();

    Ok(FinishPlan {
        kind,
        name,
        branch: branch.to_string(),
        production: flow.production.clone(),
        development: flow.development.clone(),
        tag,
        steps,
        done,
        refusal,
        notes,
    })
}

/// The refusal of a branch that has no finish plan and is no branch the flow delete
/// deletes.
pub(crate) fn not_a_flow_branch(branch: &str) -> CoreError {
    refused(format!(
        "{branch} is not a feature, release or hotfix branch."
    ))
}

/// The settings as the references read reads them, a branch counted as existing when its
/// local reference does: for a write that reads them inside its turn.
pub(crate) fn read_settings(gix: &gix::Repository) -> Option<Flow> {
    read(gix, |name| {
        gix.try_find_reference(format!("refs/heads/{name}").as_str())
            .ok()
            .flatten()
            .is_some()
    })
}

/// The branches a branch of `kind` is merged into when it is finished, in the order the
/// finish merges it: the development branch for a feature; the production branch, then
/// the development branch, for a release or hotfix.
pub(crate) fn targets(flow: &Flow, kind: FlowKind) -> Vec<&str> {
    match kind {
        FlowKind::Feature => vec![flow.development.as_str()],
        FlowKind::Release | FlowKind::Hotfix => {
            vec![flow.production.as_str(), flow.development.as_str()]
        }
    }
}

/// Each branch of [`targets`], in order, with whether it contains the commit `tip`: the
/// one reading of "merged" of both the finish plan and the flow delete. A branch contains
/// `tip` when a walk of at most `limit` commits (the callers pass [`CONTAINS_LIMIT`])
/// finds no commit of `tip`'s that the branch lacks; a branch that does not exist does
/// not; a walk that gives up does not tell.
pub(crate) fn merged_into(
    gix: &gix::Repository,
    flow: &Flow,
    kind: FlowKind,
    tip: ObjectId,
    limit: usize,
) -> Result<Vec<(String, Contains)>> {
    let cache = gix.commit_graph_if_enabled().ok().flatten();
    let mut graph = gix.revision_graph::<Commit<u8>>(cache.as_ref());
    let limits = WalkLimits {
        commits: Some(limit),
        stop_at_missing: true,
    };
    targets(flow, kind)
        .into_iter()
        .map(|target| {
            let contains = match local_tip(gix, target) {
                Some(at) => {
                    let found = walk(&mut graph, tip, at, limits)?;
                    if found.gave_up {
                        Contains::Unknown(at)
                    } else if found.ahead == 0 {
                        Contains::Yes
                    } else {
                        Contains::No
                    }
                }
                None => Contains::No,
            };
            Ok((target.to_string(), contains))
        })
        .collect()
}

/// The commit local branch `name` points at, when it exists and leads to one.
pub(crate) fn local_tip(gix: &gix::Repository, name: &str) -> Option<ObjectId> {
    let mut reference = gix
        .try_find_reference(format!("refs/heads/{name}").as_str())
        .ok()??;
    reference.peel_to_id().ok().map(|id| id.detach())
}

/// Local branch `name`'s upstream and how many commits it is behind it, when it is behind:
/// the numbers the references read shows for the branch ([`refs::upstream_counts`]).
fn behind_upstream(
    gix: &gix::Repository,
    graph: &mut gix::revwalk::Graph<'_, '_, Commit<u8>>,
    name: &str,
) -> Option<(String, u32)> {
    let id = local_tip(gix, name)?;
    let full = gix::refs::FullName::try_from(format!("refs/heads/{name}")).ok()?;
    let settings = refs::upstream_settings(gix, name.as_bytes().as_bstr());
    match refs::upstream_counts(gix, graph, full.as_ref(), &settings, id) {
        (Some(upstream), _, behind) if behind > 0 => Some((upstream, behind)),
        _ => None,
    }
}

/// Whether tag `name` exists.
fn tag_exists(gix: &gix::Repository, name: &str) -> bool {
    gix.try_find_reference(format!("refs/tags/{name}").as_str())
        .ok()
        .flatten()
        .is_some()
}

/// Whether `status` has changes to tracked files: staged, unstaged other than untracked
/// files, or conflicted. Ignored files are not in it.
fn tracked_changes(status: &status::Status) -> bool {
    !status.staged.is_empty()
        || !status.conflicted.is_empty()
        || status
            .unstaged
            .iter()
            .any(|change| change.kind != ChangeKind::Untracked)
}

/// The refusal for the first branch, in step order, that another worktree holds: a branch
/// a listed switch names, then the flow branch itself.
fn held_elsewhere(gix: &gix::Repository, steps: &[FinishStep], branch: &str) -> Option<String> {
    steps
        .iter()
        .filter_map(|step| match step {
            FinishStep::Switch { branch } => Some(branch.as_str()),
            _ => None,
        })
        .chain([branch])
        .find_map(|name| {
            worktrees::holding(gix, name)
                .filter(|w| !w.info.is_current)
                .map(|w| checked_out_in(name, &w.info.path))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(state: FlowState) -> Flow {
        Flow {
            production: "main".into(),
            development: "develop".into(),
            feature: "feature/".into(),
            release: "release/".into(),
            hotfix: "hotfix/".into(),
            version_tag: String::new(),
            state,
        }
    }

    #[test]
    fn kind_of_a_flow_branch_is_its_prefix_and_what_follows() {
        let ready = flow(FlowState::Ready);
        assert_eq!(
            kind_of(&ready, "feature/login"),
            Some((FlowKind::Feature, "login".into()))
        );
        assert_eq!(kind_of(&ready, "feature/"), None);
        assert_eq!(
            kind_of(&ready, "feature/a/b"),
            Some((FlowKind::Feature, "a/b".into()))
        );
        assert_eq!(
            kind_of(&ready, "release/1.0"),
            Some((FlowKind::Release, "1.0".into()))
        );
        assert_eq!(
            kind_of(&ready, "hotfix/x"),
            Some((FlowKind::Hotfix, "x".into()))
        );
        assert_eq!(kind_of(&ready, "main"), None);
    }

    #[test]
    fn kind_of_never_names_the_production_or_the_development_branch() {
        let ready = Flow {
            production: "release/prod".into(),
            development: "feature/next".into(),
            ..flow(FlowState::Ready)
        };
        assert_eq!(kind_of(&ready, "release/prod"), None);
        assert_eq!(kind_of(&ready, "feature/next"), None);
        assert_eq!(
            kind_of(&ready, "release/1.0"),
            Some((FlowKind::Release, "1.0".into()))
        );
    }

    #[test]
    fn kind_of_is_none_when_the_flow_is_not_ready() {
        for state in [
            FlowState::Incomplete,
            FlowState::MissingBranch("develop".into()),
        ] {
            assert_eq!(kind_of(&flow(state), "feature/login"), None);
        }
    }
}

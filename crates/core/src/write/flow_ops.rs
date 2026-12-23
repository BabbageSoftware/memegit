//! Setting up git flow: its settings (`gitflow.*`) written to the repository's own
//! configuration, one `git config` per key, as one step; and the delete that ends a
//! finish, which first checks the branch is merged everywhere git flow merges it. The
//! `git flow` command line is never run.
//!
//! Every branch name and prefix comes from the interface and is checked in-process
//! before any Git command runs; each value is passed after `--`, so none can be read as
//! an option.

use serde::Deserialize;

use crate::read::flow::{self, kind_of};
use crate::repo::{is_branch_name, is_tag_name};
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::{delete_branch, has_ref};
use crate::write::history_ops::refused;
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{HeadState, Result};

/// The git flow settings the person chose: the two branches and the prefixes.
#[derive(Deserialize, specta::Type, Clone, Debug)]
pub struct FlowSettings {
    /// The production branch (`gitflow.branch.master`): a local branch that exists.
    pub production: String,
    /// The development branch (`gitflow.branch.develop`): a local branch that exists.
    pub development: String,
    /// The prefix of feature branches (`gitflow.prefix.feature`).
    pub feature: String,
    /// The prefix of release branches (`gitflow.prefix.release`).
    pub release: String,
    /// The prefix of hotfix branches (`gitflow.prefix.hotfix`).
    pub hotfix: String,
    /// The prefix of version tags (`gitflow.prefix.versiontag`); may be empty.
    pub version_tag: String,
}

/// The keys the `git flow` command line expects that the app does not ask for, with its
/// defaults: written only when unset in every scope.
const UNASKED: [(&str, &str); 2] = [("bugfix", "bugfix/"), ("support", "support/")];

impl RepoWriter {
    /// Writes `settings` to the repository's own configuration as git flow's keys, in the
    /// order `gitflow.branch.master`, `gitflow.branch.develop`, then the feature,
    /// release, hotfix and version tag prefixes, each replacing every value it had; then
    /// `gitflow.prefix.bugfix` and `gitflow.prefix.support` with the command line's
    /// defaults, each only when unset in every scope. One step, which cannot be undone.
    ///
    /// Refused before any Git command runs: a repository with no commits; the same branch
    /// twice; a branch that is not a local branch that exists; a prefix that is empty,
    /// cannot begin a branch name, or begins with another (or is begun by one); a version
    /// tag prefix that cannot begin a tag name.
    pub async fn flow_setup(&self, settings: &FlowSettings) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::FlowSetup,
            args: StepArgs::None,
        };
        self.step(spec, async |turn| {
            check(turn, settings)?;
            let unset = unset_keys(turn)?;
            let values = [
                ("gitflow.branch.master", settings.production.as_str()),
                ("gitflow.branch.develop", settings.development.as_str()),
                ("gitflow.prefix.feature", settings.feature.as_str()),
                ("gitflow.prefix.release", settings.release.as_str()),
                ("gitflow.prefix.hotfix", settings.hotfix.as_str()),
                ("gitflow.prefix.versiontag", settings.version_tag.as_str()),
            ];
            let defaults = unset.iter().map(|(key, value)| (key.as_str(), *value));
            for (key, value) in values.into_iter().chain(defaults) {
                turn.run(GitCmd::new([
                    "config",
                    "--local",
                    "--replace-all",
                    "--",
                    key,
                    value,
                ]))
                .await?;
            }
            Ok(())
        })
        .await
    }
}

impl RepoWriter {
    /// Deletes the feature, release or hotfix branch `branch` at the end of a finish: a
    /// step, `Delete branch NAME`, with the record and undo of [`RepoWriter::branch_delete`].
    /// Inside the turn, before any Git command runs, the settings are read and the branch
    /// is refused when it is no flow branch, or when a branch it must be merged into (the
    /// development branch; for a release or hotfix the production branch first) does not
    /// contain its tip: `NAME is not merged into TARGET yet.` Then every check of
    /// [`RepoWriter::branch_delete`], then a forced delete: Git's own check compares the
    /// branch with its upstream, which is not the question here.
    pub async fn flow_delete(&self, branch: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::BranchDelete,
            args: StepArgs::Delete {
                name: branch.into(),
                force: true,
            },
        };
        self.step(spec, async |turn| {
            check_merged(turn, branch)?;
            delete_branch(turn, branch, true).await
        })
        .await
    }
}

/// Refuses `branch` when it is no flow branch under the settings as they are now, or a
/// branch it must be merged into does not contain its tip. A branch that does not exist
/// is left to [`delete_branch`]'s own refusal.
fn check_merged(turn: &WriteTurn<'_>, branch: &str) -> Result<()> {
    let gix = turn.repo().gix_for_read()?;
    let settings = flow::read_settings(&gix);
    let Some((flow, kind)) = settings.as_ref().and_then(|settings| {
        is_branch_name(branch)
            .then(|| kind_of(settings, branch))
            .flatten()
            .map(|(kind, _)| (settings, kind))
    }) else {
        return Err(flow::not_a_flow_branch(branch));
    };
    let Some(tip) = flow::local_tip(&gix, branch) else {
        return Ok(());
    };
    match flow::merged_into(&gix, flow, kind, tip)?
        .into_iter()
        .find(|(_, merged)| !merged)
    {
        Some((target, _)) => Err(refused(format!(
            "{branch} is not merged into {target} yet."
        ))),
        None => Ok(()),
    }
}

/// Refuses `settings`, in the order the interface shows the reasons, or a repository
/// with no commits.
fn check(turn: &WriteTurn<'_>, settings: &FlowSettings) -> Result<()> {
    if matches!(turn.repo().head()?, HeadState::Unborn(_)) {
        return Err(refused("Make a first commit before setting up git flow."));
    }
    if settings.production == settings.development {
        return Err(refused(
            "The production and development branches must be two different branches.",
        ));
    }
    for branch in [&settings.production, &settings.development] {
        if !is_branch_name(branch) || !has_ref(turn.repo(), &format!("refs/heads/{branch}")) {
            return Err(refused(format!("There is no branch named “{branch}”.")));
        }
    }
    let prefixes = [
        ("feature", &settings.feature),
        ("release", &settings.release),
        ("hotfix", &settings.hotfix),
    ];
    for (kind, prefix) in prefixes {
        if prefix.is_empty() || !is_branch_name(&format!("{prefix}x")) {
            return Err(refused(format!(
                "“{prefix}” cannot be the prefix of {kind} branches."
            )));
        }
    }
    for (i, (a, first)) in prefixes.iter().enumerate() {
        for (b, second) in &prefixes[i + 1..] {
            if first.starts_with(second.as_str()) || second.starts_with(first.as_str()) {
                return Err(refused(format!(
                    "The {a} and {b} prefixes overlap: one begins with the other."
                )));
            }
        }
    }
    let tag = &settings.version_tag;
    if !tag.is_empty() && !is_tag_name(&format!("{tag}1")) {
        return Err(refused(format!("“{tag}” cannot begin a tag name.")));
    }
    Ok(())
}

/// The keys of [`UNASKED`] unset in every scope, with their defaults, read in-process.
fn unset_keys(turn: &WriteTurn<'_>) -> Result<Vec<(String, &'static str)>> {
    let gix = turn.repo().gix_for_read()?;
    let config = gix.config_snapshot();
    let plumbing = config.plumbing();
    Ok(UNASKED
        .into_iter()
        .filter(|(key, _)| {
            plumbing
                .string_by("gitflow", Some("prefix".into()), key)
                .is_none()
        })
        .map(|(key, value)| (format!("gitflow.prefix.{key}"), value))
        .collect())
}

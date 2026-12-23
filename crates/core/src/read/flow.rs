//! Git flow's settings (`gitflow.*`), read in-process from the repository's
//! configuration, every scope, last value winning as the `git flow` tool reads them; and
//! what kind of git flow branch a branch is.

use gix::bstr::ByteSlice;
use serde::{Deserialize, Serialize};

use super::lossy;
use crate::repo::{is_branch_name, is_tag_name};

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
    /// Both branches are set, differ and exist; the feature, release and hotfix prefixes
    /// are set, none begins with another; every name and prefix can be a reference name
    /// Git cannot read as an option.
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
    Feature,
    Release,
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

    let prefixes = [&feature, &release, &hotfix];
    let prefixes_valid = prefixes
        .iter()
        .all(|p| !p.is_empty() && is_branch_name(&format!("{p}x")))
        && prefixes.iter().enumerate().all(|(i, p)| {
            prefixes
                .iter()
                .enumerate()
                .all(|(j, q)| i == j || !p.starts_with(q.as_str()))
        });
    let valid = text
        && is_branch_name(&production)
        && is_branch_name(&development)
        && production != development
        && prefixes_valid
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
    [
        (FlowKind::Feature, &flow.feature),
        (FlowKind::Release, &flow.release),
        (FlowKind::Hotfix, &flow.hotfix),
    ]
    .into_iter()
    .find_map(|(kind, prefix)| {
        branch
            .strip_prefix(prefix.as_str())
            .filter(|rest| !rest.is_empty())
            .map(|rest| (kind, rest.to_string()))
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
    fn kind_of_is_none_when_the_flow_is_not_ready() {
        for state in [
            FlowState::Incomplete,
            FlowState::MissingBranch("develop".into()),
        ] {
            assert_eq!(kind_of(&flow(state), "feature/login"), None);
        }
    }
}

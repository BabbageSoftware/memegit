//! A local branch's upstream, validated before any of it is used,
//! and the remote a branch's pull requests and first push default to. Read in-process
//! from the configuration, never by a Git command.
//!
//! `branch.<b>.remote` and `branch.<b>.merge` are untrusted input: the remote counts only
//! when it is, byte for byte, one of the configured remotes' names that may reach Git
//! ([`is_usable_remote`](super::refs::is_usable_remote): not empty, not starting with `-`, not `.`), or exactly `.` for an
//! upstream in this repository; the merge value only when it is `refs/heads/NAME` with a
//! valid NAME, set once ([`upstream_branch`]). Anything else means "no upstream", and
//! nothing of the raw values is returned.

use gix::bstr::ByteSlice;

use super::refs::{
    UpstreamSettings, active_remote, carried_remote, remote_names, upstream_branch,
    upstream_settings,
};
use crate::{Repo, Result};

/// Where a local branch's upstream is, once validated.
#[derive(serde::Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum Upstream {
    /// A branch on a configured remote: `remote` is its listed name, `branch` the branch's
    /// name on that remote (without `refs/heads/`).
    Remote {
        /// The remote's name, one of the configured remotes' names.
        remote: String,
        /// The branch's name on that remote, without `refs/heads/`.
        branch: String,
    },
    /// A branch of this repository (`branch.<b>.remote` is `.`); `branch` is its short
    /// name.
    Local {
        /// The local branch's short name.
        branch: String,
    },
}

/// The validated upstream of a local branch; `None` when unset or invalid.
pub fn upstream_of(repo: &Repo, local: &str) -> Result<Option<Upstream>> {
    let gix = repo.gix_for_read()?;
    Ok(validated(&gix, local))
}

/// Whether local branch `local` has either upstream setting (`branch.<b>.remote` or
/// `.merge`) in its configuration, valid or not: a push that sets the upstream would
/// rewrite it, so one is set only when this is false.
pub fn upstream_configured(repo: &Repo, local: &str) -> Result<bool> {
    let gix = repo.gix_for_read()?;
    Ok(upstream_settings(&gix, local.as_bytes().as_bstr()).configured())
}

/// The remote a branch's pull requests and first push default to: its upstream's remote when that is a remote, else the active remote.
///
/// `local`: the branch, or `None` for none (a detached HEAD); the active remote is then
/// the answer. `None` when the repository has no remote that can be active.
pub fn home_remote(repo: &Repo, local: Option<&str>) -> Result<Option<String>> {
    Ok(home_remote_in(&repo.gix_for_read()?, local))
}

/// [`home_remote`] on an open handle.
pub(crate) fn home_remote_in(gix: &gix::Repository, local: Option<&str>) -> Option<String> {
    if let Some(Upstream::Remote { remote, .. }) = local.and_then(|l| validated(gix, l)) {
        return Some(remote);
    }
    active_remote(gix, &remote_names(gix))
}

/// [`upstream_of`] on an open handle.
pub(crate) fn validated(gix: &gix::Repository, local: &str) -> Option<Upstream> {
    let name = local.as_bytes().as_bstr();
    validated_with(
        &upstream_settings(gix, name),
        upstream_branch(gix, name),
        &remote_names(gix),
    )
}

/// [`validated`] from what a caller already read: the branch's `settings`, its
/// [`upstream_branch`], and the configured remotes' `remote_names`; the references read
/// validates each branch once with it. The remote counts when [`carried_remote`] carries
/// it (`.`, or a listed name that may reach Git).
pub(crate) fn validated_with(
    settings: &UpstreamSettings,
    branch: Option<String>,
    remote_names: &[String],
) -> Option<Upstream> {
    if !settings.remote_is_text {
        return None;
    }
    let branch = branch?;
    let remote = carried_remote(settings, remote_names)?;
    Some(if remote == "." {
        Upstream::Local { branch }
    } else {
        Upstream::Remote { remote, branch }
    })
}

//! Renaming a remote, changing its address and removing it, and the look the removal
//! dialog takes at a remote.
//!
//! Each write is one step in one write turn. Inside the turn the remote's name must be,
//! byte for byte, one of the names `git remote` lists, must not start with `-`, and must
//! be set up in this repository's own configuration file only (Git renames, changes and
//! removes nothing set up elsewhere, and says the remote does not exist). Names and
//! addresses reach Git after `--`. The rest of the configuration (the active remote, the
//! fetch settings, the branches' upstreams) is read in-process from a handle opened anew
//! in the turn, and only compared.
//!
//! - Rename (`git remote rename`): the remote's branches and every upstream naming it
//!   follow; so does the active remote. Refused when Git would leave the branches where
//!   they are (a fetch setting written by hand), and when branches already sit where they
//!   would go.
//! - Change address (`git remote set-url`): only an address [`GithubRemote::parse`]
//!   accepts, stored as it stores it; the push address is never touched.
//! - Remove (`git remote remove`): compared first with the dialog's [`look`], taken again
//!   in the turn; refused with [`STALE`] when they differ. When `perseus.activeRemote`
//!   names the remote, the key goes too, so the next remote by the usual rule is active.

use std::collections::BTreeSet;

use gix::ObjectId;
use gix::bstr::ByteSlice;
use serde::{Deserialize, Serialize};

use crate::read::lossy;
use crate::steps::StepKind;
use crate::steps::refs::local_config;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::history_ops::refused;
use crate::write::remote_ops::{
    ACTIVE_REMOTE_KEY, GithubRemote, active_remote, check_remote_name, choose_active_remote,
    is_remote_name, kept_remote, may_hold_a_secret, remote_names,
};
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{Repo, Result};

/// The refusal of a removal whose confirmation no longer describes the remote.
pub const STALE: &str = "The remote changed since you confirmed. Open the dialog again.";

/// What a removal takes away, from a look at a remote made when the dialog opens; the
/// removal is given it back and refuses when the remote changed since.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Debug)]
pub struct RemoteLook {
    /// Its branches that leave the list: the remote-tracking references `git remote
    /// remove` deletes (those its fetch settings write to and no other remote's do),
    /// symbolic ones (`origin/HEAD`) not counted.
    pub branches: u32,
    /// The local branches whose upstream (or push remote) is on it, by name; their
    /// settings for it go with it. Their names are as the configuration has them.
    pub tracking: Vec<String>,
    /// It is the active remote.
    pub active: bool,
    /// When it is the active remote: the remote active once it is gone, by the usual
    /// rule; `None` when no remote is left, and when it is not the active one.
    pub next_active: Option<String>,
    /// The removal can be undone: GitPerseus can keep everything its undo puts back (see
    /// [`kept_settings`](crate::steps::remotes::kept_settings)). False when a setting of
    /// the remote, or one Git removes with it, may hold a password or token or is not
    /// text, and for a name outside GitPerseus's name rule. The dialog then says so.
    pub undoable: bool,
    /// The repository's own `remote.pushDefault` names it, byte for byte (as the undo's
    /// record decides, see [`kept_settings`](crate::steps::remotes::kept_settings)): Git
    /// removes that setting with it. The value is only compared, never shown or passed on.
    #[serde(default)]
    #[specta(optional)]
    pub push_default: bool,
    /// Identifies the set of references that go, to tell a different set with the same
    /// count. Compared only within one run of the app (look, then the press).
    pub digest: String,
}

/// Looks at remote `name` (byte for byte as configured): what removing it takes away.
/// In-process reads only; takes no write turn.
pub fn look(repo: &Repo, name: &str) -> Result<RemoteLook> {
    look_at(repo, &repo.gix_for_read()?, name)
}

/// [`look`], through the handle `gix` of `repo`.
fn look_at(repo: &Repo, gix: &gix::Repository, name: &str) -> Result<RemoteLook> {
    use std::hash::{Hash, Hasher};
    let removed = removed_refs(gix, name)?;
    let branches = removed
        .iter()
        .filter(|(_, target)| matches!(target, RefTarget::Id(_)))
        .count();
    let mut names: Vec<&str> = removed.iter().map(|(full, _)| full.as_str()).collect();
    names.sort_unstable();
    let mut hasher = std::hash::DefaultHasher::new();
    names.hash(&mut hasher);
    let remotes = crate::read::refs::remote_names(gix);
    let active = crate::read::refs::active_remote(gix, &remotes).as_deref() == Some(name);
    let next_active = if active {
        let others: Vec<String> = remotes.into_iter().filter(|r| r != name).collect();
        choose_active_remote(crate::read::refs::chosen_remote(gix).as_deref(), &others)
    } else {
        None
    };
    Ok(RemoteLook {
        branches: u32::try_from(branches).unwrap_or(u32::MAX),
        tracking: tracking(gix, name)?,
        active,
        next_active,
        // Every reason the step would be filed as not undoable that is known before the
        // press: none in this repository now (an operation in progress, a sparse checkout
        // or split index), and what its record could not keep. A record that cannot be
        // made at the press refuses the removal instead.
        undoable: crate::steps::engine::no_undo_here_in(repo, gix).is_none()
            && crate::steps::remotes::kept_settings(gix, name)?.is_ok(),
        push_default: push_default_names(gix, name)?,
        digest: format!("{}:{:016x}", names.len(), hasher.finish()),
    })
}

/// Whether a `remote.pushDefault` of the repository's own configuration names remote
/// `name`, byte for byte (a value that is text), as `git remote remove` and the undo's
/// record ([`kept_settings`](crate::steps::remotes::kept_settings)) take it.
fn push_default_names(gix: &gix::Repository, name: &str) -> Result<bool> {
    Ok(local_config(gix, |section, sub| {
        section.eq_ignore_ascii_case(b"remote") && sub.is_none()
    })?
    .iter()
    .any(|s| {
        s.var.eq_ignore_ascii_case("pushdefault") && s.text && s.value.as_deref() == Some(name)
    }))
}

/// What a remote-tracking reference points at.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RefTarget {
    /// A direct reference, by the object it points at: counted as one of the remote's
    /// branches in the look.
    Id(ObjectId),
    /// A symbolic reference, by the full name it points at.
    Symbolic(String),
}

/// The references under `refs/remotes/` that `git remote remove <name>` deletes, by full
/// name in name order, with their targets: each that a fetch setting (`remote.<name>.fetch`)
/// of the remote writes to and none of another remote's does, as Git decides.
pub(crate) fn removed_refs(gix: &gix::Repository, name: &str) -> Result<Vec<(String, RefTarget)>> {
    let failed = |e: &dyn std::fmt::Display| {
        crate::read::read_error("Could not read the remote branches.", e)
    };
    let own = fetch_destinations(gix, name);
    if own.is_empty() {
        return Ok(Vec::new());
    }
    let others: Vec<String> = crate::read::refs::remote_names(gix)
        .into_iter()
        .filter(|r| r != name)
        .flat_map(|r| fetch_destinations(gix, &r))
        .collect();
    let platform = gix.references().map_err(|e| failed(&e))?;
    let mut out = Vec::new();
    for reference in platform.remote_branches().map_err(|e| failed(&e))? {
        let reference = reference.map_err(|e| failed(&e))?;
        let full = lossy(reference.name().as_bstr());
        let matched = |patterns: &[String]| patterns.iter().any(|p| glob_matches(p, &full));
        if !matched(&own) || matched(&others) {
            continue;
        }
        let target = match reference.target().try_id() {
            Some(id) => RefTarget::Id(id.to_owned()),
            None => match reference.target().try_name() {
                Some(to) => RefTarget::Symbolic(lossy(to.as_bstr())),
                None => continue,
            },
        };
        out.push((full, target));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// The destinations of remote `name`'s fetch settings, in every configuration file, as
/// Git reads them: a leading `+` taken off; negative settings and those without a
/// destination skipped.
fn fetch_destinations(gix: &gix::Repository, name: &str) -> Vec<String> {
    let config = gix.config_snapshot();
    config
        .plumbing()
        .strings_by("remote", Some(name.as_bytes().as_bstr()), "fetch")
        .unwrap_or_default()
        .iter()
        .filter_map(|spec| {
            let spec = lossy(spec.as_ref());
            let spec = spec.strip_prefix('+').unwrap_or(&spec).to_string();
            if spec.starts_with('^') {
                return None;
            }
            let (_, dst) = spec.split_once(':')?;
            (!dst.is_empty()).then(|| dst.to_string())
        })
        .collect()
}

/// Whether `refname` matches a refspec side `pattern`: exactly, or around its one `*`.
fn glob_matches(pattern: &str, refname: &str) -> bool {
    match pattern.split_once('*') {
        Some((before, after)) => {
            refname.len() >= before.len() + after.len()
                && refname.starts_with(before)
                && refname.ends_with(after)
        }
        None => pattern == refname,
    }
}

/// The local branches whose `branch.<b>.remote` or `.pushRemote` is `name`, byte for byte,
/// in this repository's own configuration file (the only one Git changes), sorted.
fn tracking(gix: &gix::Repository, name: &str) -> Result<Vec<String>> {
    let settings = local_config(gix, |section, sub| {
        section.eq_ignore_ascii_case(b"branch") && sub.is_some()
    })?;
    let names: BTreeSet<String> = settings
        .iter()
        .filter(|s| {
            (s.var.eq_ignore_ascii_case("remote") || s.var.eq_ignore_ascii_case("pushRemote"))
                && s.value.as_deref() == Some(name)
        })
        .filter_map(|s| s.sub.as_deref().map(|b| lossy(b.as_bstr())))
        .collect();
    Ok(names.into_iter().collect())
}

/// Whether any reference exists under `refs/remotes/<name>/`.
pub(crate) fn has_branches_under(gix: &gix::Repository, name: &str) -> Result<bool> {
    let failed = |e: &dyn std::fmt::Display| {
        crate::read::read_error("Could not read the remote branches.", e)
    };
    let prefix = format!("refs/remotes/{name}/");
    let platform = gix.references().map_err(|e| failed(&e))?;
    for reference in platform.remote_branches().map_err(|e| failed(&e))? {
        let reference = reference.map_err(|e| failed(&e))?;
        if reference.name().as_bstr().starts_with(prefix.as_bytes()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Whether `git remote rename` moves remote `name`'s branches: each of its fetch settings
/// writes under `refs/remotes/<name>/` (Git leaves any other as it is, with a warning, and
/// moves nothing when none does), and with none it has no branches to move.
pub(crate) fn branches_follow_a_rename(gix: &gix::Repository, name: &str) -> Result<bool> {
    let config = gix.config_snapshot();
    let specs = config
        .plumbing()
        .strings_by("remote", Some(name.as_bytes().as_bstr()), "fetch")
        .unwrap_or_default();
    let usual = format!(":refs/remotes/{name}/");
    if specs.is_empty() {
        return Ok(!has_branches_under(gix, name)?);
    }
    Ok(specs
        .iter()
        .all(|spec| lossy(spec.as_ref()).contains(&usual)))
}

/// `name` as a sentence shows it: as given when inside the remote-name rule, else `that
/// remote` (a name set up by hand could hold anything).
pub(crate) fn shown(name: &str) -> String {
    if is_remote_name(name) {
        name.to_string()
    } else {
        "that remote".into()
    }
}

/// Refuses, before Git writes anything, unless remote `name` is one `git remote` lists
/// (byte for byte), does not start with `-`, and is set up in this repository's own
/// configuration file and nowhere else; the configured remotes, from `git remote`.
async fn configured(turn: &WriteTurn<'_>, name: &str) -> Result<Vec<String>> {
    let remotes = remote_names(turn, &CancelToken::new()).await?;
    configured_in(&turn.repo().gix_for_read()?, remotes, name)
}

/// Refuses unless `name` is, byte for byte, one of the configured `remotes` (from `git
/// remote`), and when it starts with `-` (configured, but Git could read it as an option).
/// A name that could hold a secret ([`may_hold_a_secret`]) is not quoted in the refusal.
pub(crate) fn refuse_unconfigured(remotes: &[String], name: &str) -> Result<()> {
    let secret = may_hold_a_secret(name);
    if !remotes.iter().any(|r| r == name) {
        return Err(refused(if secret {
            "There is no remote with that name.".into()
        } else {
            format!("There is no remote named {name:?}.")
        }));
    }
    if name.starts_with('-') {
        return Err(refused(if secret {
            "That remote cannot be used: its name starts with \"-\".".into()
        } else {
            format!("The remote {name:?} cannot be used: its name starts with \"-\".")
        }));
    }
    Ok(())
}

/// [`configured`], given the configured `remotes` (from `git remote`) and reading the
/// settings through the handle `gix`.
fn configured_in(gix: &gix::Repository, remotes: Vec<String>, name: &str) -> Result<Vec<String>> {
    refuse_unconfigured(&remotes, name)?;
    let config = gix.config_snapshot();
    let (mut own, mut elsewhere) = (false, false);
    if let Some(sections) = config
        .plumbing()
        .sections_by_name_and_filter("remote", |_| true)
    {
        for section in sections {
            if section.header().subsection_name() != Some(name.as_bytes().as_bstr()) {
                continue;
            }
            let meta = section.meta();
            if meta.source == gix::config::Source::Local && meta.level == 0 {
                own = true;
            } else {
                elsewhere = true;
            }
        }
    }
    if !own || elsewhere {
        return Err(refused(if may_hold_a_secret(name) {
            "That remote is set up outside this repository's own settings; GitPerseus changes \
             only this repository's."
                .into()
        } else {
            format!(
                "The remote {name:?} is set up outside this repository's own settings; \
                 GitPerseus changes only this repository's."
            )
        }));
    }
    Ok(remotes)
}

impl RepoWriter {
    /// Renames remote `old` to `new` (`git remote rename`): its branches (`old/main`
    /// becomes `new/main`) and every branch's upstream and push remote naming it follow.
    /// When it was the active remote it stays the active one under its new name, and a
    /// rename never makes another remote active (`perseus.activeRemote` is written when
    /// either would happen otherwise).
    ///
    /// Refused before Git writes anything for a remote that is not configured as
    /// [`configured`] says; an unchanged name; a name that differs only in letter case
    /// (Git half-renames it); a new name `remote_add` would refuse (outside the rule, or
    /// taken in any letter case); a remote whose branches Git would not move (a fetch
    /// setting written by hand); and when branches already exist under
    /// `refs/remotes/<new>/` (Git would stop part-way).
    pub async fn remote_rename(&self, old: &str, new: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::RemoteRename,
            args: StepArgs::RemoteRename {
                old: kept_remote(old),
                new: kept_remote(new),
            },
        };
        self.step(spec, async |turn| {
            let remotes = configured(turn, old).await?;
            if new == old {
                return Err(refused("The name is unchanged."));
            }
            if is_remote_name(new) && new.eq_ignore_ascii_case(old) {
                return Err(refused(format!(
                    "{new:?} differs from {old:?} only in letter case, which Git cannot \
                     rename a remote to. Choose another name."
                )));
            }
            check_remote_name(turn, new).await?;
            let gix = turn.repo().gix_for_read()?;
            let old_shown = shown(old);
            if !branches_follow_a_rename(&gix, old)? {
                return Err(refused(format!(
                    "The branches of {old_shown} would not follow the rename: its fetch \
                     setting (remote.{old_shown}.fetch) was changed by hand, and Git renames \
                     only the usual one. Rename it with git remote rename."
                )));
            }
            if has_branches_under(&gix, new)? {
                return Err(refused(format!(
                    "There are branches under refs/remotes/{new}/ already; the branches of \
                     {old_shown} cannot move there."
                )));
            }
            // The active remote, followed: written when the key named the old name, or
            // when the rename alone would make another remote active.
            let chosen = crate::read::refs::chosen_remote(&gix);
            let target = active_remote(turn, &remotes)?.map(|active| {
                if active == old {
                    new.to_string()
                } else {
                    active
                }
            });
            let renamed: Vec<String> = remotes
                .iter()
                .map(|r| if r == old { new.to_string() } else { r.clone() })
                .collect();
            let after = choose_active_remote(chosen.as_deref(), &renamed);
            turn.run(GitCmd::new(["remote", "rename", "--", old, new]))
                .await?;
            if let Some(target) = target
                && (chosen.as_deref() == Some(old) || after.as_ref() != Some(&target))
            {
                turn.run(GitCmd::new([
                    "config",
                    "--local",
                    "--replace-all",
                    "--",
                    ACTIVE_REMOTE_KEY,
                    target.as_str(),
                ]))
                .await?;
            }
            Ok(())
        })
        .await
    }

    /// Points remote `name` at `address` (`git remote set-url`): only an address
    /// [`GithubRemote::parse`] accepts, stored in the form it gives. Nothing is fetched,
    /// and a separate push address (`remote.<name>.pushurl`) is left as it is.
    ///
    /// Refused before Git writes anything for an address the parser refuses (in its
    /// words, which never repeat the address), a remote that is not configured as
    /// [`configured`] says, a remote with more than one address (Git refuses to choose),
    /// and an unchanged address.
    pub async fn remote_set_address(&self, name: &str, address: &str) -> Result<()> {
        let remote = GithubRemote::parse(address);
        let spec = StepSpec {
            kind: StepKind::RemoteSetAddress,
            args: StepArgs::Remote {
                name: kept_remote(name),
            },
        };
        self.step(spec, async |turn| {
            let remote = remote?;
            configured(turn, name).await?;
            let gix = turn.repo().gix_for_read()?;
            let urls: Vec<Option<String>> = local_config(&gix, |section, sub| {
                section.eq_ignore_ascii_case(b"remote") && sub == Some(name.as_bytes())
            })?
            .into_iter()
            .filter(|s| s.var.eq_ignore_ascii_case("url"))
            .map(|s| s.value)
            .collect();
            if urls.len() > 1 {
                return Err(refused(format!(
                    "The remote {:?} has more than one address; GitPerseus changes only a remote \
                     with one.",
                    shown(name)
                )));
            }
            if urls.first().and_then(|u| u.as_deref()) == Some(remote.url.as_str()) {
                return Err(refused("The address is unchanged."));
            }
            turn.run(GitCmd::new(["remote", "set-url", "--", name, &remote.url]))
                .await
                .map(|_| ())
        })
        .await
    }

    /// Removes remote `name` (`git remote remove`): its settings, the branches its fetch
    /// settings write to, and the upstream and push-remote settings of the branches that
    /// name it; nothing on the server. When `perseus.activeRemote` names it, the key is
    /// removed too.
    ///
    /// Refused before Git writes anything for a remote that is not configured as
    /// [`configured`] says, with [`STALE`] when a look taken now differs from `confirmed`
    /// (the dialog's [`look`]: other branches, other branches tracking it, another
    /// active remote), and when a branch tracking it has more than one upstream setting
    /// (Git would leave them).
    pub async fn remote_remove(&self, name: &str, confirmed: &RemoteLook) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::RemoteRemove,
            args: StepArgs::Remote {
                name: kept_remote(name),
            },
        };
        self.step(spec, async |turn| {
            let remotes = remote_names(turn, &CancelToken::new()).await?;
            // One handle for every check in this turn.
            let gix = crate::write::history_ops::check_handle(turn.repo())?;
            configured_in(&gix, remotes, name)?;
            if look_at(turn.repo(), &gix, name)? != *confirmed {
                return Err(refused(STALE));
            }
            let settings = local_config(&gix, |section, sub| {
                section.eq_ignore_ascii_case(b"branch") && sub.is_some()
            })?;
            for branch in &confirmed.tracking {
                for var in ["remote", "merge"] {
                    let values = settings
                        .iter()
                        .filter(|s| {
                            s.sub.as_deref() == Some(branch.as_bytes())
                                && s.var.eq_ignore_ascii_case(var)
                        })
                        .count();
                    if values > 1 {
                        return Err(refused(format!(
                            "The branch {branch} has more than one upstream setting \
                             (branch.{branch}.{var}); Git would not remove them with the \
                             remote. Nothing was changed."
                        )));
                    }
                }
            }
            // The app's own key only: the old app's key is never removed.
            let chosen = crate::read::refs::chosen_remote_new_key(&gix);
            turn.run(GitCmd::new(["remote", "remove", "--", name]))
                .await?;
            if chosen.as_deref() == Some(name) {
                turn.run(GitCmd::new([
                    "config",
                    "--local",
                    "--unset-all",
                    "--",
                    ACTIVE_REMOTE_KEY,
                ]))
                .await?;
            }
            Ok(())
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs_match_as_git_matches_refspec_sides() {
        assert!(glob_matches("refs/remotes/o/*", "refs/remotes/o/a/b"));
        assert!(glob_matches(
            "refs/remotes/o/*/head",
            "refs/remotes/o/1/head"
        ));
        assert!(!glob_matches(
            "refs/remotes/o/*/head",
            "refs/remotes/o/head"
        ));
        assert!(glob_matches("refs/remotes/o/main", "refs/remotes/o/main"));
        assert!(!glob_matches("refs/remotes/o/main", "refs/remotes/o/main2"));
        assert!(!glob_matches("refs/remotes/o/*", "refs/remotes/other/x"));
    }
}

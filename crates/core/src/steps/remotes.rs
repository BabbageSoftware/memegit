//! What renaming a remote, changing its address and removing it record, and their undo.
//!
//! The records live with the step, in memory, and end with the tab. None holds a password
//! or a token: an address (or any other setting of the remote) that may hold one
//! ([`setting_holds_secret`]) is not kept, and the step cannot be undone
//! ([`CannotUndo::AddressHeldPassword`]).
//!
//! - Rename: undone by renaming back, once no remote and no branch has the old name's
//!   place, and the active-remote choice back as it was when the step changed it.
//! - Change address: undone by setting the old address again, once the address is still
//!   the one the step set.
//! - Remove: undone by writing the remote's settings again (in their order, in one
//!   section), its branches at the commits they were at, the upstream and push settings
//!   Git removed with it, and the active remote; once nothing has taken any of those
//!   places since.

use std::sync::Arc;

use gix::ObjectId;
use gix::bstr::ByteSlice;

use crate::read::lossy;
use crate::steps::engine::{ActionRun, PlanCtx, Planned, Refusal, cut_list};
use crate::steps::refs::{
    LocalSetting, RefsRecord, Setting, Shared, action, active_remote_at, active_remote_values, all,
    data, failed, git, line, local_config, not_supported, nothing_to_check, planned, reason,
    remote_configured, section_config, unreadable,
};
use crate::steps::spec::{StepArgs, StepSpec, rev};
use crate::steps::{CannotUndo, UndoLine};
use crate::write::remote_address::{cut, setting_holds_secret};
use crate::write::remote_manage::{
    RefTarget, branches_follow_a_rename, has_branches_under, removed_refs,
};
use crate::write::remote_ops::{ACTIVE_REMOTE_KEY, is_remote_name};
use crate::write::runner::display_command;
use crate::{Repo, Result};

/// What a remote step recorded, besides the active-remote choice
/// ([`RefsRecord::active_remote`]).
#[derive(Default, Debug, Clone, PartialEq)]
pub(crate) struct RemoteRecord {
    /// Change address: the remote's `url` settings in its own section, in file order.
    pub urls: Vec<Option<String>>,
    /// Remove: every setting of the remote's own section, in file order.
    pub section: Vec<Setting>,
    /// Remove: the references `git remote remove` deletes, with their targets.
    pub refs: Vec<(String, RefTarget)>,
    /// Remove: the settings Git removes with the remote: `branch.<b>.remote` and `.merge`
    /// of each branch whose remote it is, `branch.<b>.pushRemote` naming it and
    /// `remote.pushDefault` naming it; in file order.
    pub upstreams: Vec<Setting>,
}

/// Records what a remote step of `spec` can change; the second value is why the step
/// will not be undoable, if it will not.
pub(crate) fn record(
    spec: &StepSpec,
    gix: &gix::Repository,
    record: &mut RefsRecord,
) -> Result<Option<CannotUndo>> {
    use crate::steps::StepKind as K;
    match (spec.kind, &spec.args) {
        // A name outside the rule is not kept (it could hold anything): nothing to undo by.
        (K::RemoteRename, StepArgs::RemoteRename { old, .. }) if old.is_empty() => {
            return Ok(Some(CannotUndo::NameOutsideRule));
        }
        (K::RemoteSetAddress | K::RemoteRemove, StepArgs::Remote { name }) if name.is_empty() => {
            return Ok(Some(CannotUndo::NameOutsideRule));
        }
        (K::RemoteRename, _) => record.active_remote = active_remote_values(gix)?,
        (K::RemoteSetAddress, StepArgs::Remote { name }) => match kept_settings(gix, name)? {
            Err(reason) => return Ok(Some(reason)),
            Ok(kept) => {
                record.remote.urls = kept
                    .section
                    .into_iter()
                    .filter(|(key, _)| {
                        key.rsplit('.')
                            .next()
                            .is_some_and(|v| v.eq_ignore_ascii_case("url"))
                    })
                    .map(|(_, value)| value)
                    .collect();
            }
        },
        (K::RemoteRemove, StepArgs::Remote { name }) => {
            record.remote.refs = removed_refs(gix, name)?;
            record.active_remote = active_remote_values(gix)?;
            match kept_settings(gix, name)? {
                Err(reason) => return Ok(Some(reason)),
                Ok(kept) => {
                    record.remote.section = kept.section;
                    record.remote.upstreams = kept.upstreams;
                }
            }
        }
        _ => {}
    }
    Ok(None)
}

/// The stored settings an undo of a change of address or of a removal of remote `name`
/// would put back: its own section, and what Git removes with it.
pub(crate) struct Kept {
    /// Every setting of the remote's own section, keyed `remote.<name>.<var>`, in file
    /// order.
    pub section: Vec<Setting>,
    /// The settings Git removes with the remote (see `RemoteRecord::upstreams`).
    pub upstreams: Vec<Setting>,
}

/// What undo would put back of remote `name`, or why it may not be kept.
///
/// The rule for stored settings: undo puts a stored value back as a value, after `--`
/// (that is what restoring is), and logs, shows and reports the command with the value
/// as `<value>`, the key only. A value is kept only when none of the values below may
/// hold a password or token ([`setting_holds_secret`], over every value of the section and of
/// the settings removed with it, not only the addresses) and all are text: else none is
/// kept, and the step cannot be undone, saying why. The removal dialog's look asks the
/// same, so it says so before the press.
pub(crate) fn kept_settings(
    gix: &gix::Repository,
    name: &str,
) -> Result<std::result::Result<Kept, CannotUndo>> {
    if !is_remote_name(name) {
        return Ok(Err(CannotUndo::NameOutsideRule));
    }
    let own = local_config(gix, |section, sub| {
        section.eq_ignore_ascii_case(b"remote") && sub == Some(name.as_bytes())
    })?;
    let (upstreams, upstreams_text) = upstream_settings(gix, name)?;
    let section: Vec<Setting> = own
        .iter()
        .map(|s| (format!("remote.{name}.{}", s.var), s.value.clone()))
        .collect();
    // Each value asked by its key: the remote's addresses, `branch.<b>.remote`,
    // `branch.<b>.pushRemote`, `remote.pushDefault` and every other setting as an address;
    // `branch.<b>.merge` and the refspecs `remote.<n>.fetch` / `remote.<n>.push` as refs.
    let secret = section
        .iter()
        .chain(&upstreams)
        .any(|(key, v)| v.as_deref().is_some_and(|v| setting_holds_secret(key, v)));
    if secret {
        return Ok(Err(CannotUndo::AddressHeldPassword));
    }
    if !upstreams_text || own.iter().any(|s| !s.text) {
        return Ok(Err(CannotUndo::SettingNotText));
    }
    Ok(Ok(Kept { section, upstreams }))
}

/// The settings `git remote remove <name>` removes besides the remote's own section, from
/// this repository's own configuration file, in file order: see
/// [`RemoteRecord::upstreams`]; and whether all of them (branch names included) are text.
fn upstream_settings(gix: &gix::Repository, name: &str) -> Result<(Vec<Setting>, bool)> {
    let settings = local_config(gix, |section, _| {
        section.eq_ignore_ascii_case(b"branch") || section.eq_ignore_ascii_case(b"remote")
    })?;
    let mut text = true;
    let names_it = |value: &Option<String>| value.as_deref() == Some(name);
    // The branches whose upstream is on the remote: Git removes their `remote` and `merge`.
    let tracking: Vec<&[u8]> = settings
        .iter()
        .filter(|s| s.var.eq_ignore_ascii_case("remote") && names_it(&s.value))
        .filter_map(|s| s.sub.as_deref())
        .collect();
    let kept = settings
        .iter()
        .filter_map(|s| {
            let var = s.var.to_ascii_lowercase();
            let key = match (&s.sub, var.as_str()) {
                (Some(branch), "remote" | "merge") if tracking.contains(&branch.as_slice()) => {
                    Some(format!("branch.{}.{}", lossy(branch.as_bstr()), s.var))
                }
                (Some(branch), "pushremote") if names_it(&s.value) => {
                    Some(format!("branch.{}.{}", lossy(branch.as_bstr()), s.var))
                }
                (None, "pushdefault") if names_it(&s.value) => Some(format!("remote.{}", s.var)),
                _ => None,
            }?;
            let named = s
                .sub
                .as_deref()
                .is_none_or(|b| std::str::from_utf8(b).is_ok());
            text &= s.text && named;
            Some((key, s.value.clone()))
        })
        .collect();
    Ok((kept, text))
}

/// Whether the records differ.
pub(crate) fn changed(before: &RemoteRecord, after: &RemoteRecord) -> bool {
    before != after
}

// ----- checks -----

/// No remote named `name` is configured.
fn not_configured(name: String, again: fn(&str) -> String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if gix
            .remote_names()
            .iter()
            .any(|n| n.as_bytes() == name.as_bytes())
        {
            return Err(Refusal::Moved(again(&name)));
        }
        Ok(())
    })
}

/// No reference exists under `refs/remotes/<name>/`.
fn no_branches_under(name: String, back: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if has_branches_under(&gix, &name).map_err(failed)? {
            return Err(Refusal::Moved(format!(
                "There are branches under refs/remotes/{name}/ now; the branches of {back} \
                 cannot move back there."
            )));
        }
        Ok(())
    })
}

/// Git would move remote `name`'s branches with a rename.
fn branches_follow(name: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if branches_follow_a_rename(&gix, &name).map_err(failed)? {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "The branches of {name} would not follow the rename back: its fetch setting \
             (remote.{name}.fetch) was changed since this step."
        )))
    })
}

/// The `url` settings of remote `name` are still `expected`.
///
/// Its baseline is the `url` settings the step's after-record holds, never the settings
/// as they are now.
fn urls_at(name: String, expected: Vec<Option<String>>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let now: Vec<Option<String>> = section_config(&gix, "remote", &name)
            .map_err(failed)?
            .into_iter()
            .filter(|(key, _)| {
                key.rsplit('.')
                    .next()
                    .is_some_and(|v| v.eq_ignore_ascii_case("url"))
            })
            .map(|(_, value)| value)
            .collect();
        if now == expected {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "The address of the remote {name} has changed since this step; undoing it would \
             lose that change."
        )))
    })
}

/// None of the references `full` exists.
fn refs_absent(full: Vec<String>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        for name in &full {
            if gix
                .try_find_reference(name.as_str())
                .map_err(unreadable)?
                .is_some()
            {
                return Err(Refusal::Moved(format!(
                    "There is a branch named {} now; this step had removed it.",
                    rev(name)
                )));
            }
        }
        Ok(())
    })
}

/// None of the settings `keys` has a value in this repository's own configuration file:
/// the undo adds each, and would add it a second time.
fn settings_absent(keys: Vec<String>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let settings = local_config(&gix, |section, _| {
            section.eq_ignore_ascii_case(b"branch") || section.eq_ignore_ascii_case(b"remote")
        })
        .map_err(failed)?;
        for key in &keys {
            let present = settings.iter().any(|s| {
                let full = match &s.sub {
                    Some(sub) => {
                        let (section, _) = key.split_once('.').unwrap_or_default();
                        format!("{section}.{}.{}", lossy(sub.as_bstr()), s.var)
                    }
                    None => format!("remote.{}", s.var),
                };
                full.eq_ignore_ascii_case(key)
            });
            if !present {
                continue;
            }
            return Err(Refusal::Moved(match key.strip_prefix("branch.") {
                Some(rest) => {
                    let branch = rest.rsplit_once('.').map_or(rest, |(b, _)| b);
                    format!(
                        "The branch {branch} has an upstream again (branch.{branch}.remote); \
                         GitPerseus does not put the old one back."
                    )
                }
                None => format!(
                    "{key} is set again in this repository's settings; GitPerseus does not put the \
                     old one back."
                ),
            }));
        }
        Ok(())
    })
}

// ----- planners -----

/// `git <args> <value>`, shown and logged as `git <args> <value>` with the placeholder in
/// place of the stored value (see [`kept_settings`]); a branch's settings put back by the
/// undo of its delete take it too
/// ([`branch_settings_back`](crate::steps::refs::branch_settings_back)).
pub(super) fn put_back(args: &[&str], value: &str) -> ActionRun {
    let ActionRun::Git { args: mut all, .. } = git(args) else {
        unreachable!("git() makes a Git action")
    };
    let logged_as = format!("{} <value>", display_command(&all));
    all.push(value.to_string());
    ActionRun::Git {
        args: all,
        stdin: None,
        literal: false,
        logged_as: Some(logged_as),
    }
}

/// The action that puts the active-remote choice back to `before`, from what the step left
/// (`after`); `None` when the step did not change it. `coming`: a remote the same undo
/// brings back, which need not be configured when the checks run.
fn choice_back(
    before: &[Option<String>],
    after: &[Option<String>],
    coming: &str,
) -> std::result::Result<Option<(crate::steps::engine::Action, UndoLine)>, Refusal> {
    if before == after {
        return Ok(None);
    }
    let (run, mut checks) = match before {
        [Some(earlier)] => {
            let mut checks = Vec::new();
            if earlier != coming {
                checks.push(remote_configured(earlier.clone(), |earlier| {
                    format!(
                        "There is no remote named {earlier} now; it cannot be the active \
                         remote again."
                    )
                }));
            }
            (
                git(&[
                    "config",
                    "--local",
                    "--replace-all",
                    "--",
                    ACTIVE_REMOTE_KEY,
                    earlier,
                ]),
                checks,
            )
        }
        // Unset before: unset again, leaving the active remote to the usual rule.
        [] => (
            git(&["config", "--local", "--unset-all", "--", ACTIVE_REMOTE_KEY]),
            Vec::new(),
        ),
        // Several values, or one naming no configured remote: GitPerseus gives back to Git
        // only one value it has validated, so this is not put back, and the step is not
        // undone rather than lose that setting.
        _ => {
            return Err(Refusal::Moved(
                "Before this step, perseus.activeRemote was set by hand in a way GitPerseus does \
                 not put back; this step cannot be undone."
                    .into(),
            ));
        }
    };
    checks.push(active_remote_at(after.to_vec()));
    let text = match before {
        [Some(earlier)] => format!("{earlier} is the active remote again."),
        _ => "The active remote is chosen by the usual rule again.".into(),
    };
    Ok(Some((action(run, all(checks)), line(text))))
}

/// Rename: `git remote rename -- <new> <old>`, then the active-remote choice back.
pub(crate) fn undo_rename(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::RemoteRename { old, new } = &ctx.spec.args else {
        return not_supported();
    };
    if old.is_empty() || new.is_empty() {
        return not_supported();
    }
    let checks = vec![
        remote_configured(new.clone(), |new| {
            format!("There is no remote named {new} now; there is nothing to rename back.")
        }),
        not_configured_again(old.clone(), new.clone()),
        no_branches_under(old.clone(), new.clone()),
        branches_follow(new.clone()),
    ];
    let run = git(&["remote", "rename", "--", new, old]);
    let mut actions = vec![action(run, all(checks))];
    let mut lines = vec![line(format!("Renames {new} back to {old}."))];
    if let Some((back, said)) = choice_back(
        &ctx.before.refs.active_remote,
        &ctx.after.refs.active_remote,
        old,
    )? {
        actions.push(back);
        lines.push(said);
    }
    Ok(planned(lines, actions))
}

/// No remote named `old` is configured: the rename back would collide with it.
fn not_configured_again(old: String, new: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if gix
            .remote_names()
            .iter()
            .any(|n| n.as_bytes() == old.as_bytes())
        {
            return Err(Refusal::Moved(format!(
                "There is a remote named {old} again; {new} cannot be renamed back."
            )));
        }
        Ok(())
    })
}

/// Change address: `git remote set-url -- <name> <old address>`.
pub(crate) fn undo_set_address(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Remote { name } = &ctx.spec.args else {
        return not_supported();
    };
    let ([Some(old)], [Some(_)]) = (
        ctx.before.refs.remote.urls.as_slice(),
        ctx.after.refs.remote.urls.as_slice(),
    ) else {
        return not_supported();
    };
    let checks = all(vec![
        remote_configured(name.clone(), |name| {
            format!("There is no remote named {name} now.")
        }),
        urls_at(name.clone(), ctx.after.refs.remote.urls.clone()),
    ]);
    let run = put_back(&["remote", "set-url", "--", name], old);
    Ok(planned(
        vec![line(format!(
            "Changes the address of {name} back to {}.",
            cut(old)
        ))],
        vec![action(run, checks)],
    ))
}

/// Remove: the remote's settings again, its branches at their commits, the settings Git
/// removed with it, and the active remote.
pub(crate) fn undo_remove(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Remote { name } = &ctx.spec.args else {
        return not_supported();
    };
    let kept = &ctx.before.refs.remote;
    if name.is_empty() || kept.section.is_empty() || !ctx.after.refs.remote.section.is_empty() {
        return not_supported();
    }
    let add = |key: &str, value: &Option<String>| {
        // A setting written without a value means `true`.
        let value = value.as_deref().unwrap_or("true");
        put_back(&["config", "--local", "--add", "--", key], value)
    };
    // The settings Git removed with the remote go back only where nothing took their
    // place: a branch's, while the branch exists and has no upstream of its own now; the
    // default push remote, while none is set. The others are left as they are.
    // Reading the settings now only narrows what goes back, and each branch left out is
    // named in a line below; the checks still refuse when a chosen key is set again or
    // its branch is gone by the time the undo runs.
    let gix = ctx.repo.gix_for_read().map_err(failed)?;
    let now = local_config(&gix, |section, _| {
        section.eq_ignore_ascii_case(b"branch") || section.eq_ignore_ascii_case(b"remote")
    })
    .map_err(failed)?;
    let upstreams = restorable(&gix, &now, &kept.upstreams);
    let ids: Vec<ObjectId> = kept
        .refs
        .iter()
        .filter_map(|(_, target)| match target {
            RefTarget::Id(id) => Some(*id),
            RefTarget::Symbolic(_) => None,
        })
        .collect();
    let checks = vec![
        not_configured(name.clone(), |name| {
            format!(
                "There is a remote named {name} again; GitPerseus does not add the saved one a \
                 second time."
            )
        }),
        refs_absent(kept.refs.iter().map(|(full, _)| full.clone()).collect()),
        data(ids.clone()),
        settings_absent(upstreams.iter().map(|(key, _)| key.clone()).collect()),
        branches_exist(branch_names(&upstreams)),
    ];
    // Every check runs before the first action: they ride on it.
    let mut runs: Vec<ActionRun> = kept.section.iter().map(|(k, v)| add(k, v)).collect();
    if !ids.is_empty() {
        let mut stdin = Vec::new();
        for (full, target) in &kept.refs {
            if let RefTarget::Id(id) = target {
                stdin.extend_from_slice(format!("create {full}\0{id}\0").as_bytes());
            }
        }
        runs.push(ActionRun::Git {
            args: ["update-ref", "-m", &reason(ctx), "-z", "--stdin"]
                .map(String::from)
                .to_vec(),
            stdin: Some(stdin),
            literal: false,
            logged_as: None,
        });
    }
    for (full, target) in &kept.refs {
        if let RefTarget::Symbolic(to) = target {
            runs.push(git(&["symbolic-ref", "-m", &reason(ctx), "--", full, to]));
        }
    }
    runs.extend(upstreams.iter().map(|(k, v)| add(k, v)));
    let mut lines = vec![line(format!(
        "Brings back the remote {name} with its settings."
    ))];
    match ids.len() {
        0 => {}
        1 => lines.push(line("Brings back its 1 branch at the commit it was at.")),
        n => lines.push(line(format!(
            "Brings back its {n} branches at the commits they were at."
        ))),
    }
    let branches = branch_names(&upstreams);
    match branches.len() {
        0 => {}
        1 => lines.push(line(format!(
            "1 local branch gets its upstream back: {}.",
            branches[0]
        ))),
        n => lines.push(line(format!(
            "{n} local branches get their upstream back: {}.",
            cut_list(&branches)
        ))),
    }
    // The branches whose upstream is not put back (gone, or with another upstream now) are
    // named too, never left out without a word.
    let skipped: Vec<String> = branch_names(&kept.upstreams)
        .into_iter()
        .filter(|b| !branches.contains(b))
        .collect();
    match skipped.len() {
        0 => {}
        1 => lines.push(line(format!(
            "1 local branch does not get its upstream back, since it is gone or has another \
             upstream now: {}.",
            skipped[0]
        ))),
        n => lines.push(line(format!(
            "{n} local branches do not get their upstream back, since they are gone or have \
             another upstream now: {}.",
            cut_list(&skipped)
        ))),
    }
    // Every action's check runs up front, before the first action: the checks ride on the
    // first one.
    let mut runs = runs.into_iter();
    let first = runs.next().expect("the remote's section is not empty");
    let mut actions = vec![action(first, all(checks))];
    actions.extend(runs.map(|run| action(run, nothing_to_check())));
    if let Some((back, said)) = choice_back(
        &ctx.before.refs.active_remote,
        &ctx.after.refs.active_remote,
        name,
    )? {
        actions.push(back);
        lines.push(said);
    }
    Ok(planned(lines, actions))
}

/// The branches the settings `upstreams` name (`branch.<b>.<var>`), sorted, once each.
fn branch_names(upstreams: &[Setting]) -> Vec<String> {
    let mut branches: Vec<String> = upstreams
        .iter()
        .filter_map(|(key, _)| key.strip_prefix("branch."))
        .filter_map(|rest| rest.rsplit_once('.').map(|(b, _)| b.to_string()))
        .collect();
    branches.sort();
    branches.dedup();
    branches
}

/// Of the settings `kept`, those an undo of the removal puts back, given the settings
/// `now`: a branch's while `refs/heads/<b>` exists and none of its upstream settings
/// (`remote`, `merge`, `pushRemote`) is set; `remote.pushDefault` while it is not set.
fn restorable(gix: &gix::Repository, now: &[LocalSetting], kept: &[Setting]) -> Vec<Setting> {
    let set = |sub: Option<&str>, vars: &[&str]| {
        now.iter().any(|s| {
            s.sub.as_deref() == sub.map(str::as_bytes)
                && vars.iter().any(|v| s.var.eq_ignore_ascii_case(v))
        })
    };
    kept.iter()
        .filter(|(key, _)| match key.strip_prefix("branch.") {
            Some(rest) => {
                let branch = rest.rsplit_once('.').map_or(rest, |(b, _)| b);
                let exists = gix
                    .try_find_reference(format!("refs/heads/{branch}").as_str())
                    .ok()
                    .flatten()
                    .is_some();
                exists && !set(Some(branch), &["remote", "merge", "pushRemote"])
            }
            None => !set(None, &["pushDefault"]),
        })
        .cloned()
        .collect()
}

/// Each of the local branches `names` exists.
fn branches_exist(names: Vec<String>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        for name in &names {
            let full = format!("refs/heads/{name}");
            if gix
                .try_find_reference(full.as_str())
                .map_err(unreadable)?
                .is_none()
            {
                return Err(Refusal::Moved(format!(
                    "The branch {name} is gone now; its upstream cannot be put back."
                )));
            }
        }
        Ok(())
    })
}

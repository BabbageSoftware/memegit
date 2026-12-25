//! What matching branches by name (`match_upstreams`) records, and its undo.
//!
//! The record, before and after, is every `branch.<b>.remote` and `branch.<b>.merge` entry
//! of the repository's own config file, in file order, keyed `branch.<b>.<var>`
//! ([`upstream_entries`]). A value is kept only when it is text, holds no password or token
//! and passes the upstream shape rule ([`upstream_value_passes`]); any other is kept as
//! `None`: for a branch the step did not touch only the keys matter.
//!
//! The step set the upstream of each branch that had no entry before and has exactly
//! `remote = REMOTE`, `merge = refs/heads/<b>` after. Undo removes those that are still as
//! the step set them, and leaves every other branch as it is, those changed since included.

use std::collections::HashSet;

use crate::Result;
use crate::steps::engine::{PlanCtx, Planned, Refusal, cut_list};
use crate::steps::refs::{
    Setting, action, failed, git, line, local_config, not_supported, nothing_to_check, planned,
    upstream_at, upstream_config, upstream_value_passes,
};
use crate::steps::spec::StepArgs;
use crate::write::remote_address::setting_holds_secret;

/// The refusal when every upstream the step set was changed since.
const ALL_CHANGED: &str =
    "The upstreams this step set were all changed since; there is nothing left to undo.";

/// Every `branch.<b>.remote` and `branch.<b>.merge` entry of the repository's own config
/// file, in file order: see the module's note on which values are kept.
pub(super) fn upstream_entries(gix: &gix::Repository) -> Result<Vec<Setting>> {
    let settings = local_config(gix, |section, sub| {
        section.eq_ignore_ascii_case(b"branch") && sub.is_some()
    })?;
    Ok(settings
        .into_iter()
        .filter_map(|s| {
            let var = s.var.to_ascii_lowercase();
            if var != "remote" && var != "merge" {
                return None;
            }
            let branch = String::from_utf8(s.sub?).ok()?;
            let text = s.text;
            let key = format!("branch.{branch}.{var}");
            // `branch.<b>.remote` asked as an address, `branch.<b>.merge` as a ref.
            let value = s.value.filter(|v| {
                text && !setting_holds_secret(&key, v)
                    && upstream_value_passes(&var, Some(v.as_str()))
            });
            Some((key, value))
        })
        .collect())
}

/// The branch an entry's key names (`branch.<b>.<var>`).
fn branch_of(key: &str) -> Option<&str> {
    key.strip_prefix("branch.")?
        .rsplit_once('.')
        .map(|(b, _)| b)
}

/// The branches whose upstream the step set to `remote`'s same-named branch, with the
/// entries it left: no entry before, exactly the two it writes after.
fn matched(before: &[Setting], after: &[Setting], remote: &str) -> Vec<(String, Vec<Setting>)> {
    let had: HashSet<&str> = before.iter().filter_map(|(k, _)| branch_of(k)).collect();
    let mut branches: Vec<&str> = Vec::new();
    for (key, _) in after {
        if let Some(b) = branch_of(key)
            && !had.contains(b)
            && !branches.contains(&b)
        {
            branches.push(b);
        }
    }
    branches
        .into_iter()
        .filter_map(|b| {
            let left: Vec<Setting> = after
                .iter()
                .filter(|(k, _)| branch_of(k) == Some(b))
                .cloned()
                .collect();
            let set = vec![
                (format!("branch.{b}.remote"), Some(remote.to_string())),
                (format!("branch.{b}.merge"), Some(format!("refs/heads/{b}"))),
            ];
            (left == set).then(|| (b.to_string(), left))
        })
        .collect()
}

/// Match branches by name: `git config --local --unset-all` of both settings of each
/// branch whose upstream the step set and that is still as the step set it.
pub(super) fn undo_match(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Remote { name: remote } = &ctx.spec.args else {
        return not_supported();
    };
    if remote.is_empty() {
        return not_supported();
    }
    let set = matched(
        &ctx.before.refs.branch_config,
        &ctx.after.refs.branch_config,
        remote,
    );
    if set.is_empty() {
        return not_supported();
    }
    // Each branch is compared with the entries the after-record holds (`left`), never
    // with the settings as they are now; a branch changed since is left as it is.
    let gix = ctx.repo.gix_for_read().map_err(failed)?;
    let (mut still, mut changed) = (Vec::new(), Vec::new());
    for (branch, left) in set {
        if upstream_config(&gix, &branch).map_err(failed)?.as_ref() == Ok(&left) {
            still.push((branch, left));
        } else {
            changed.push(branch);
        }
    }
    if still.is_empty() {
        return Err(Refusal::Moved(ALL_CHANGED.into()));
    }
    still.sort();
    changed.sort();
    let mut actions = Vec::new();
    for (branch, left) in &still {
        for (i, (key, _)) in left.iter().enumerate() {
            let run = git(&["config", "--local", "--unset-all", "--", key]);
            let check = if i == 0 {
                upstream_at(branch.clone(), left.clone())
            } else {
                nothing_to_check()
            };
            actions.push(action(run, check));
        }
    }
    let names: Vec<String> = still.iter().map(|(b, _)| b.clone()).collect();
    let mut lines = vec![line(match names.as_slice() {
        [one] => format!("Removes the upstream of {one} set by matching names."),
        _ => format!(
            "Removes the upstreams set by matching names: {}.",
            cut_list(&names)
        ),
    })];
    match changed.as_slice() {
        [] => {}
        [one] => lines.push(line(format!("{one} was changed since and stays as it is."))),
        _ => lines.push(line(format!(
            "{} branches were changed since and stay as they are: {}.",
            changed.len(),
            cut_list(&changed)
        ))),
    }
    Ok(planned(lines, actions))
}

//! References: what reference kinds record (the branch HEAD is on, the branches and the
//! stash the arguments name), the checks on them, and their undo planners.
//!
//! Every undo here moves references only with commands that refuse to overwrite work:
//! `update-ref` with the expected old value, `reset --keep`, `switch --no-overwrite-ignore`,
//! `stash pop --index`, `stash store`. Each action's check runs first and refuses, naming
//! what moved, when what the action would overwrite is no longer what the step left.
//!
//! Planners only read the two records and single references or objects (`steps()` runs
//! them to fill `first_command`); whatever walks history, reads the index or the working
//! tree is in the actions' checks.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice};

use crate::read::status::GitStatus;
use crate::read::{lossy, read_error};
use crate::steps::engine::{
    Action, ActionRun, Check, Late, PlanCtx, Planned, Reads, Refusal, cut_list,
};
use crate::steps::record::{HeadRecord, Recorded};
use crate::steps::spec::{StepArgs, StepSpec, rev};
use crate::steps::{CannotUndo, StepKind, UndoLine};
use crate::write::branch_ops::local_name_for_remote;
use crate::write::remote_ops::{
    ACTIVE_REMOTE_KEY, CheckedOut, checked_out, choose_active_remote, is_remote_name,
};
use crate::write::stash_ops::stash_ids;
use crate::{Repo, Result};

/// The stash's reference.
const STASH: &str = "refs/stash";

/// What a reference kind recorded.
#[derive(Default, Debug)]
pub(crate) struct RefsRecord {
    /// Full name → value (`None`: absent), the kind's references.
    pub refs: Vec<(String, Option<ObjectId>)>,
    /// `BranchDelete`, and `WorktreeRemove` when it deletes its branch: the
    /// `branch.<name>.<var>` entries of the repository's config file, in file order; `None`
    /// for a setting written without a value. `SetUpstream` and `UnsetUpstream`: only its
    /// `remote` and `merge` entries (`upstream_config`).
    /// `MatchUpstreams`: every branch's `remote` and `merge` entries
    /// ([`upstream_entries`](super::upstreams::upstream_entries)).
    /// `BranchDelete` and `WorktreeRemove`: an upstream whose values fail the shape rule
    /// ([`upstream_value_passes`]) is left out, both its entries ([`kept_branch_config`]).
    pub branch_config: Vec<(String, Option<String>)>,
    /// `BranchDelete` and `WorktreeRemove`: the branch had an upstream that was left out
    /// of `branch_config`; the undo then says nothing of the branch's settings.
    pub upstream_left_out: bool,
    /// `RemoteAdd`: the `remote.<name>.<var>` entries of the repository's config file, in
    /// file order; `None` for a setting written without a value.
    pub remote_config: Vec<(String, Option<String>)>,
    /// `RemoteSetActive` and `RemoteAdd`: the values of `perseus.activeRemote` in the
    /// repository's config file, in file order. A value is kept only when it is inside the remote-name rule and
    /// names a configured remote; any other (which could be a password or a token, even one
    /// shaped like a name) is kept as `None`, as is a setting written without a value.
    pub active_remote: Vec<Option<String>>,
    /// `WorktreeAdd` and `WorktreeRemove`: the worktree the step adds or removes, as the
    /// worktree list shows it; `None` when it is not listed.
    pub worktree: Option<WorktreeRecord>,
    /// Stash kinds: the entries, newest first (commit, message).
    pub stash: Vec<(ObjectId, String)>,
    /// `RemoteSetAddress` and `RemoteRemove`: see [`RemoteRecord`](super::remotes::RemoteRecord).
    pub remote: super::remotes::RemoteRecord,
    /// The kinds the published check covers: the full name of the upstream of HEAD's
    /// branch, whose value is in `refs`.
    pub upstream: Option<String>,
}

/// A worktree as a step recorded it: see [`RefsRecord::worktree`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WorktreeRecord {
    /// The branch checked out there; `None` when detached.
    pub branch: Option<String>,
    /// The commit its HEAD is at.
    pub head: Option<ObjectId>,
    /// Whether the worktree list shows it locked (`git worktree lock`).
    pub locked: bool,
}

impl RefsRecord {
    /// The value recorded for `full_name`; `None` when it was absent or not recorded.
    pub fn value(&self, full_name: &str) -> Option<ObjectId> {
        self.refs
            .iter()
            .find(|(name, _)| name == full_name)
            .and_then(|(_, value)| *value)
    }
}

/// The kinds whose undo needs a commit the step can leave reachable from no reference.
fn holds_gc(kind: StepKind) -> bool {
    use StepKind as K;
    matches!(
        kind,
        K::StashDrop
            | K::StashPop
            | K::BranchDelete
            | K::RemoteRemove
            | K::WorktreeRemove
            | K::ResetSoft
            | K::ResetMixed
            | K::ResetHard
            | K::Amend
            | K::Rebase
            | K::Pull
    )
}

/// The kinds that make commits, checked against the upstream.
fn publishes(kind: StepKind) -> bool {
    use StepKind as K;
    matches!(
        kind,
        K::Commit | K::Amend | K::CherryPick | K::Revert | K::Rebase | K::Pull | K::Merge
    )
}

/// Records what `spec`'s kind can change among the references, with HEAD at `head`.
/// In-process reads only; nothing at all for the kinds that change no reference.
pub(crate) fn record(
    spec: &StepSpec,
    head: &HeadRecord,
    repo: &Repo,
    gix: &gix::Repository,
) -> Result<Recorded<RefsRecord>> {
    use StepKind as K;
    let mut record = RefsRecord::default();
    let branch = match head {
        HeadRecord::Branch { name, .. } | HeadRecord::Unborn(name) => Some(name.as_str()),
        HeadRecord::Detached(_) => None,
    };
    let mut names: Vec<String> = Vec::new();
    // A kind that reads configuration or lists references, beyond the named ones.
    let mut looked = false;
    let mut cannot = None;
    match (spec.kind, &spec.args) {
        (
            K::Commit
            | K::Amend
            | K::ResetSoft
            | K::ResetMixed
            | K::ResetHard
            | K::Merge
            | K::CherryPick
            | K::Revert,
            _,
        ) => names.extend(branch.map(|b| format!("refs/heads/{b}"))),
        (K::Rebase | K::Pull, _) => {
            record.refs = local_branches(gix)?;
            looked = true;
        }
        (K::PullBranch, StepArgs::Branch(name)) if !name.is_empty() => {
            names.push(format!("refs/heads/{name}"));
        }
        (K::BranchCreate, StepArgs::Create { name, .. }) => {
            names.push(format!("refs/heads/{name}"));
        }
        (K::Tag, StepArgs::Tag { name, .. }) if !name.is_empty() => {
            names.push(format!("refs/tags/{name}"));
        }
        (K::Switch, StepArgs::Switch { name }) => {
            names.push(format!("refs/heads/{name}"));
            // A remote branch: the switch may create its local branch.
            if name.contains('/') {
                let local = format!("refs/heads/{}", local_name_for_remote(repo, name));
                if !names.contains(&local) {
                    names.push(local);
                }
            }
        }
        (K::BranchRename, StepArgs::Rename { old, new }) => {
            names.push(format!("refs/heads/{old}"));
            names.push(format!("refs/heads/{new}"));
        }
        (K::BranchDelete, StepArgs::Delete { name, .. }) => {
            names.push(format!("refs/heads/{name}"));
            (record.branch_config, record.upstream_left_out) =
                kept_branch_config(name, branch_config(gix, name)?);
            looked = true;
        }
        (K::RemoteAdd, StepArgs::RemoteAdd { name, .. }) => {
            record.remote_config = section_config(gix, "remote", name)?;
            // The add may also keep the active remote where it was, in the key.
            record.active_remote = active_remote_values(gix)?;
            looked = true;
        }
        (K::WorktreeAdd, StepArgs::WorktreeAdd { folder, branch, .. }) => {
            names.push(format!("refs/heads/{branch}"));
            record.worktree = super::worktrees::listed(gix, folder);
            looked = true;
        }
        (
            K::WorktreeRemove,
            StepArgs::WorktreeRemove {
                path,
                branch,
                delete_branch,
                ..
            },
        ) => {
            if let Some(branch) = branch {
                names.push(format!("refs/heads/{branch}"));
                if *delete_branch {
                    (record.branch_config, record.upstream_left_out) =
                        kept_branch_config(branch, branch_config(gix, branch)?);
                }
            }
            record.worktree = super::worktrees::listed(gix, path);
            looked = true;
        }
        (K::RemoteSetActive, _) => {
            record.active_remote = active_remote_values(gix)?;
            looked = true;
        }
        (K::SetUpstream, StepArgs::Upstream { branch: name, .. })
        | (K::UnsetUpstream, StepArgs::Branch(name))
            if !name.is_empty() =>
        {
            match upstream_config(gix, name)? {
                Ok(settings) => record.branch_config = settings,
                Err(reason) => cannot = Some(reason),
            }
            looked = true;
        }
        (K::MatchUpstreams, _) => {
            record.branch_config = super::upstreams::upstream_entries(gix)?;
            looked = true;
        }
        (K::RemoteRename | K::RemoteSetAddress | K::RemoteRemove, _) => {
            cannot = super::remotes::record(spec, gix, &mut record)?;
            looked = true;
        }
        (K::StashSave | K::StashApply | K::StashPop | K::StashDrop, _) => {
            names.push(STASH.into());
            record.stash = stash_list(repo, gix)?;
            looked = true;
        }
        _ => {}
    }
    if names.is_empty() && !looked {
        return Ok(recorded(spec.kind, record));
    }
    if publishes(spec.kind)
        && let Some(b) = branch
        && let Some(upstream) = upstream_of(gix, b)
    {
        let known = names.contains(&upstream) || record.refs.iter().any(|(n, _)| *n == upstream);
        if !known {
            names.push(upstream.clone());
        }
        record.upstream = Some(upstream);
    }
    for name in names {
        let value = ref_value(gix, &name)?;
        record.refs.push((name, value));
    }
    Ok(Recorded {
        cannot,
        ..recorded(spec.kind, record)
    })
}

/// `record` as the kind's record, with nothing yet that stops the undo (`cannot` is `None`;
/// `record` sets it afterwards where a kind has a reason) and `holds_gc` from the kind.
fn recorded(kind: StepKind, record: RefsRecord) -> Recorded<RefsRecord> {
    Recorded {
        record,
        cannot: None,
        holds_gc: holds_gc(kind),
    }
}

/// Whether the references recorded differ.
pub(crate) fn changed(before: &RefsRecord, after: &RefsRecord) -> bool {
    before.refs != after.refs
        || before.stash != after.stash
        || before.branch_config != after.branch_config
        || before.remote_config != after.remote_config
        || before.active_remote != after.active_remote
        || before.worktree != after.worktree
        || super::remotes::changed(&before.remote, &after.remote)
}

/// The value of reference `full_name` (`None`: absent). A reference that points at an
/// object directly is not peeled, so a value whose object is gone still reads.
pub(super) fn ref_value(gix: &gix::Repository, full_name: &str) -> Result<Option<ObjectId>> {
    let found = gix
        .try_find_reference(full_name)
        .map_err(|e| read_error("Could not read the references.", e))?;
    let Some(mut reference) = found else {
        return Ok(None);
    };
    if let Some(id) = reference.target().try_id() {
        return Ok(Some(id.to_owned()));
    }
    Ok(reference.peel_to_id().ok().map(|id| id.detach()))
}

/// Every `refs/heads/*` with its value, by name.
fn local_branches(gix: &gix::Repository) -> Result<Vec<(String, Option<ObjectId>)>> {
    let failed = |e: &dyn std::fmt::Display| read_error("Could not list the branches.", e);
    let platform = gix.references().map_err(|e| failed(&e))?;
    let mut branches = Vec::new();
    for reference in platform.local_branches().map_err(|e| failed(&e))? {
        let mut reference = reference.map_err(|e| failed(&e))?;
        let name = lossy(reference.name().as_bstr());
        let value = match reference.target().try_id() {
            Some(id) => Some(id.to_owned()),
            None => reference.peel_to_id().ok().map(|id| id.detach()),
        };
        branches.push((name, value));
    }
    branches.sort();
    Ok(branches)
}

/// The full name of branch `b`'s upstream from `branch.<b>.remote` and `.merge`:
/// `refs/heads/<merge's branch>` for `remote = .`, else `refs/remotes/<remote>/<branch>`.
/// `None` when either value fails the shape rule ([`upstream_value_passes`]): such a
/// name is never looked up, recorded or quoted.
fn upstream_of(gix: &gix::Repository, b: &str) -> Option<String> {
    let config = gix.config_snapshot();
    let value = |key: &str| {
        config
            .plumbing()
            .string_by("branch", Some(b.as_bytes().as_bstr()), key)
            .map(|v| lossy(v.as_ref()))
    };
    let (remote, merge) = (value("remote")?, value("merge")?);
    if !upstream_value_passes("remote", Some(&remote))
        || !upstream_value_passes("merge", Some(&merge))
    {
        return None;
    }
    let branch = crate::read::refs::branch_of_merge(&merge)?;
    Some(if remote == "." {
        format!("refs/heads/{branch}")
    } else {
        format!("refs/remotes/{remote}/{branch}")
    })
}

/// A `<section>.<name>.<var>` setting, and its value (`None`: written without one).
pub(crate) type Setting = (String, Option<String>);

/// The `branch.<name>.<var>` entries of the repository's own config file, in file order.
pub(super) fn branch_config(gix: &gix::Repository, name: &str) -> Result<Vec<Setting>> {
    section_config(gix, "branch", name)
}

/// The `<section>.<name>.<var>` entries of the repository's own config file, in file
/// order.
pub(crate) fn section_config(
    gix: &gix::Repository,
    section_name: &str,
    name: &str,
) -> Result<Vec<Setting>> {
    let settings = local_config(gix, |section, sub| {
        section.eq_ignore_ascii_case(section_name.as_bytes()) && sub == Some(name.as_bytes())
    })?;
    Ok(settings
        .into_iter()
        .map(|s| (format!("{section_name}.{name}.{}", s.var), s.value))
        .collect())
}

/// Whether a `branch.<b>.<var>` value of an upstream may be kept, written back and shown:
/// for `remote`, exactly `.` or a name inside the remote-name rule
/// ([`is_remote_name`]); for `merge`, `refs/heads/NAME` with a valid NAME
/// ([`branch_of_merge`](crate::read::refs::branch_of_merge)). `var` is lower-case; a
/// setting written without a value never passes. Other variables are not an upstream's.
pub(super) fn upstream_value_passes(var: &str, value: Option<&str>) -> bool {
    match (var, value) {
        ("remote", Some(v)) => v == "." || is_remote_name(v),
        ("merge", Some(v)) => crate::read::refs::branch_of_merge(v).is_some(),
        ("remote" | "merge", None) => false,
        _ => true,
    }
}

/// Branch `name`'s settings (from [`branch_config`]) without its upstream when any of the
/// upstream's values fails [`upstream_value_passes`]: both `remote` and `merge` entries are
/// then left out, so such a value is never written back or shown. The flag says whether
/// they were.
fn kept_branch_config(name: &str, settings: Vec<Setting>) -> (Vec<Setting>, bool) {
    let prefix = format!("branch.{name}.");
    let var = |key: &str| {
        key.strip_prefix(&prefix)
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let passes = settings
        .iter()
        .all(|(key, value)| upstream_value_passes(&var(key), value.as_deref()));
    if passes {
        return (settings, false);
    }
    let kept = settings
        .into_iter()
        .filter(|(key, _)| !matches!(var(key).as_str(), "remote" | "merge"))
        .collect();
    (kept, true)
}

/// The write-back of branch `name`'s saved settings (`settings`, in file order): one
/// `git config --local --add -- <key> <value>` per entry, shown and logged with `<value>`
/// in place of the value ([`put_back`](super::remotes::put_back)), so the plan, the log and
/// any error name the key only; the value itself goes back as it was read (a value that is
/// not valid UTF-8 with each invalid sequence replaced by U+FFFD). A setting written without a
/// value goes back as `true`. `None`, and nothing is written back, when a key is not
/// `branch.<name>.<var>` of exactly this branch with a variable name Git reads (a
/// letter, then letters, digits and `-`: no dot, so Git reads the subsection as `name`), or
/// when `name` is empty or holds a character Git cannot keep in a key (a newline, a NUL).
pub(super) fn branch_settings_back(name: &str, settings: &[Setting]) -> Option<Vec<ActionRun>> {
    if name.is_empty() || name.contains(['\n', '\0']) {
        return None;
    }
    let prefix = format!("branch.{name}.");
    settings
        .iter()
        .map(|(key, value)| {
            let mut var = key.strip_prefix(&prefix)?.chars();
            let read = var.next().is_some_and(|c| c.is_ascii_alphabetic())
                && var.all(|c| c.is_ascii_alphanumeric() || c == '-');
            if !read {
                return None;
            }
            let value = value.as_deref().unwrap_or("true");
            Some(super::remotes::put_back(
                &["config", "--local", "--add", "--", key],
                value,
            ))
        })
        .collect()
}

/// The `branch.<name>.remote` and `branch.<name>.merge` entries of the repository's own
/// config file, in file order, keyed `branch.<name>.remote` and `branch.<name>.merge`; or
/// why they may not be kept: a value that is not text, or that may hold a password or a
/// token ([`setting_holds_secret`](crate::write::remote_address::setting_holds_secret)), or that fails the
/// shape rule ([`upstream_value_passes`]), is never kept, and the step cannot be undone.
pub(super) fn upstream_config(
    gix: &gix::Repository,
    name: &str,
) -> Result<std::result::Result<Vec<Setting>, CannotUndo>> {
    let settings = local_config(gix, |section, sub| {
        section.eq_ignore_ascii_case(b"branch") && sub == Some(name.as_bytes())
    })?;
    let mut kept = Vec::new();
    for setting in settings {
        let var = setting.var.to_ascii_lowercase();
        if var != "remote" && var != "merge" {
            continue;
        }
        // Not text, holding a password, or outside the shape rule: the upstream's own
        // reason in each case, not a remote's.
        // `branch.<b>.remote` is asked as an address, `branch.<b>.merge` as a ref.
        let key = format!("branch.{name}.{var}");
        if !setting.text
            || setting
                .value
                .as_deref()
                .is_some_and(|v| crate::write::remote_address::setting_holds_secret(&key, v))
            || !upstream_value_passes(&var, setting.value.as_deref())
        {
            return Ok(Err(CannotUndo::UpstreamNotKept));
        }
        kept.push((key, setting.value));
    }
    Ok(Ok(kept))
}

/// The values of `perseus.activeRemote` in the repository's own config file, in file
/// order: see [`RefsRecord::active_remote`].
pub(super) fn active_remote_values(gix: &gix::Repository) -> Result<Vec<Option<String>>> {
    let remotes = gix.remote_names();
    let configured = |v: &str| remotes.iter().any(|n| n.as_bytes() == v.as_bytes());
    let (section, var) = ACTIVE_REMOTE_KEY
        .split_once('.')
        .expect("the key has a section");
    let settings = local_config(gix, |name, sub| {
        name.eq_ignore_ascii_case(section.as_bytes()) && sub.is_none()
    })?;
    Ok(settings
        .into_iter()
        .filter(|s| s.var.eq_ignore_ascii_case(var))
        .map(|s| s.value.filter(|v| is_remote_name(v) && configured(v)))
        .collect())
}

/// One entry of the repository's own config file.
pub(crate) struct LocalSetting {
    /// The subsection's name, as bytes (`None`: a section without one).
    pub sub: Option<Vec<u8>>,
    /// The variable's name, as written.
    pub var: String,
    /// `None` for a setting written without a value.
    pub value: Option<String>,
    /// The value is text (valid UTF-8): when not, `value` holds it changed.
    pub text: bool,
}

/// The entries of the repository's own config file (not the global or system ones, nor
/// files it includes), in file order, of the sections `keep` (section name,
/// subsection name) takes.
pub(crate) fn local_config(
    gix: &gix::Repository,
    keep: impl Fn(&[u8], Option<&[u8]>) -> bool,
) -> Result<Vec<LocalSetting>> {
    use gix::config::parse::{EventRef, Events};
    let unreadable =
        |e: &dyn std::fmt::Display| read_error("Could not read the repository's settings.", e);
    let path = gix.common_dir().join("config");
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(unreadable(&e)),
    };
    let events = Events::from_bytes(&bytes, None).map_err(|e| unreadable(&e))?;
    let value = |raw: &[u8]| {
        let normalized = gix::config::value::normalize(raw.as_bstr());
        let text = std::str::from_utf8(normalized.as_ref()).is_ok();
        (lossy(normalized.as_ref()), text)
    };
    let mut settings = Vec::new();
    // The kept section being read: its subsection's name.
    let mut inside: Option<Option<Vec<u8>>> = None;
    // The setting being read; its value once one is seen.
    let mut pending: Option<(String, Option<String>, bool)> = None;
    // Whether the setting being read has its `=`: without one it has no value, though the
    // parser still reports an empty one.
    let mut separated = false;
    let mut continued: Vec<u8> = Vec::new();
    let finish = |pending: &mut Option<(String, Option<String>, bool)>,
                  inside: &Option<Option<Vec<u8>>>,
                  settings: &mut Vec<LocalSetting>| {
        if let (Some((var, value, text)), Some(sub)) = (pending.take(), inside) {
            settings.push(LocalSetting {
                sub: sub.clone(),
                var,
                value,
                text,
            });
        }
    };
    for event in events.iter() {
        match event {
            EventRef::SectionHeader {
                name: section,
                subsection_name,
                ..
            } => {
                finish(&mut pending, &inside, &mut settings);
                let sub = subsection_name.as_ref().map(|s| s.to_vec());
                inside = keep(section.as_ref(), sub.as_deref()).then_some(sub);
            }
            EventRef::SectionValueName(var) if inside.is_some() => {
                finish(&mut pending, &inside, &mut settings);
                pending = Some((lossy(var), None, true));
                separated = false;
            }
            EventRef::KeyValueSeparator if inside.is_some() => separated = true,
            EventRef::Value(raw) if inside.is_some() => {
                if separated && let Some((_, v, text)) = pending.as_mut() {
                    let (read, is_text) = value(raw);
                    (*v, *text) = (Some(read), is_text);
                }
                finish(&mut pending, &inside, &mut settings);
            }
            EventRef::ValueNotDone(raw) if inside.is_some() => continued.extend_from_slice(raw),
            EventRef::ValueDone(raw) if inside.is_some() => {
                continued.extend_from_slice(raw);
                if let Some((_, v, text)) = pending.as_mut() {
                    let (read, is_text) = value(&continued);
                    (*v, *text) = (Some(read), is_text);
                }
                continued.clear();
                finish(&mut pending, &inside, &mut settings);
            }
            _ => {}
        }
    }
    finish(&mut pending, &inside, &mut settings);
    Ok(settings)
}

/// The stash entries, newest first, each with its message.
fn stash_list(repo: &Repo, gix: &gix::Repository) -> Result<Vec<(ObjectId, String)>> {
    let ids = stash_ids(repo)?;
    let failed = |e: &dyn std::fmt::Display| read_error("Could not read the stash.", e);
    let mut messages = Vec::new();
    if let Some(reference) = gix.try_find_reference(STASH).map_err(|e| failed(&e))? {
        let mut platform = reference.log_iter();
        if let Some(lines) = platform.rev().map_err(|e| failed(&e))? {
            for line in lines {
                messages.push(lossy(line.map_err(|e| failed(&e))?.message.as_ref()));
            }
        }
    }
    Ok(ids
        .into_iter()
        .enumerate()
        .map(|(at, id)| (id, messages.get(at).cloned().unwrap_or_default()))
        .collect())
}

// ----- checks -----

/// What a check answers: `Ok` when the action may go ahead, else the refusal.
type Outcome = std::result::Result<(), Refusal>;

/// A check that can run more than once: before the action, and again (as the check its
/// guard captures) when an undo that stopped half-way is finished. Most checks here
/// compare the repository with values the step recorded, which the earlier actions of the
/// same undo never change, so the check captured later is the same check; others (among
/// them a worktree's cleanliness and a free folder) read only the present state, and
/// `nothing_to_check` reads nothing.
pub(super) type Shared = Arc<dyn Fn(&Repo) -> Outcome + Send + Sync>;

/// The action that does `run` once `check` passes. The same check is its up-front check, the
/// check its guard hands back at a stop, and its late check (`Reads::Nothing`), as `Shared`
/// allows.
pub(super) fn action(run: ActionRun, check: Shared) -> Action {
    let (again, late) = (check.clone(), check.clone());
    Action {
        run,
        check: Box::new(move |repo: &Repo| check(repo)),
        guard: Arc::new(move |_: &Repo| {
            let check = again.clone();
            Ok(Box::new(move |repo: &Repo| check(repo)) as Check)
        }),
        late: Some(Late {
            reads: Reads::Nothing,
            check: Arc::new(move |repo: &Repo, _ran: bool| late(repo)),
        }),
    }
}

/// A Git run of `args` (the arguments after `git`), with nothing on standard input,
/// pathspecs read as Git reads them, and shown and logged as run (`put_back` makes the
/// run that shows a value as `<value>`).
pub(super) fn git(args: &[&str]) -> ActionRun {
    ActionRun::Git {
        args: args.iter().map(|a| a.to_string()).collect(),
        stdin: None,
        literal: false,
        logged_as: None,
    }
}

/// One check made of `checks`, run in order: the first refusal is the answer.
pub(super) fn all(checks: Vec<Shared>) -> Shared {
    Arc::new(move |repo: &Repo| checks.iter().try_for_each(|check| check(repo)))
}

/// The repository's own config file holds no `branch.<name>.*` setting: the undo of a
/// delete adds the saved ones, and would add them a second time.
pub(super) fn no_branch_settings(name: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if branch_config(&gix, &name).map_err(failed)?.is_empty() {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "Settings for the branch {name} exist again in this repository's configuration; \
             GitPerseus does not add the saved ones a second time. Remove the section \
             branch.{name} first."
        )))
    })
}

/// The repository's own `remote.<name>.*` settings are still `expected`, those the add
/// left: removing the remote removes them all, so one changed since would be lost.
fn remote_settings_at(name: String, expected: Vec<Setting>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let now = section_config(&gix, "remote", &name).map_err(failed)?;
        if now == expected {
            return Ok(());
        }
        let urls = |settings: &[Setting]| -> Vec<Option<String>> {
            settings
                .iter()
                .filter(|(key, _)| {
                    key.rsplit('.')
                        .next()
                        .is_some_and(|var| var.eq_ignore_ascii_case("url"))
                })
                .map(|(_, value)| value.clone())
                .collect()
        };
        Err(Refusal::Moved(if now.is_empty() {
            format!("There is no remote named {name} now; there is nothing to remove.")
        } else if urls(&now) != urls(&expected) {
            format!(
                "The address of the remote {name} has changed since this step; removing the \
                 remote would lose it."
            )
        } else {
            format!(
                "The settings of the remote {name} have changed since this step; removing the \
                 remote would lose them."
            )
        }))
    })
}

/// No reference under `refs/remotes/<name>/`: removing the remote deletes them all, and
/// a fetch or a push since the add would have made them.
fn no_remote_branches(name: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let prefix = format!("refs/remotes/{name}/");
        let platform = gix.references().map_err(unreadable)?;
        let mut found = Vec::new();
        for reference in platform.remote_branches().map_err(unreadable)? {
            let full = lossy(reference.map_err(unreadable)?.name().as_bstr());
            if full.starts_with(&prefix) {
                found.push(rev(&full));
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "The remote {name} has branches now ({}); removing the remote would delete them.",
            cut_list(&found)
        )))
    })
}

/// No branch has remote `name` as its upstream's or push remote, and it is not
/// `remote.pushDefault`, in the repository's own configuration: removing the remote
/// removes those settings there, and changes no other configuration file.
fn not_an_upstream(name: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let settings = local_config(&gix, |section, sub| {
            section.eq_ignore_ascii_case(b"branch") && sub.is_some()
                || section.eq_ignore_ascii_case(b"remote") && sub.is_none()
        })
        .map_err(failed)?;
        let names_it = |s: &LocalSetting, var: &str| {
            s.var.eq_ignore_ascii_case(var) && s.value.as_deref() == Some(name.as_str())
        };
        for setting in &settings {
            let Some(branch) = &setting.sub else {
                continue;
            };
            let branch = lossy(branch.as_bstr());
            if names_it(setting, "remote") {
                return Err(Refusal::Moved(format!(
                    "The branch {branch} has the remote {name} as its upstream now; removing \
                     the remote would remove that setting."
                )));
            }
            if names_it(setting, "pushRemote") {
                return Err(Refusal::Moved(format!(
                    "The branch {branch} pushes to the remote {name} now; removing the remote \
                     would remove that setting."
                )));
            }
        }
        if settings
            .iter()
            .any(|s| s.sub.is_none() && names_it(s, "pushDefault"))
        {
            return Err(Refusal::Moved(format!(
                "The remote {name} is the default remote to push to now (remote.pushDefault); \
                 removing the remote would remove that setting."
            )));
        }
        Ok(())
    })
}

/// `perseus.activeRemote` in the repository's own config file still holds `expected`, what
/// the step wrote: the undo replaces it, so a change made since would be lost.
pub(super) fn active_remote_at(expected: Vec<Option<String>>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if active_remote_values(&gix).map_err(failed)? == expected {
            return Ok(());
        }
        Err(Refusal::Moved(
            "The active remote was changed since this step (perseus.activeRemote in this \
             repository's settings); undoing it would lose that change."
                .into(),
        ))
    })
}

/// Remote `name` is configured, byte for byte: the one the step made active (else it is no
/// longer what the step left), and the one the undo makes active again (a value read from
/// the configuration reaches Git only when it names a configured remote).
pub(super) fn remote_configured(name: String, gone: fn(&str) -> String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if gix
            .remote_names()
            .iter()
            .any(|n| n.as_bytes() == name.as_bytes())
        {
            return Ok(());
        }
        Err(Refusal::Moved(gone(&name)))
    })
}

/// The check that always passes: for an action whose checks ride on an earlier action of
/// the same undo (every check runs up front, before the first action).
pub(super) fn nothing_to_check() -> Shared {
    Arc::new(|_: &Repo| Ok(()))
}

/// A check whose read failed: the core's error, as the refusal.
pub(super) fn failed(e: crate::CoreError) -> Refusal {
    Refusal::Failed(e)
}

/// A check that could not read the repository: `Could not read the repository.`, with `e`
/// as the detail.
pub(super) fn unreadable(e: impl std::fmt::Display) -> Refusal {
    Refusal::Failed(read_error("Could not read the repository.", e))
}

/// `id` as a sentence here shows it: its first 7 hex digits.
pub(super) fn short(id: &ObjectId) -> String {
    id.to_hex_with_len(7).to_string()
}

/// A line of the undo's plan with `text` and no paths.
pub(super) fn line(text: impl Into<String>) -> UndoLine {
    UndoLine {
        text: text.into(),
        paths: Vec::new(),
    }
}

/// What moved: `main has moved since this step (it was a1b2c3d, it is now d4e5f6a).`, or
/// for a branch the step had removed, `There is a branch named feat now; …`.
fn moved_sentence(full: &str, was: Option<ObjectId>, now: Option<ObjectId>) -> String {
    let name = rev(full);
    match (was, now) {
        (None, _) => format!("There is a branch named {name} now; this step had removed it."),
        (Some(was), Some(now)) => format!(
            "{name} has moved since this step (it was {}, it is now {}).",
            short(&was),
            short(&now)
        ),
        (Some(was), None) => format!(
            "{name} has moved since this step (it was {}, it is now deleted).",
            short(&was)
        ),
    }
}

/// Reference `full` is still at `expected` (`None`: still absent).
pub(super) fn ref_at(full: String, expected: Option<ObjectId>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let now = ref_value(&gix, &full).map_err(failed)?;
        if now == expected {
            return Ok(());
        }
        Err(Refusal::Moved(moved_sentence(&full, expected, now)))
    })
}

/// HEAD is still detached at `expected`.
fn head_at(expected: ObjectId) -> Shared {
    Arc::new(
        move |repo: &Repo| match HeadRecord::read(repo).map_err(failed)? {
            HeadRecord::Detached(id) if id == expected => Ok(()),
            HeadRecord::Detached(id) => Err(Refusal::Moved(format!(
                "HEAD has moved since this step (it was {}, it is now {}).",
                short(&expected),
                short(&id)
            ))),
            now => Err(Refusal::Moved(format!(
                "You are {} now; this step was made at {} (detached).",
                now.describe(),
                short(&expected)
            ))),
        },
    )
}

/// `refs/stash` is still at `expected` (`None`: absent).
fn stash_at(expected: Option<ObjectId>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if ref_value(&gix, STASH).map_err(failed)? == expected {
            Ok(())
        } else {
            Err(Refusal::Moved(
                "The stash has changed since this step.".into(),
            ))
        }
    })
}

/// The check that every object `ids` names is still in the repository: see `data_exists`.
pub(super) fn data(ids: Vec<ObjectId>) -> Shared {
    Arc::new(move |repo: &Repo| data_exists(repo, &ids))
}

/// Refuses with the data-gone refusal unless every object is in the repository (commits
/// with their trees; stash commits with their parents).
///
/// A commit's parents are not looked at here: the parents of a shallow clone's oldest
/// commit are missing by design. The stash actions pass a stash commit's parents (HEAD,
/// the index and the untracked files at the stash) as well.
pub(crate) fn data_exists(repo: &Repo, ids: &[ObjectId]) -> std::result::Result<(), Refusal> {
    let gix = repo.gix_for_read().map_err(failed)?;
    for &id in ids {
        let Some(object) = gix.try_find_object(id).map_err(unreadable)? else {
            return Err(Refusal::Cannot(CannotUndo::DataGone));
        };
        if object.kind == gix::object::Kind::Commit {
            let tree = object.into_commit().tree_id().map_err(unreadable)?;
            if !gix.has_object(tree) {
                return Err(Refusal::Cannot(CannotUndo::DataGone));
            }
        }
    }
    Ok(())
}

/// The stash commit `commit`, its parents and their trees exist.
fn stash_data(commit: ObjectId) -> Shared {
    Arc::new(move |repo: &Repo| {
        data_exists(repo, &[commit])?;
        let gix = repo.gix_for_read().map_err(failed)?;
        let parents: Vec<ObjectId> = gix
            .find_commit(commit)
            .map_err(unreadable)?
            .parent_ids()
            .map(|id| id.detach())
            .collect();
        data_exists(repo, &parents)
    })
}

/// `Files Git does not track are where the undo would write: …`
fn in_the_way_sentence(paths: &[String]) -> String {
    format!(
        "Files Git does not track are where the undo would write: {}. Move them away first.",
        cut_list(paths)
    )
}

/// Where a switch or reset goes: a fixed commit, or wherever a branch is when the check
/// runs (a switch goes to the branch as it is then).
enum Goal {
    /// This commit.
    Commit(ObjectId),
    /// The commit this branch is at when the check runs, by its full name
    /// (`refs/heads/<name>`); a branch that is not there passes, since Git then refuses the
    /// switch itself.
    Branch(String),
}

/// Nothing Git does not track is where moving the working tree from HEAD to `goal` would
/// write: every path added or changed in the goal's tree is looked at on disk.
fn nothing_in_the_way(goal: Goal) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let target = match &goal {
            Goal::Commit(id) => *id,
            Goal::Branch(full) => match ref_value(&gix, full).map_err(failed)? {
                Some(id) => id,
                // Git refuses to switch to a branch that is not there.
                None => return Ok(()),
            },
        };
        let Some(object) = gix.try_find_object(target).map_err(unreadable)? else {
            return Err(Refusal::Cannot(CannotUndo::DataGone));
        };
        let target_tree = object
            .try_into_commit()
            .map_err(unreadable)?
            .tree()
            .map_err(unreadable)?;
        let head_tree = match gix.head_commit() {
            Ok(commit) => commit.tree().map_err(unreadable)?,
            Err(_) => gix.empty_tree(),
        };
        let options = gix::diff::Options::default().with_rewrites(None);
        let changes = gix
            .diff_tree_to_tree(Some(&head_tree), Some(&target_tree), options)
            .map_err(unreadable)?;
        let index = gix.index_or_empty().map_err(unreadable)?;
        let mut found = Vec::new();
        for change in &changes {
            if matches!(
                change,
                gix::object::tree::diff::ChangeDetached::Deletion { .. }
            ) || !change.entry_mode().is_blob_or_symlink()
            {
                continue;
            }
            let path = change.location();
            if occupied(repo.workdir(), path, &index) {
                found.push(lossy(path));
            }
        }
        if found.is_empty() {
            Ok(())
        } else {
            Err(Refusal::Moved(in_the_way_sentence(&found)))
        }
    })
}

/// Whether writing `rel` would overwrite something Git does not track: `rel`, or a proper
/// prefix of it, exists on disk (no link followed) as a file or link not in the index; or
/// `rel` is a folder holding such a file. A path the system cannot hold as a path
/// ([`crate::platform::listed_path_allowed`]) counts as occupied, and is never looked at.
fn occupied(workdir: &Path, rel: &BStr, index: &gix::index::File) -> bool {
    if rel
        .to_str()
        .is_ok_and(|rel| !crate::platform::listed_path_allowed(rel))
    {
        return true;
    }
    let on_disk = |path: &BStr| {
        gix::path::from_bstr(path)
            .ok()
            .and_then(|path| std::fs::symlink_metadata(workdir.join(path)).ok())
    };
    let prefix_taken = rel.find_iter("/").any(|at| {
        let prefix = &rel[..at];
        on_disk(prefix).is_some_and(|m| !m.is_dir()) && index.entry_by_path(prefix).is_none()
    });
    if prefix_taken {
        return true;
    }
    match on_disk(rel) {
        None => false,
        Some(meta) if meta.is_dir() => untracked_inside(workdir, rel, index),
        Some(_) => index.entry_by_path(rel).is_none(),
    }
}

/// Whether folder `rel` holds, at any depth, a file or link that is not in the index.
fn untracked_inside(workdir: &Path, rel: &BStr, index: &gix::index::File) -> bool {
    let Some(entries) = gix::path::from_bstr(rel)
        .ok()
        .and_then(|folder| std::fs::read_dir(workdir.join(folder)).ok())
    else {
        return false;
    };
    entries.flatten().any(|entry| {
        let Ok(name) = gix::path::into_bstr(std::path::PathBuf::from(entry.file_name())) else {
            // A name that is not text cannot be in the index.
            return true;
        };
        let mut path = rel.to_owned();
        path.push(b'/');
        path.extend_from_slice(gix::path::to_unix_separators_on_windows(name).as_ref());
        match entry.file_type() {
            Ok(t) if t.is_dir() => untracked_inside(workdir, path.as_bstr(), index),
            Ok(_) => index.entry_by_path(path.as_bstr()).is_none(),
            Err(_) => true,
        }
    })
}

/// Whether `tip` reaches `target` by its parents (a commit reaches itself): `target` is
/// their merge base. Found as Git's merge-base finds it (with the commit-graph's
/// generations when the repository has one), so a commit with a skewed time hides
/// nothing.
fn reaches(
    gix: &gix::Repository,
    tip: ObjectId,
    target: ObjectId,
) -> std::result::Result<bool, Refusal> {
    if tip == target {
        return Ok(true);
    }
    // No merge base (no common history): `tip` does not reach `target`.
    let base = gix.merge_base(tip, target).map_err(unreadable)?;
    Ok(base.is_some_and(|base| base.detach() == target))
}

/// Refuses when the step's result `made` is on branch `branch`'s upstream now and was not
/// when the step ended: the commits it made have been published since. The upstream is
/// read from the configuration when the check runs, so one set or changed after the step
/// (`push -u`, `--set-upstream-to`) counts. `recorded` is the upstream recorded when the
/// step ended and its tip then; that tip counts only for the same upstream; for any other
/// one, the step's result is taken as not reached when the step ended. `merges_only`:
/// only a result with two parents (a merge commit) counts.
fn not_published(
    branch: String,
    recorded: Option<(String, Option<ObjectId>)>,
    made: ObjectId,
    merges_only: bool,
) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let Some(upstream) = upstream_of(&gix, &branch) else {
            return Ok(());
        };
        if merges_only {
            let commit = gix.find_commit(made).map_err(unreadable)?;
            if commit.parent_ids().count() < 2 {
                return Ok(());
            }
        }
        let at_end = match &recorded {
            Some((name, tip)) if *name == upstream => *tip,
            _ => None,
        };
        let Some(now) = ref_value(&gix, &upstream).map_err(failed)? else {
            return Ok(());
        };
        if Some(now) == at_end || !reaches(&gix, now, made)? {
            return Ok(());
        }
        let reached_at_end = match at_end {
            Some(end) => reaches(&gix, end, made)?,
            None => false,
        };
        if reached_at_end {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "This is already on {}.",
            rev(&upstream)
        )))
    })
}

/// The published check of a step that made commits on HEAD's branch. Reads nothing: the
/// upstream is looked up when the check runs, and so is whether a pull fast-forwarded,
/// so a read of the steps list (which plans the target) walks no history.
fn published_check(ctx: &PlanCtx<'_>, merges_only: bool) -> Option<Shared> {
    let HeadRecord::Branch { name, id: made } = &ctx.after.head else {
        return None;
    };
    let recorded = ctx.after.refs.upstream.clone().map(|upstream| {
        let tip = ctx.after.refs.value(&upstream);
        (upstream, tip)
    });
    let check = not_published(name.clone(), recorded, *made, merges_only);
    let (StepKind::Pull, HeadRecord::Branch { id: was, .. }) = (ctx.spec.kind, &ctx.before.head)
    else {
        return Some(check);
    };
    let (was, made) = (*was, *made);
    Some(Arc::new(move |repo: &Repo| {
        match fast_forwarded(repo, was, made) {
            true => Ok(()),
            false => check(repo),
        }
    }))
}

/// Whether a pull moved its branch from `was` to `made` without making a commit: `was`
/// is an ancestor of `made`, and `made` is not a merge whose first parent is `was` (the
/// merge the pull made). Its undo then unpublishes nothing, whatever the upstream holds.
/// When it cannot be told, it is taken as having made commits.
fn fast_forwarded(repo: &Repo, was: ObjectId, made: ObjectId) -> bool {
    #[cfg(test)]
    tests::WALKS.with(|walks| walks.set(walks.get() + 1));
    let Ok(gix) = repo.gix_for_read() else {
        return false;
    };
    let Ok(commit) = gix.find_commit(made) else {
        return false;
    };
    let parents: Vec<ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
    if parents.len() >= 2 && parents[0] == was {
        return false;
    }
    reaches(&gix, made, was).unwrap_or(false)
}

/// The tracked paths a stash holds are as the step left them (no staged or unstaged
/// change now), and its untracked paths are absent on disk.
fn stash_paths_as_left(made: ObjectId, git: GitStatus) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let commit = gix.find_commit(made).map_err(unreadable)?;
        let parents: Vec<ObjectId> = commit.parent_ids().map(|id| id.detach()).collect();
        let tree_of = |id: ObjectId| -> std::result::Result<gix::Tree<'_>, Refusal> {
            gix.find_commit(id)
                .map_err(unreadable)?
                .tree()
                .map_err(unreadable)
        };
        let Some(&first) = parents.first() else {
            return Ok(());
        };
        let base = tree_of(first)?;
        // The working tree's changes, and the index's (a change staged, then undone in
        // the working tree, is only in the index commit).
        let mut tracked = changed_paths(&gix, &base, &commit.tree().map_err(unreadable)?)?;
        if let Some(&index_commit) = parents.get(1) {
            tracked.extend(changed_paths(&gix, &base, &tree_of(index_commit)?)?);
        }
        let untracked = match parents.get(2) {
            Some(&id) => changed_paths(&gix, &gix.empty_tree(), &tree_of(id)?)?,
            None => BTreeSet::new(),
        };

        let status = current_status(repo, &git)?;
        let touched = |path: &str| {
            status
                .staged
                .iter()
                .chain(status.unstaged.iter())
                .flat_map(|f| std::iter::once(&f.path).chain(f.old_path.as_ref()))
                .chain(status.conflicted.iter())
                .any(|p| p == path || (p.ends_with('/') && path.starts_with(p.as_str())))
        };
        let changed: Vec<String> = tracked.into_iter().filter(|p| touched(p)).collect();
        if !changed.is_empty() {
            return Err(Refusal::Moved(format!(
                "These files changed after this step: {}.",
                cut_list(&changed)
            )));
        }
        let workdir = repo.workdir();
        let present: Vec<String> = untracked
            .into_iter()
            .filter(|p| on_disk_or_beneath_a_file(workdir, p))
            .collect();
        if !present.is_empty() {
            return Err(Refusal::Moved(in_the_way_sentence(&present)));
        }
        Ok(())
    })
}

/// Whether `rel` exists on disk (no link followed), or a proper prefix of it is a file or
/// link. A path the system cannot hold as a path counts as there, and is never looked at.
fn on_disk_or_beneath_a_file(workdir: &Path, rel: &str) -> bool {
    if !crate::platform::listed_path_allowed(rel) {
        return true;
    }
    let meta = |p: &str| std::fs::symlink_metadata(workdir.join(p));
    meta(rel).is_ok()
        || rel
            .match_indices('/')
            .any(|(at, _)| meta(&rel[..at]).is_ok_and(|m| !m.is_dir()))
}

/// The file paths (blobs and links) that differ between trees `a` and `b`.
fn changed_paths(
    gix: &gix::Repository,
    a: &gix::Tree<'_>,
    b: &gix::Tree<'_>,
) -> std::result::Result<BTreeSet<String>, Refusal> {
    let options = gix::diff::Options::default().with_rewrites(None);
    let changes = gix
        .diff_tree_to_tree(Some(a), Some(b), options)
        .map_err(unreadable)?;
    Ok(changes
        .iter()
        .filter(|c| {
            c.entry_mode().is_blob_or_symlink()
                || c.source_entry_mode_and_id().0.is_blob_or_symlink()
        })
        .map(|c| lossy(c.location()))
        .collect())
}

/// The status as GitPerseus reads it, by the status panel's own read: in-process, or
/// through `git status` when the repository configures a filter driver, run with `git`:
/// the writer's Git and environment.
pub(super) fn current_status(
    repo: &Repo,
    git: &GitStatus,
) -> std::result::Result<crate::read::status::Status, Refusal> {
    crate::read::status::status(repo, git).map_err(failed)
}

// ----- actions the planners share -----

/// `GitPerseus: undo <title>`, on one line.
pub(super) fn reason(ctx: &PlanCtx<'_>) -> String {
    format!("GitPerseus: undo {}", ctx.title.replace(['\r', '\n'], " "))
}

/// [`move_head_back`]'s command and check.
fn move_head(ctx: &PlanCtx<'_>) -> std::result::Result<(ActionRun, Shared), Refusal> {
    let reason = reason(ctx);
    match (&ctx.before.head, &ctx.after.head) {
        (HeadRecord::Unborn(was), HeadRecord::Branch { name, id }) if was == name => {
            let full = format!("refs/heads/{name}");
            let run = git(&["update-ref", "-m", &reason, "-d", &full, &id.to_string()]);
            Ok((run, ref_at(full, Some(*id))))
        }
        (HeadRecord::Branch { name: was, id: old }, HeadRecord::Branch { name, id: new })
            if was == name =>
        {
            let full = format!("refs/heads/{name}");
            let run = git(&[
                "update-ref",
                "-m",
                &reason,
                &full,
                &old.to_string(),
                &new.to_string(),
            ]);
            Ok((run, all(vec![ref_at(full, Some(*new)), data(vec![*old])])))
        }
        (HeadRecord::Detached(old), HeadRecord::Detached(new)) => {
            let run = git(&[
                "update-ref",
                "--no-deref",
                "-m",
                &reason,
                "HEAD",
                &old.to_string(),
                &new.to_string(),
            ]);
            Ok((run, all(vec![head_at(*new), data(vec![*old])])))
        }
        _ => Err(Refusal::Cannot(CannotUndo::NotSupported)),
    }
}

/// HEAD's branch (or detached HEAD) back from `after` to `before` with `update-ref` (`-d`
/// when `before` is unborn); its check: the reference is at after, and the commit it goes
/// back to exists. Reason `GitPerseus: undo <title>`.
pub(crate) fn move_head_back(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal> {
    move_head(ctx).map(|(run, check)| action(run, check))
}

/// [`reset_keep_back`]'s command and check.
fn reset_keep(ctx: &PlanCtx<'_>) -> std::result::Result<(ActionRun, Shared), Refusal> {
    let (target, at) = match (&ctx.before.head, &ctx.after.head) {
        (HeadRecord::Branch { name: was, id: old }, HeadRecord::Branch { name, id: new })
            if was == name =>
        {
            (*old, ref_at(format!("refs/heads/{name}"), Some(*new)))
        }
        (HeadRecord::Detached(old), HeadRecord::Detached(new)) => (*old, head_at(*new)),
        _ => return Err(Refusal::Cannot(CannotUndo::NotSupported)),
    };
    // Never into a submodule, whatever `submodule.recurse` says: the work inside one has
    // no copy, and the step being undone did not touch it.
    let run = git(&[
        "reset",
        "--quiet",
        "--keep",
        "--no-recurse-submodules",
        "--end-of-options",
        &target.to_string(),
        "--",
    ]);
    let check = all(vec![
        at,
        data(vec![target]),
        nothing_in_the_way(Goal::Commit(target)),
    ]);
    Ok((run, check))
}

/// `git reset --quiet --keep --no-recurse-submodules --end-of-options <before> --`; checks: HEAD's branch at
/// after, the commit exists, nothing in the way (paths the move would create, untracked
/// or ignored on disk).
pub(crate) fn reset_keep_back(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal> {
    reset_keep(ctx).map(|(run, check)| action(run, check))
}

/// `git stash store --message=<message> <commit>`; check: `refs/stash` is at `expected`
/// (None: absent); data exists (the commit, its parents and their trees).
pub(crate) fn stash_store(commit: ObjectId, message: &str, expected: Option<ObjectId>) -> Action {
    let run = git(&[
        "stash",
        "store",
        &format!("--message={message}"),
        &commit.to_string(),
    ]);
    action(run, all(vec![stash_at(expected), stash_data(commit)]))
}

/// "Moves main back to a1b2c3d." (or the first-commit / detached wording), with the
/// kind's ending: a commit's changes stay staged, an amend names the commit before it, an
/// operation says where the branch was.
pub(crate) fn moved_line(ctx: &PlanCtx<'_>) -> UndoLine {
    use StepKind as K;
    /// The ending of a commit's and an amend's line: undoing them keeps the changes staged.
    const STAYS: &str = "; the changes stay staged.";
    let moves = match &ctx.before.head {
        HeadRecord::Unborn(name) if ctx.spec.kind == K::Commit => {
            return line(format!("Removes the first commit of {name}{STAYS}"));
        }
        HeadRecord::Unborn(name) => return line(format!("Removes the first commit of {name}.")),
        HeadRecord::Branch { name, id } => format!("Moves {name} back to {}", short(id)),
        HeadRecord::Detached(id) => format!("Moves the detached HEAD back to {}", short(id)),
    };
    let operation = match ctx.spec.kind {
        K::Merge => Some("merge"),
        K::Pull => Some("pull"),
        K::Rebase => Some("rebase"),
        K::CherryPick => Some("cherry-pick"),
        K::Revert => Some("revert"),
        _ => None,
    };
    line(match (ctx.spec.kind, operation) {
        (K::Commit, _) => format!("{moves}{STAYS}"),
        (K::Amend, _) => format!("{moves}, the commit before the amend{STAYS}"),
        (_, Some(op)) => format!("{moves}, where it was before the {op}."),
        _ => format!("{moves}."),
    })
}

// ----- planners -----

/// A plan of `lines` and `actions`, with no notes and no commit message.
pub(super) fn planned(lines: Vec<UndoLine>, actions: Vec<Action>) -> Planned {
    Planned {
        lines,
        actions,
        notes: Vec::new(),
        commit_message: None,
    }
}

/// The refusal `CannotUndo::NotSupported`: for a kind with no undo here, and for a step
/// whose arguments or records do not hold what its undo needs.
pub(super) fn not_supported<T>() -> std::result::Result<T, Refusal> {
    Err(Refusal::Cannot(CannotUndo::NotSupported))
}

/// The undo of a reference step.
pub(crate) fn plan(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    use StepKind as K;
    match ctx.spec.kind {
        K::Commit | K::Amend | K::ResetSoft => undo_commit(ctx),
        K::Merge | K::Pull | K::Rebase | K::CherryPick | K::Revert => undo_operation(ctx),
        K::BranchCreate => undo_create(ctx),
        K::Switch | K::CheckoutDetached => undo_switch(ctx),
        K::BranchRename => undo_rename(ctx),
        K::BranchDelete => undo_delete(ctx),
        K::StashSave => undo_stash(ctx),
        K::StashDrop => undo_drop(ctx),
        K::RemoteAdd => undo_remote_add(ctx),
        K::RemoteSetActive => undo_remote_set_active(ctx),
        K::SetUpstream | K::UnsetUpstream => undo_upstream(ctx),
        K::MatchUpstreams => super::upstreams::undo_match(ctx),
        K::RemoteRename => super::remotes::undo_rename(ctx),
        K::RemoteSetAddress => super::remotes::undo_set_address(ctx),
        K::RemoteRemove => super::remotes::undo_remove(ctx),
        K::WorktreeAdd => super::worktrees::undo_add(ctx),
        K::WorktreeRemove => super::worktrees::undo_remove(ctx),
        K::PullBranch => undo_pull_branch(ctx),
        K::Tag => undo_tag(ctx),
        _ => not_supported(),
    }
}

/// Commit, amend, soft reset: the branch back with `update-ref`; the changes stay staged.
fn undo_commit(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let (run, mut check) = move_head(ctx)?;
    if ctx.spec.kind != StepKind::ResetSoft
        && let Some(published) = published_check(ctx, false)
    {
        check = all(vec![check, published]);
    }
    let mut lines = vec![moved_line(ctx)];
    let mut commit_message = None;
    if ctx.spec.kind == StepKind::Commit {
        lines.push(line(
            "The message goes back to the commit box if it is empty.",
        ));
        commit_message = message_of(ctx);
    }
    Ok(Planned {
        commit_message,
        ..planned(lines, vec![action(run, check)])
    })
}

/// The full message of the commit the step made.
fn message_of(ctx: &PlanCtx<'_>) -> Option<String> {
    let id = match ctx.after.head {
        HeadRecord::Branch { id, .. } | HeadRecord::Detached(id) => id,
        HeadRecord::Unborn(_) => return None,
    };
    let gix = ctx.repo.gix_for_read().ok()?;
    let commit = gix.find_commit(id).ok()?;
    Some(lossy(commit.message_raw_sloppy()))
}

/// Merge, pull, rebase, cherry-pick, revert: the branch and its files back with `reset
/// --keep`; for rebase and pull, every other branch it moved back with `update-ref`.
fn undo_operation(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let kind = ctx.spec.kind;
    let (run, mut check) = reset_keep(ctx)?;
    if let Some(published) = published_check(ctx, kind == StepKind::Merge) {
        check = all(vec![check, published]);
    }
    let mut actions = vec![action(run, check)];
    let mut lines = vec![moved_line(ctx)];
    if matches!(kind, StepKind::Rebase | StepKind::Pull) {
        let current = match &ctx.after.head {
            HeadRecord::Branch { name, .. } => Some(format!("refs/heads/{name}")),
            _ => None,
        };
        let reason = reason(ctx);
        let mut also = Vec::new();
        for (full, was) in &ctx.before.refs.refs {
            if !full.starts_with("refs/heads/") || current.as_ref() == Some(full) {
                continue;
            }
            // A branch the operation created is left alone.
            let (Some(was), Some(now)) = (*was, ctx.after.refs.value(full)) else {
                continue;
            };
            if was == now {
                continue;
            }
            let run = git(&[
                "update-ref",
                "-m",
                &reason,
                full,
                &was.to_string(),
                &now.to_string(),
            ]);
            actions.push(action(
                run,
                all(vec![ref_at(full.clone(), Some(now)), data(vec![was])]),
            ));
            also.push(rev(full));
        }
        if !also.is_empty() {
            lines.push(UndoLine {
                text: "Also moves back:".into(),
                paths: also,
            });
        }
    }
    if kind == StepKind::Pull {
        lines.push(line("What the pull fetched stays."));
    }
    Ok(planned(lines, actions))
}

/// Pull of a branch that is not checked out: the branch back with `update-ref --no-deref`,
/// once it is still a branch of its own (not a symbolic reference), still where the pull
/// left it, and checked out in no worktree (moving it back would
/// move it under that worktree's files). What the pull fetched stays.
fn undo_pull_branch(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Branch(name) = &ctx.spec.args else {
        return not_supported();
    };
    let full = format!("refs/heads/{name}");
    let (Some(was), Some(now)) = (ctx.before.refs.value(&full), ctx.after.refs.value(&full)) else {
        return not_supported();
    };
    if was == now {
        return not_supported();
    }
    // `--no-deref`: never the branch a symbolic reference names.
    let run = git(&[
        "update-ref",
        "--no-deref",
        "-m",
        &reason(ctx),
        &full,
        &was.to_string(),
        &now.to_string(),
    ]);
    let check = all(vec![
        not_symbolic(full.clone()),
        ref_at(full.clone(), Some(now)),
        data(vec![was]),
        not_checked_out(full),
    ]);
    Ok(planned(
        vec![
            line(format!(
                "Moves {name} back to {}, where it was before the pull.",
                short(&was)
            )),
            line("What the pull fetched stays."),
        ],
        vec![action(run, check)],
    ))
}

/// Branch `full` is not a symbolic reference (a link to another branch): moving it back
/// would replace the link, and Git would otherwise read the branch it names.
fn not_symbolic(full: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let symbolic = gix
            .try_find_reference(full.as_str())
            .map_err(unreadable)?
            .is_some_and(|r| r.target().try_id().is_none());
        if !symbolic {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "{} is now a link to another branch (a symbolic reference); it is not moved back.",
            rev(&full)
        )))
    })
}

/// Branch `full` is checked out in no worktree, this one included.
fn not_checked_out(full: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let name = rev(&full);
        match checked_out(&gix, &full) {
            None => Ok(()),
            Some(CheckedOut::Here) => Err(Refusal::Moved(format!(
                "{name} is checked out now; switch to another branch to undo the pull."
            ))),
            Some(CheckedOut::Elsewhere) => Err(Refusal::Moved(format!(
                "{name} is checked out in another worktree now; switch it there to another \
                 branch to undo the pull."
            ))),
        }
    })
}

/// Back to where HEAD was before the step, with `switch --no-overwrite-ignore
/// --no-recurse-submodules`.
fn switch_back(ctx: &PlanCtx<'_>) -> std::result::Result<(Action, UndoLine), Refusal> {
    match &ctx.before.head {
        HeadRecord::Branch { name, .. } => {
            let run = git(&[
                "switch",
                "--no-overwrite-ignore",
                "--no-recurse-submodules",
                "--no-guess",
                "--end-of-options",
                name,
            ]);
            let check = nothing_in_the_way(Goal::Branch(format!("refs/heads/{name}")));
            Ok((
                action(run, check),
                line(format!("Switches back to {name}.")),
            ))
        }
        HeadRecord::Detached(id) => {
            let run = git(&[
                "switch",
                "--no-overwrite-ignore",
                "--no-recurse-submodules",
                "--detach",
                "--end-of-options",
                &id.to_string(),
            ]);
            let check = all(vec![data(vec![*id]), nothing_in_the_way(Goal::Commit(*id))]);
            Ok((
                action(run, check),
                line(format!("Switches back to {} (detached).", short(id))),
            ))
        }
        HeadRecord::Unborn(_) => not_supported(),
    }
}

/// `git branch -D <name>`, checked at the value the step left.
fn delete_branch(name: &str, expected: ObjectId) -> Action {
    let run = git(&["branch", "-D", "--end-of-options", name]);
    action(run, ref_at(format!("refs/heads/{name}"), Some(expected)))
}

/// Create branch: switch back if it switched, then delete it.
fn undo_create(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Create { name, checkout, .. } = &ctx.spec.args else {
        return not_supported();
    };
    let Some(made) = ctx.after.refs.value(&format!("refs/heads/{name}")) else {
        return not_supported();
    };
    let mut actions = Vec::new();
    let mut lines = Vec::new();
    if *checkout {
        let (back, said) = switch_back(ctx)?;
        actions.push(back);
        lines.push(said);
    }
    actions.push(delete_branch(name, made));
    lines.push(line(format!("Deletes the branch {name}.")));
    Ok(planned(lines, actions))
}

/// Tag: the tag deleted with `update-ref`, only while it is still the tag object the step
/// made (the record keeps the tag object, not the commit it points at).
fn undo_tag(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Tag { name, .. } = &ctx.spec.args else {
        return not_supported();
    };
    let full = format!("refs/tags/{name}");
    let Some(made) = ctx.after.refs.value(&full) else {
        return not_supported();
    };
    let reason = reason(ctx);
    let run = git(&["update-ref", "-m", &reason, "-d", &full, &made.to_string()]);
    let actions = vec![action(run, ref_at(full, Some(made)))];
    Ok(planned(
        vec![line(format!("Deletes the tag {name}."))],
        actions,
    ))
}

/// Switch, check out: back to where HEAD was; a branch the switch created is deleted.
fn undo_switch(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let (back, said) = switch_back(ctx)?;
    let mut actions = vec![back];
    let mut lines = vec![said];
    for (full, was) in &ctx.before.refs.refs {
        if was.is_some() {
            continue;
        }
        let (Some(made), Some(local)) =
            (ctx.after.refs.value(full), full.strip_prefix("refs/heads/"))
        else {
            continue;
        };
        actions.push(delete_branch(local, made));
        lines.push(line(format!(
            "Deletes the branch {local}, which the switch created."
        )));
    }
    Ok(planned(lines, actions))
}

/// Rename: `git branch --move <new> <old>`.
fn undo_rename(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Rename { old, new } = &ctx.spec.args else {
        return not_supported();
    };
    let new_full = format!("refs/heads/{new}");
    let check = all(vec![
        ref_at(new_full.clone(), ctx.after.refs.value(&new_full)),
        ref_at(format!("refs/heads/{old}"), None),
    ]);
    let run = git(&["branch", "--move", "--end-of-options", new, old]);
    Ok(planned(
        vec![line(format!("Renames {new} back to {old}."))],
        vec![action(run, check)],
    ))
}

/// Delete: the branch again at its commit, then each of its settings.
fn undo_delete(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Delete { name, .. } = &ctx.spec.args else {
        return not_supported();
    };
    let full = format!("refs/heads/{name}");
    let Some(id) = ctx.before.refs.value(&full) else {
        return not_supported();
    };
    let run = git(&["branch", "--end-of-options", name, &id.to_string()]);
    let mut checks = vec![ref_at(full, None), data(vec![id])];
    if !ctx.before.refs.branch_config.is_empty() {
        checks.push(no_branch_settings(name.clone()));
    }
    let Some(settings) = branch_settings_back(name, &ctx.before.refs.branch_config) else {
        return not_supported();
    };
    let mut actions = vec![action(run, all(checks))];
    for run in settings {
        actions.push(action(run, nothing_to_check()));
    }
    Ok(Planned {
        notes: vec![format!("branch {name}: {id}")],
        ..planned(
            vec![
                line(brings_back(name, &id, &ctx.before.refs)),
                line("Its reflog is not brought back."),
            ],
            actions,
        )
    })
}

/// The undo's line for a branch brought back at `id`: "with its settings" only when none
/// of them was left out ([`RefsRecord::upstream_left_out`]); nothing is said of one that
/// was.
pub(super) fn brings_back(name: &str, id: &ObjectId, record: &RefsRecord) -> String {
    if record.upstream_left_out {
        format!("Brings back the branch {name} at {}.", short(id))
    } else {
        format!(
            "Brings back the branch {name} at {}, with its settings.",
            short(id)
        )
    }
}

/// Add remote: `git remote remove -- <name>`, which also deletes the remote's branches and
/// every setting that names it; refused when any of those exist now, or when the remote's
/// own settings are no longer the ones the add wrote. When the add also kept the active
/// remote where it was (it wrote `perseus.activeRemote`), that key is removed first, once
/// it still holds what the add wrote; the remote active before the add is active again.
/// When the add made the first remote the active one (the key was unset before and names
/// it after), that key is removed first the same way, so no key is left behind.
fn undo_remote_add(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::RemoteAdd { name, .. } = &ctx.spec.args else {
        return not_supported();
    };
    if ctx.after.refs.remote_config.is_empty() {
        return not_supported();
    }
    // The repository's only remote: said plainly.
    let alone = ctx.repo.gix_for_read().is_ok_and(|gix| {
        crate::read::refs::remote_names(&gix)
            .iter()
            .all(|n| n == name)
    });
    let mut lines = vec![line(if alone {
        format!("Removes the remote {name}; the repository then has no remote.")
    } else {
        format!("Removes the remote {name}.")
    })];
    let mut actions = Vec::new();
    // What the add wrote: the key changed, to one remote's name that is not the one added.
    let (before, after) = (
        &ctx.before.refs.active_remote,
        &ctx.after.refs.active_remote,
    );
    let kept = match after.as_slice() {
        [Some(kept)] if before != after && kept != name => Some(kept.clone()),
        _ => None,
    };
    let remove = git(&["remote", "remove", "--", name]);
    let remove_checks = vec![
        remote_settings_at(name.clone(), ctx.after.refs.remote_config.clone()),
        no_remote_branches(name.clone()),
        not_an_upstream(name.clone()),
    ];
    if let Some(kept) = kept {
        let unset = git(&["config", "--local", "--unset-all", "--", ACTIVE_REMOTE_KEY]);
        actions.push(action(unset, active_remote_at(after.clone())));
        lines.push(line(format!("{kept} stays the active remote.")));
    } else {
        // The first remote, recorded as the active one by the add. Before it, the key was
        // unset or named no listed remote (a removal made outside the app: recorded as
        // `None`); a value naming a listed remote would have meant remotes before the add,
        // and the add would not have written the key. So the key is unset, never left
        // naming the removed remote. The remote's own checks first: a remote gone since
        // says so, not the key.
        if before != after && after.as_slice() == [Some(name.clone())] {
            let unset = git(&["config", "--local", "--unset-all", "--", ACTIVE_REMOTE_KEY]);
            let mut checks = remove_checks.clone();
            checks.push(active_remote_at(after.clone()));
            actions.push(action(unset, all(checks)));
        }
        if !alone && let Some(next) = removes_the_chosen_remote(ctx.repo, name) {
            lines.push(line(next));
        }
    }
    actions.push(action(remove, all(remove_checks)));
    Ok(planned(lines, actions))
}

/// The undo of an add's line when the remote it removes, `name`, is the one
/// `perseus.activeRemote` names now: the remote that is active once it is removed, from the
/// resolver over the other configured remotes. `None` otherwise.
fn removes_the_chosen_remote(repo: &Repo, name: &str) -> Option<String> {
    let gix = repo.gix_for_read().ok()?;
    if crate::read::refs::chosen_remote(&gix)?.as_bytes() != name.as_bytes() {
        return None;
    }
    let others: Vec<String> = crate::read::refs::remote_names(&gix)
        .into_iter()
        .filter(|n| n != name)
        .collect();
    Some(match choose_active_remote(Some(name), &others) {
        Some(next) => format!(
            "{name} is the active remote now; once it is removed, {next} is the active remote."
        ),
        None => {
            // Other remotes, none of which can be the active one.
            format!("{name} is the active remote now; once it is removed, no remote is active.")
        }
    })
}

/// Make a remote active: `perseus.activeRemote` back to what it was before (unset, or its
/// one earlier value), once it still holds what the step wrote and that remote is still
/// configured. Not supported when the earlier value was outside the remote-name rule (not
/// recorded) or there were several.
fn undo_remote_set_active(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::RemoteSetActive { name } = &ctx.spec.args else {
        return not_supported();
    };
    let written = vec![Some(name.clone())];
    if name.is_empty() || ctx.after.refs.active_remote != written {
        return not_supported();
    }
    // The remote first: once it is removed, the key's value is no longer kept either.
    let mut checks = vec![
        remote_configured(name.clone(), |name| {
            format!("There is no remote named {name} now; it is no longer the active remote.")
        }),
        active_remote_at(written.clone()),
    ];
    let (run, text) = match ctx.before.refs.active_remote.as_slice() {
        [] => (
            git(&["config", "--local", "--unset-all", "--", ACTIVE_REMOTE_KEY]),
            "Removes the choice of active remote: the active remote is then origin, or the \
             first remote by name."
                .to_string(),
        ),
        [Some(earlier)] => {
            checks.push(remote_configured(earlier.clone(), |earlier| {
                format!(
                    "There is no remote named {earlier} now; it cannot be the active remote \
                     again."
                )
            }));
            (
                git(&[
                    "config",
                    "--local",
                    "--replace-all",
                    "--",
                    ACTIVE_REMOTE_KEY,
                    earlier,
                ]),
                format!("Makes {earlier} the active remote again."),
            )
        }
        _ => return not_supported(),
    };
    Ok(planned(vec![line(text)], vec![action(run, all(checks))]))
}

/// Set or remove an upstream: the branch's `remote` and `merge` settings back to what they
/// were before the step (`git config --local --unset-all` of those the step left, then
/// `git config --local --add` of each earlier one), once they are still what the step
/// left.
fn undo_upstream(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let (StepArgs::Upstream { branch, .. } | StepArgs::Branch(branch)) = &ctx.spec.args else {
        return not_supported();
    };
    let (before, after) = (
        &ctx.before.refs.branch_config,
        &ctx.after.refs.branch_config,
    );
    if branch.is_empty() || before == after || before.iter().any(|(_, v)| v.is_none()) {
        return not_supported();
    }
    let check = upstream_at(branch.clone(), after.clone());
    let mut runs = Vec::new();
    let mut unset: Vec<&str> = Vec::new();
    for (key, _) in after {
        if !unset.contains(&key.as_str()) {
            unset.push(key);
            runs.push(git(&["config", "--local", "--unset-all", "--", key]));
        }
    }
    for (key, value) in before {
        let value = value.as_deref().unwrap_or_default();
        runs.push(git(&["config", "--local", "--add", "--", key, value]));
    }
    let mut actions = Vec::new();
    for (i, run) in runs.into_iter().enumerate() {
        let check = if i == 0 {
            check.clone()
        } else {
            nothing_to_check()
        };
        actions.push(action(run, check));
    }
    let value = |var: &str| {
        before
            .iter()
            .find(|(key, _)| key.rsplit('.').next() == Some(var))
            .and_then(|(_, v)| v.clone())
    };
    let text = match (value("remote"), value("merge")) {
        (None, None) => format!("Removes the upstream of {branch}."),
        (Some(remote), Some(merge)) => {
            let name = merge.strip_prefix("refs/heads/").unwrap_or(&merge);
            if remote == "." {
                format!("Makes {name} the upstream of {branch} again.")
            } else {
                format!("Makes {remote}/{name} the upstream of {branch} again.")
            }
        }
        _ => format!("Puts the upstream settings of {branch} back as they were."),
    };
    Ok(planned(vec![line(text)], actions))
}

/// Branch `name`'s `remote` and `merge` settings in the repository's own config file are
/// still `expected`, what the step left: the undo replaces them, so a change made since
/// would be lost.
pub(super) fn upstream_at(name: String, expected: Vec<Setting>) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        if upstream_config(&gix, &name).map_err(failed)?.as_ref() == Ok(&expected) {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "The upstream of {name} was changed since this step; undoing it would lose that \
             change."
        )))
    })
}

/// Stash: `git stash pop --index` of the entry the step made, once its paths are as the
/// step left them.
fn undo_stash(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let Some(made) = ctx.after.refs.value(STASH) else {
        return not_supported();
    };
    let check = all(vec![
        stash_at(Some(made)),
        stash_data(made),
        stash_paths_as_left(made, ctx.git.clone()),
    ]);
    let run = git(&["stash", "pop", "--index", "stash@{0}"]);
    Ok(planned(
        vec![line(
            "Puts the stashed changes back and removes the stash entry.",
        )],
        vec![action(run, check)],
    ))
}

/// Drop: the entry stored again, as the newest.
fn undo_drop(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::Stash { oid, .. } = &ctx.spec.args else {
        return not_supported();
    };
    let Ok(commit) = ObjectId::from_hex(oid.as_bytes()) else {
        return not_supported();
    };
    let Some((_, message)) = ctx.before.refs.stash.iter().find(|(id, _)| *id == commit) else {
        return not_supported();
    };
    let store = stash_store(commit, message, ctx.after.refs.value(STASH));
    Ok(Planned {
        notes: vec![format!("stash: {commit} {message}")],
        ..planned(
            vec![line(format!(
                "Brings back the stash “{message}” as the newest entry."
            ))],
            vec![store],
        )
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::Path;
    use std::sync::Arc;

    use crate::oplog::OpLog;
    use crate::read::status::GitStatus;
    use crate::steps::UndoTarget;
    use crate::write::remote_ops::PullMode;
    use crate::write::{CancelToken, EnvSource, GitRunner, OpOutcome, RepoWriter};
    use crate::{Repo, platform};

    thread_local! {
        /// How many times this thread asked whether a pull fast-forwarded.
        pub(super) static WALKS: Cell<u32> = const { Cell::new(0) };
    }

    /// `git args` in `dir` with no user or system config; returns trimmed stdout.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = crate::test_env::git(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// Reading the steps list plans the target but walks no history for a pull.
    #[tokio::test(flavor = "current_thread")]
    async fn a_steps_list_read_runs_no_fast_forward_walk() {
        let root = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(root.path()).unwrap();
        let (remote, ours, theirs) = (root.join("remote"), root.join("ours"), root.join("theirs"));
        std::fs::create_dir(&remote).unwrap();
        git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        let url = remote.to_str().unwrap();
        git(&root, &["clone", "-q", url, "theirs"]);
        std::fs::write(theirs.join("a.txt"), "a\n").unwrap();
        git(&theirs, &["add", "a.txt"]);
        git(&theirs, &["commit", "-q", "-m", "base"]);
        git(&theirs, &["push", "-q", "origin", "main"]);
        git(&root, &["clone", "-q", url, "ours"]);
        std::fs::write(theirs.join("b.txt"), "b\n").unwrap();
        git(&theirs, &["add", "b.txt"]);
        git(&theirs, &["commit", "-q", "-m", "theirs"]);
        git(&theirs, &["push", "-q", "origin", "main"]);

        let env = crate::test_env::git_env(&ours);
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        let writer = RepoWriter::new(Repo::open_isolated(&ours).unwrap(), Arc::new(runner), 1);
        let pulled = writer
            .pull(None, PullMode::FfIfPossible, |_| {}, &CancelToken::new())
            .await
            .unwrap();
        assert_eq!(pulled, OpOutcome::Done);

        WALKS.with(|walks| walks.set(0));
        let list = writer.steps();
        assert!(matches!(
            list.target,
            UndoTarget::Step {
                first_command: Some(_),
                ..
            }
        ));
        assert_eq!(WALKS.with(Cell::get), 0, "the list read walked history");
        // The plan still asks, on the blocking pool (undo_refs.rs covers its answer).
        assert_eq!(writer.undo_plan().await.unwrap().refusal, None);
    }

    /// The undo checks' status read opens one repository handle, for the route
    /// and the read.
    #[test]
    fn an_undo_check_status_read_opens_one_handle() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        let repo = Repo::open_isolated(&dir).unwrap();
        let opened = || crate::repo::HANDLES_OPENED.with(|n| n.get());
        let before = opened();
        let status = super::current_status(&repo, &plain_git_status())
            .ok()
            .unwrap();
        assert_eq!(status.unstaged.len(), 1);
        assert_eq!(opened() - before, 1);
    }

    /// The runner's Git, with no environment but the isolation variables.
    fn plain_git_status() -> GitStatus {
        let env: std::collections::HashMap<String, String> = [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        GitStatus {
            git: platform::locate_git().unwrap(),
            env: EnvSource::fixed(env),
        }
    }

    /// The undo checks' status runs `git status` as the status panel's read does:
    /// the runner's Git with the runner's environment. A clean filter found only on the
    /// runner's `PATH` reads the file as clean in both.
    #[cfg(unix)]
    #[test]
    fn the_undo_checks_status_runs_git_as_the_status_panel_does() {
        let root = tempfile::tempdir().unwrap();
        let root = crate::platform::canonical(root.path()).unwrap();
        let (dir, bin) = (root.join("repo"), root.join("bin"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        // A clean filter only the runner's PATH holds: it stores text upper-cased.
        let filter = bin.join("perseus-test-upper");
        std::fs::write(&filter, "#!/bin/sh\nexec tr a-z A-Z\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&filter, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!(
            "{}:{}",
            bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut env: std::collections::HashMap<String, String> = [
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_GLOBAL", "/dev/null"),
            ("HOME", root.to_str().unwrap()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        env.insert("PATH".into(), path.clone());
        let with_filter = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .env_clear()
                .envs(env.iter())
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@example.com")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@example.com")
                .status()
                .unwrap()
                .success();
            assert!(ok, "git {args:?}");
        };
        with_filter(&["init", "-q", "-b", "main"]);
        with_filter(&["config", "filter.upper.clean", "perseus-test-upper"]);
        std::fs::write(dir.join(".gitattributes"), "*.txt filter=upper\n").unwrap();
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        with_filter(&["add", "."]);
        with_filter(&["commit", "-q", "-m", "base"]);
        // The file's times no longer match the index: `git status` must clean it again.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::File::options()
            .write(true)
            .open(dir.join("a.txt"))
            .unwrap()
            .set_modified(later)
            .unwrap();

        let repo = Repo::open_isolated(&dir).unwrap();
        let git = GitStatus {
            git: platform::locate_git().unwrap(),
            env: EnvSource::fixed(env.clone()),
        };
        let panel = crate::read::status::status(&repo, &git).unwrap();
        assert!(panel.unstaged.is_empty(), "the panel reads {panel:?}");
        let check = super::current_status(&repo, &git).ok().unwrap();
        assert_eq!(check, panel);
    }

    /// A branch's saved settings are written back only under keys
    /// `branch.<name>.<var>` of exactly that branch, with a variable name Git reads; each
    /// runs as `git config --local --add -- <key> <value>` and is shown with `<value>`.
    #[test]
    fn branch_settings_back_keeps_to_the_branchs_own_section_and_hides_values() {
        use crate::steps::engine::ActionRun;
        let set = |entries: &[(&str, Option<&str>)]| -> Vec<super::Setting> {
            entries
                .iter()
                .map(|(k, v)| (k.to_string(), v.map(str::to_string)))
                .collect()
        };
        let runs = super::branch_settings_back(
            "we\"ird.x",
            &set(&[
                ("branch.we\"ird.x.description", Some("-l")),
                ("branch.we\"ird.x.rebase", None),
                ("branch.we\"ird.x.push-Remote2", Some("")),
            ]),
        )
        .expect("every key is the branch's own");
        let shown: Vec<(Vec<String>, Option<String>)> = runs
            .into_iter()
            .map(|run| match run {
                ActionRun::Git {
                    args, logged_as, ..
                } => (args, logged_as),
                ActionRun::InProcess { .. } => panic!("a Git action"),
            })
            .collect();
        let expect = |key: &str, value: &str| {
            (
                ["config", "--local", "--add", "--", key, value]
                    .map(String::from)
                    .to_vec(),
                // The key shown as the log shows any word (quoted when it holds a quote).
                Some(format!(
                    "{} <value>",
                    crate::write::runner::display_command(
                        &["config", "--local", "--add", "--", key].map(String::from)
                    )
                )),
            )
        };
        assert_eq!(
            shown,
            [
                expect("branch.we\"ird.x.description", "-l"),
                // A setting written without a value means `true`.
                expect("branch.we\"ird.x.rebase", "true"),
                expect("branch.we\"ird.x.push-Remote2", ""),
            ]
        );

        // Any key not of that branch's own section, or naming no variable Git reads, and
        // a name Git cannot hold in a key: nothing is written back.
        for (name, key) in [
            ("feat", "branch.other.description"),
            ("feat", "branch.feat.x.description"),
            ("feat", "branch.feat.description\n[core]"),
            ("feat", "branch.feat."),
            ("feat", "branch.feat.1st"),
            ("feat", "branch.feat.a b"),
            ("feat", "branch.feat.a=b"),
            ("feat", "Branch.feat.description"),
            ("feat", "remote.feat.url"),
            ("feat", "branch.featx.description"),
            ("we\"ird", "branch.we\"ird.x.description"),
            ("fe\nat", "branch.fe\nat.description"),
            ("", "branch..description"),
        ] {
            assert!(
                super::branch_settings_back(name, &set(&[(key, Some("v"))])).is_none(),
                "{name:?} {key:?}"
            );
        }
        assert_eq!(
            super::branch_settings_back("feat", &[]).map(|r| r.len()),
            Some(0)
        );
    }
}

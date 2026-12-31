//! Branches, remote branches, tags and stashes, with each branch's distance from its upstream.

use std::collections::BinaryHeap;

use gix::bstr::{BStr, BString, ByteSlice};
use gix::hash::ObjectId;
use gix::refs::FullNameRef;
use gix::revwalk::graph::Commit;
use serde::Serialize;

use super::flow::{self, Flow};
use super::upstream::{Upstream, validated_with};
use super::worktrees::{self, WorktreeInfo};
use super::{lossy, read_error};
use crate::{HeadState, Repo, Result};

/// What a reference label stands for.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub enum RefKind {
    /// The commit HEAD points at. A detached HEAD has this label and no `Local` one.
    Head,
    /// A local branch (`refs/heads/`).
    Local,
    /// A remote-tracking branch (`refs/remotes/`), its remote's `HEAD` pointer aside.
    Remote,
    /// A tag (`refs/tags/`), lightweight or annotated.
    Tag,
    /// Another worktree's HEAD; the label's name is that worktree's path.
    Worktree,
}

/// A reference by its short name, e.g. "main", "origin/main", "v1.0".
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct RefLabel {
    /// The short name, decoded lossily: repository text. For a `Worktree` label, the
    /// worktree's path.
    pub name: String,
    /// What the label stands for.
    pub kind: RefKind,
}

/// A remote branch or tag and the commit it points at, for the sidebar.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct RefTarget {
    /// The short name, e.g. "origin/main" or "v1.0".
    pub name: String,
    /// The commit, after peeling annotated tags. `None` when the reference ends at
    /// something other than a commit (a tag on a blob or tree) or cannot be read.
    pub oid: Option<String>,
}

/// A local branch and where it stands against its upstream.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct BranchInfo {
    /// The short name, without `refs/heads/`, decoded lossily.
    pub name: String,
    /// The commit it points at, full id: its stored id when that commit is missing, so
    /// the branch can still be seen and deleted.
    pub oid: String,
    /// The short name of the configured upstream, e.g. "origin/main". `None` when no upstream
    /// is configured or the configured upstream reference does not exist; `ahead` and
    /// `behind` are then 0.
    pub upstream: Option<String>,
    /// True when an upstream is configured (`branch.<name>.remote` or `.merge` is set),
    /// whether or not Git can resolve it to a reference. A push sets the upstream exactly
    /// when this is false (`RepoWriter::push_target`): see [`upstream_settings`].
    pub upstream_configured: bool,
    /// `branch.<name>.remote` when it is exactly a configured remote's name, or `.` for a
    /// local upstream; `None` when unset, empty, or naming no configured remote. The same
    /// settings the push and the pull decide from ([`upstream_settings`]); a value written
    /// by hand that is none of these is never carried (it could hold a token).
    pub upstream_remote: Option<String>,
    /// The branch on the upstream's remote: see [`upstream_branch`], the function the push
    /// and the pull decide from too. `None` when `branch.<name>.merge` is unset, set more
    /// than once, or not `refs/heads/` and a valid branch name.
    pub upstream_branch: Option<String>,
    /// The upstream as push and pull use it, validated ([`upstream_of`]): a branch on a
    /// listed remote, or a branch of this repository; `None` when unset or invalid. Always
    /// sent; optional only to the interface's type, so a references read built by hand may
    /// leave it out.
    ///
    /// [`upstream_of`]: super::upstream::upstream_of
    #[specta(optional)]
    pub upstream_kind: Option<Upstream>,
    /// Commits on this branch that are not on its upstream.
    pub ahead: u32,
    /// Commits on the upstream that are not on this branch.
    pub behind: u32,
    /// HEAD is on this branch in the worktree this tab shows.
    pub is_head: bool,
    /// The path of the other worktree this branch is checked out in; `None` when it is
    /// checked out nowhere or in the worktree this tab shows.
    pub worktree: Option<String>,
}

/// One entry of the stash, `stash@{index}`.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct StashInfo {
    /// Its place, 0 for the newest: `stash@{index}`.
    pub index: u32,
    /// The stash's reflog message, decoded lossily: repository text.
    pub message: String,
    /// The stash commit's full id.
    pub oid: String,
}

/// Every reference the sidebar shows. Lists are sorted by name; stashes newest first.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct Refs {
    /// Where HEAD points.
    pub head: HeadState,
    /// The local branches, by name, each with its upstream's counts.
    pub locals: Vec<BranchInfo>,
    /// The remote-tracking branches, by name, without each remote's `HEAD` pointer.
    pub remotes: Vec<RefTarget>,
    /// The tags, by name.
    pub tags: Vec<RefTarget>,
    /// The stash entries, newest first.
    pub stashes: Vec<StashInfo>,
    /// The names of the configured remotes, sorted, whether or not any of their branches
    /// has been fetched (a remote added a moment ago has none). A hand-written `[remote
    /// "."]` is left out: Git reads `.` as this repository, so nothing can be done with it.
    pub remote_names: Vec<String>,
    /// The active remote: only a default now (the first push's and the set-upstream
    /// dialog's choice, `Push tag`, and the pull requests of a branch with no upstream): see
    /// [`choose_active_remote`]. `None`
    /// when there is no remote.
    pub active_remote: Option<String>,
    /// With HEAD on a branch that has no commits yet (it is then not in `locals`), its
    /// upstream when `branch.<name>.merge` names a branch ([`upstream_branch`]); `None` on
    /// any other HEAD, and when it names none. The pull decides from the same settings,
    /// validated ([`upstream_of`](super::upstream::upstream_of)).
    pub unborn_upstream: Option<UnbornUpstream>,
    /// Every worktree of the repository, the main one first: see [`worktrees::list`].
    pub worktrees: Vec<WorktreeInfo>,
    /// Where each configured remote points, in the order of `remote_names`: see
    /// [`RemoteAddress`]. Always sent; optional only to the interface's type, so a
    /// references read built by hand may leave it out.
    #[specta(optional)]
    pub remote_addresses: Vec<RemoteAddress>,
    /// The git flow settings: see [`flow`](super::flow). `None` when neither of its branch keys
    /// is set. Left out when `None`, so a references read built by hand may leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<Flow>,
}

/// Where a configured remote points, for its line's tip and the `Change address…` dialog.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct RemoteAddress {
    /// The remote's name, as in `Refs::remote_names`.
    pub name: String,
    /// Its first `remote.<name>.url`, with every part that may hold a user name, a
    /// password or a token taken out (the user `git` of an SSH address stays); `None`
    /// when it has none or it is not text.
    pub address: Option<String>,
    /// It has a separate push address (`remote.<name>.pushurl`).
    pub separate_push: bool,
    /// Its stored address holds a password or a token, which `address` leaves out: a
    /// change of address removes it, and cannot be undone. Never the secret, nor its
    /// length.
    pub holds_secret: bool,
    /// `address` leaves out a user name that is no secret (`deploy@host:…`; never the
    /// user `git`): a change of address prefilled with `address` drops it. Never the
    /// name. Optional to the interface's type only, and sent only when true.
    #[specta(optional)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drops_user: bool,
}

/// The upstream of the branch HEAD is on when it has no commits yet: see
/// [`Refs::unborn_upstream`].
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct UnbornUpstream {
    /// As [`BranchInfo::upstream_remote`]: the configured remote's name or `.`, `None`
    /// for a value naming no configured remote (never carried; it could hold a token).
    pub remote: Option<String>,
    /// As [`BranchInfo::upstream_branch`]; always known here.
    pub branch: String,
}

/// Reads HEAD, the local branches with their upstream counts, remote branches, tags and stashes.
pub fn list(repo: &Repo) -> Result<Refs> {
    let gix = repo.gix_for_read()?;
    let head = crate::repo::head_state(&gix)?;
    let platform = gix
        .references()
        .map_err(|e| read_error("Could not read the references.", e))?;
    let head_branch = match &head {
        HeadState::Branch(name) => Some(name.as_str()),
        _ => None,
    };

    let read = worktrees::read(&gix);
    // Where a branch is checked out, as Git counts it: on a worktree's HEAD, or being
    // rebased there (`worktrees::holding`'s rule).
    let elsewhere = |branch: &str| {
        read.iter()
            .find(|w| {
                !w.info.is_current
                    && (w.info.branch.as_deref() == Some(branch)
                        || w.rebasing.as_deref() == Some(branch))
            })
            .map(|w| w.info.path.clone())
    };
    let worktrees: Vec<WorktreeInfo> = read.iter().map(|w| w.info.clone()).collect();
    let remote_names = remote_names(&gix);
    let cache = gix.commit_graph_if_enabled().ok().flatten();
    let mut graph = gix.revision_graph::<Commit<u8>>(cache.as_ref());
    let mut locals = Vec::new();
    let iter = platform
        .local_branches()
        .map_err(|e| read_error("Could not read the branches.", e))?;
    // A ref file that cannot be read or decoded is skipped, as `git for-each-ref` does.
    for mut reference in iter.flatten() {
        // A branch whose commit is missing is still listed by its stored id, so it can be
        // seen and deleted.
        let stored = reference.target().try_id().map(ToOwned::to_owned);
        let Some(id) = reference.peel_to_id().ok().map(|id| id.detach()).or(stored) else {
            continue;
        };
        let name = short(reference.name());
        let settings = upstream_settings(&gix, reference.name().shorten());
        let upstream_configured = settings.configured();
        let upstream_remote = carried_remote(&settings, &remote_names);
        let upstream_branch = upstream_branch(&gix, reference.name().shorten());
        let upstream_kind = validated_with(&settings, upstream_branch.clone(), &remote_names);
        let (upstream, ahead, behind) =
            upstream_counts(&gix, &mut graph, reference.name(), &settings, id);
        locals.push(BranchInfo {
            is_head: head_branch == Some(name.as_str()),
            worktree: elsewhere(&name),
            name,
            oid: id.to_string(),
            upstream,
            upstream_configured,
            upstream_remote,
            upstream_branch,
            upstream_kind,
            ahead,
            behind,
        });
    }

    let mut remotes = Vec::new();
    let iter = platform
        .remote_branches()
        .map_err(|e| read_error("Could not read the remote branches.", e))?;
    for mut reference in iter.flatten() {
        // `origin/HEAD` only names another remote branch.
        if reference.target().try_name().is_some() {
            continue;
        }
        remotes.push(RefTarget {
            name: short(reference.name()),
            oid: peeled_commit(&gix, &mut reference),
        });
    }

    let mut tags = Vec::new();
    let iter = platform
        .tags()
        .map_err(|e| read_error("Could not read the tags.", e))?;
    for mut reference in iter.flatten() {
        tags.push(RefTarget {
            name: short(reference.name()),
            oid: peeled_commit(&gix, &mut reference),
        });
    }

    let unborn_upstream = match &head {
        HeadState::Unborn(name) => {
            let settings = upstream_settings(&gix, name.as_str().into());
            upstream_branch(&gix, name.as_str().into()).map(|branch| UnbornUpstream {
                remote: carried_remote(&settings, &remote_names),
                branch,
            })
        }
        _ => None,
    };

    let flow = flow::read(&gix, |name| locals.iter().any(|b| b.name == name));
    let active_remote = active_remote(&gix, &remote_names);
    let listed: Vec<String> = remote_names.into_iter().filter(|n| n != ".").collect();

    Ok(Refs {
        head,
        flow,
        unborn_upstream,
        locals,
        remotes,
        tags,
        stashes: stashes(&gix)?,
        active_remote,
        remote_addresses: remote_addresses(&gix, &listed),
        remote_names: listed,
        worktrees,
    })
}

/// Each of `names`' address, read in-process from the configuration the references read
/// already holds: no Git process.
fn remote_addresses(gix: &gix::Repository, names: &[String]) -> Vec<RemoteAddress> {
    let config = gix.config_snapshot();
    let config = config.plumbing();
    names
        .iter()
        .map(|name| {
            let sub = name.as_bytes().as_bstr();
            let stored = stored_address(config, name);
            let holds_secret = stored.as_deref().is_some_and(|v| {
                // `remote.<n>.url`: an address.
                use crate::write::remote_address::{SettingKind, holds_secret_in};
                holds_secret_in(SettingKind::Address, v)
            });
            RemoteAddress {
                name: name.clone(),
                address: stored.as_deref().map(crate::write::remote_address::cut),
                separate_push: config.strings_by("remote", Some(sub), "pushurl").is_some(),
                holds_secret,
                drops_user: !holds_secret
                    && stored
                        .as_deref()
                        .is_some_and(crate::write::remote_address::cut_drops_user),
            }
        })
        .collect()
}

/// Remote `name`'s first `remote.<name>.url`, as stored, when it is UTF-8; `None` when it
/// has none. Untrusted, and may hold a password or a token: never shown or logged as it
/// is. The references read and the pull request read take a remote's address from here.
pub(crate) fn stored_address(config: &gix::config::File, name: &str) -> Option<String> {
    config
        .strings_by("remote", Some(name.as_bytes().as_bstr()), "url")
        .and_then(|urls| urls.into_iter().next())
        .and_then(|url| String::from_utf8(url.into()).ok())
}

/// The configuration key that holds the person's choice of active remote, in the
/// repository's own configuration. Its value is never passed to Git: it is only compared
/// with the configured remotes' names.
pub const ACTIVE_REMOTE_KEY: &str = "perseus.activeRemote";

/// The key the app wrote before its rename (memegit, up to 0.2.5), read in place of
/// [`ACTIVE_REMOTE_KEY`] while that one is absent, exactly as that one is read: from the
/// repository's own configuration, and only compared with the configured remotes' names.
/// Never written nor removed: another copy of the old app may still use it.
pub const OLD_ACTIVE_REMOTE_KEY: &str = "memegit.activeRemote";

/// Whether configured remote `name` can be the active remote: not empty, not starting with
/// `-` (Git could read it as an option), and not `.` (Git reads `branch.<b>.remote = .` as
/// this repository, so it would be taken for a local upstream). The read and the writes
/// decide from this one rule, through [`choose_active_remote`] and
/// [`RepoWriter::remote_set_active`](crate::write::RepoWriter::remote_set_active).
pub(crate) fn is_usable_remote(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('-') && name != "."
}

/// The active remote among `names` (the configured remotes): `chosen` (the value of
/// [`ACTIVE_REMOTE_KEY`]) when it is, byte for byte, one of them; else `origin` when
/// configured; else the first by name, in byte order; else none. Only a name
/// [`is_usable_remote`] accepts is ever the active remote.
pub(crate) fn choose_active_remote(chosen: Option<&str>, names: &[String]) -> Option<String> {
    let usable = || names.iter().filter(|n| is_usable_remote(n));
    chosen
        .and_then(|chosen| usable().find(|n| *n == chosen))
        .or_else(|| usable().find(|n| *n == "origin"))
        .or_else(|| usable().min())
        .cloned()
}

/// The active remote among `names`, the choice read in-process from the repository's own
/// configuration file only (as `git config --local --get` reads it: not the global or
/// system files, nor files it includes). The references read and the writes both use it,
/// so they cannot disagree; reading in-process, the value never reaches a logged command's
/// output.
pub(crate) fn active_remote(gix: &gix::Repository, names: &[String]) -> Option<String> {
    if names.is_empty() {
        return None;
    }
    choose_active_remote(chosen_remote(gix).as_deref(), names)
}

/// The value the resolver reads ([`active_remote`]) when it is UTF-8: [`ACTIVE_REMOTE_KEY`]'s,
/// or, while that key is absent from the repository's own configuration,
/// [`OLD_ACTIVE_REMOTE_KEY`]'s. Untrusted: only compared with the configured remotes' names.
pub(crate) fn chosen_remote(gix: &gix::Repository) -> Option<String> {
    let snapshot = gix.config_snapshot();
    let own = |key: &str| {
        snapshot.plumbing().string_filter(key, |meta| {
            meta.source == gix::config::Source::Local && meta.level == 0
        })
    };
    let chosen = own(ACTIVE_REMOTE_KEY).or_else(|| own(OLD_ACTIVE_REMOTE_KEY))?;
    String::from_utf8(chosen.into()).ok()
}

/// The value of [`ACTIVE_REMOTE_KEY`] alone in the repository's own configuration, when it
/// is UTF-8 (never the old key's): what a write that removes the key acts on. Untrusted.
pub(crate) fn chosen_remote_new_key(gix: &gix::Repository) -> Option<String> {
    let chosen = gix
        .config_snapshot()
        .plumbing()
        .string_filter(ACTIVE_REMOTE_KEY, |meta| {
            meta.source == gix::config::Source::Local && meta.level == 0
        })?;
    String::from_utf8(chosen.into()).ok()
}

/// `settings.remote` as [`BranchInfo::upstream_remote`] carries it: when it is, byte for
/// byte, `.` or one of `remote_names` that may reach Git ([`is_usable_remote`]); `None`
/// for anything else, a value that is not UTF-8 included.
pub(crate) fn carried_remote(
    settings: &UpstreamSettings,
    remote_names: &[String],
) -> Option<String> {
    let remote = settings.remote.as_ref()?;
    if remote.as_slice() == b"." {
        return Some(".".into());
    }
    remote_names
        .iter()
        .find(|n| n.as_bytes() == remote.as_slice() && is_usable_remote(n))
        .cloned()
}

/// The configured remotes' names, sorted; one that is not text is left out.
pub(crate) fn remote_names(gix: &gix::Repository) -> Vec<String> {
    gix.remote_names()
        .into_iter()
        .filter_map(|name| std::str::from_utf8(name.as_ref()).ok().map(str::to_string))
        .collect()
}

/// The commit `reference` ends at after peeling tags; `None` for any other object.
fn peeled_commit(gix: &gix::Repository, reference: &mut gix::Reference<'_>) -> Option<String> {
    let id = reference.peel_to_id().ok()?.detach();
    let header = gix.find_header(id).ok()?;
    (header.kind() == gix::object::Kind::Commit).then(|| id.to_string())
}

/// A reference's name without its `refs/heads/`, `refs/remotes/` or `refs/tags/` prefix.
fn short(name: &FullNameRef) -> String {
    lossy(name.shorten())
}

/// The full name of the remote-tracking reference configured as `branch`'s upstream;
/// `None` when no upstream is configured. The reference need not exist.
fn tracking_name(gix: &gix::Repository, branch: &FullNameRef) -> Option<gix::refs::FullName> {
    gix.branch_remote_tracking_ref_name(branch, gix::remote::Direction::Fetch)?
        .ok()
}

/// The branch a `branch.<name>.merge` value names: the value without `refs/heads/`, when
/// it has that prefix and the whole is a valid branch reference whose short name does not
/// start with `-` (as the branch commands require); `None` otherwise.
pub(crate) fn branch_of_merge(merge: &str) -> Option<String> {
    let short = merge.strip_prefix("refs/heads/")?;
    if short.is_empty() || short.starts_with('-') {
        return None;
    }
    gix::validate::reference::branch_name(merge.into()).ok()?;
    Some(short.to_string())
}

/// The branch local branch `name`'s upstream names on its remote: `branch.<name>.merge`
/// when it is set exactly once, as `refs/heads/NAME` with NAME a valid branch name
/// ([`branch_of_merge`]); `None` otherwise. Several values are none (Git's `pull` would
/// merge every one). Read from the configuration alone, never from how a fetch refspec
/// maps it, so it holds in single-branch and shallow clones. The references read, the
/// push and the pull all decide from this one function; a raw value that fails it is
/// never carried, placed in an argument or logged.
pub(crate) fn upstream_branch(gix: &gix::Repository, name: &BStr) -> Option<String> {
    let config = gix.config_snapshot();
    let values = config
        .plumbing()
        .strings_by("branch", Some(name), "merge")?;
    let [one] = values.as_slice() else {
        return None;
    };
    let value = gix::config::value::normalize(AsRef::<BStr>::as_ref(one));
    branch_of_merge(std::str::from_utf8(value.as_ref()).ok()?)
}

/// A local branch's upstream as its configuration states it, whether or not Git can
/// resolve it to a reference (it cannot when the remote is gone, is an address, or its
/// fetch refspec does not cover the branch). Raw bytes: untrusted, only compared.
pub(crate) struct UpstreamSettings {
    /// `branch.<name>.remote` (the last value), byte for byte; `.` for a local upstream.
    pub remote: Option<BString>,
    /// Every value of `branch.<name>.remote` is UTF-8 (or there is none). Gix's own
    /// upstream lookups panic on one that is not, so they are asked only when this holds;
    /// otherwise the remote counts as unset wherever it would be carried or resolved.
    pub remote_is_text: bool,
    /// `branch.<name>.merge`, byte for byte.
    pub merge: Option<BString>,
}

impl UpstreamSettings {
    /// Either setting is there: the branch has an upstream configured, and a push must not
    /// set one (`--set-upstream` would rewrite both). The references read and the push
    /// decide from this one definition.
    pub fn configured(&self) -> bool {
        self.remote.is_some() || self.merge.is_some()
    }
}

/// `branch.<name>.remote` and `.merge`, from the configuration (every file Git reads, as
/// Git's own upstream lookup does), read once each as bytes.
pub(crate) fn upstream_settings(gix: &gix::Repository, name: &BStr) -> UpstreamSettings {
    let config = gix.config_snapshot();
    let plumbing = config.plumbing();
    let remotes = plumbing.strings_by("branch", Some(name), "remote");
    let remote_is_text = remotes
        .iter()
        .flatten()
        .all(|v| std::str::from_utf8(v.as_ref()).is_ok());
    UpstreamSettings {
        remote: remotes.and_then(|mut v| v.pop()),
        remote_is_text,
        merge: plumbing.string_by("branch", Some(name), "merge"),
    }
}

/// Where local branch `branch` (its full name, at commit `id`, its upstream configured as
/// `settings` say) stands against its upstream, as the branch list shows it: the
/// upstream's short name, the commits ahead and the commits behind. `(None, 0, 0)` when no
/// upstream is configured or its reference does not exist; a commit that cannot be read
/// leaves the counts at 0. The one way the core counts a branch's distance from its
/// upstream: the references read and the finish plan's notes both ask it.
///
/// `graph` caches decoded commits between calls; its flags are reset here.
pub(crate) fn upstream_counts(
    gix: &gix::Repository,
    graph: &mut gix::revwalk::Graph<'_, '_, Commit<u8>>,
    branch: &FullNameRef,
    settings: &UpstreamSettings,
    id: ObjectId,
) -> (Option<String>, u32, u32) {
    // Gix panics on a remote's name that is not UTF-8: such a value is never given to it.
    let tracking = settings
        .remote_is_text
        .then(|| tracking_name(gix, branch))
        .flatten();
    match tracking.and_then(|t| upstream_at(gix, &t)) {
        Some((upstream_name, upstream_id)) => {
            // A commit that cannot be read leaves this one branch uncounted.
            let (ahead, behind) = ahead_behind(graph, id, upstream_id).unwrap_or((0, 0));
            (Some(upstream_name), ahead, behind)
        }
        None => (None, 0, 0),
    }
}

/// The upstream `tracking`, if it exists: its short name and the commit it points at.
fn upstream_at(
    gix: &gix::Repository,
    tracking: &gix::refs::FullName,
) -> Option<(String, ObjectId)> {
    let mut reference = gix.try_find_reference(tracking.as_ref()).ok()??;
    let id = reference.peel_to_id().ok()?.detach();
    Some((short(tracking.as_ref()), id))
}

/// Reached from the local tip.
const LOCAL: u8 = 1;
/// Reached from the upstream tip.
const UPSTREAM: u8 = 2;
/// Reached from both tips: a shared ancestor, counted on neither side. Also the mask of
/// the two reach flags.
const BOTH: u8 = LOCAL | UPSTREAM;
/// Waiting in the queue.
const QUEUED: u8 = 4;
/// Already taken from the queue and counted.
const SEEN: u8 = 8;

/// How far [`walk`] may go.
#[derive(Clone, Copy, Debug)]
pub(crate) struct WalkLimits {
    /// Gives up once it has taken this many commits from the queue; `None`: never.
    pub commits: Option<usize>,
    /// Gives up when a commit it must read is not in the repository (the edge of a
    /// shallow clone), where counts would be wrong. Otherwise the walk ends quietly on
    /// that path.
    pub stop_at_missing: bool,
}

impl WalkLimits {
    /// No limit, and a missing commit ends only its own path: the branch list's counts.
    pub const NONE: Self = Self {
        commits: None,
        stop_at_missing: false,
    };
}

/// What [`walk`] found between two commits.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Walk {
    /// Commits reachable from the first commit but not the second.
    pub ahead: u32,
    /// Commits reachable from the second commit but not the first.
    pub behind: u32,
    /// Whether a commit counted in `ahead` is a merge.
    pub ahead_merge: bool,
    /// Whether the two commits share a commit at all (both are one commit, or the walk
    /// reached a commit from both).
    pub shared: bool,
    /// The walk stopped at one of its [`WalkLimits`]: the other fields mean nothing.
    pub gave_up: bool,
}

/// Counts commits reachable from `local` but not `upstream` (ahead), and the reverse
/// (behind), for the branch list: no limit, and a commit missing in a shallow clone ends
/// only its own path.
///
/// `graph` caches decoded commits between branches; its flags are reset here.
fn ahead_behind(
    graph: &mut gix::revwalk::Graph<'_, '_, Commit<u8>>,
    local: ObjectId,
    upstream: ObjectId,
) -> Result<(u32, u32)> {
    let walk = walk(graph, local, upstream, WalkLimits::NONE)?;
    Ok((walk.ahead, walk.behind))
}

/// The counts and flags of one [`walk`] while it runs.
struct Counts {
    /// Commits counted as reachable from the local tip only.
    ahead: u32,
    /// Commits counted as reachable from the upstream tip only.
    behind: u32,
    /// Merge commits among those counted in `ahead`.
    ahead_merges: u32,
    /// Queued commits reachable from one side only.
    one_sided: usize,
    /// A commit to be read was not in the repository.
    missing: bool,
    /// A commit was reached from both sides.
    shared: bool,
}

/// Counts commits reachable from `local` but not `upstream` (ahead), and the reverse
/// (behind), and whether a commit counted ahead is a merge. Walks newest first from both
/// tips and stops once every queued commit is reachable from both and older than every
/// commit counted, so only the commits since the two sides diverged are read. Commits
/// with equal times (common in scripted history) are walked until a shared ancestor could
/// no longer be miscounted. It gives up as `limits` say.
///
/// `graph` caches decoded commits between calls; its flags are reset here.
pub(crate) fn walk(
    graph: &mut gix::revwalk::Graph<'_, '_, Commit<u8>>,
    local: ObjectId,
    upstream: ObjectId,
    limits: WalkLimits,
) -> Result<Walk> {
    if local == upstream {
        return Ok(Walk {
            shared: true,
            ..Walk::default()
        });
    }
    graph.clear_commit_data(|flags| *flags = 0);
    let mut queue = BinaryHeap::new();
    let mut counts = Counts {
        ahead: 0,
        behind: 0,
        ahead_merges: 0,
        one_sided: 0,
        missing: false,
        shared: false,
    };
    let gave_up = Walk {
        gave_up: true,
        ..Walk::default()
    };
    // The oldest commit time counted as ahead or behind.
    let mut oldest_counted = i64::MAX;
    let mut taken = 0usize;

    for (id, side) in [(local, LOCAL), (upstream, UPSTREAM)] {
        mark(graph, &mut queue, &mut counts, id, side)?;
    }
    while let Some(&(time, _)) = queue.peek() {
        if counts.missing && limits.stop_at_missing {
            return Ok(gave_up);
        }
        // Every queued commit is shared and older than all counted ones: none of their
        // ancestors can be a counted commit (barring clock skew), so the counts are final.
        if counts.one_sided == 0 && time < oldest_counted {
            break;
        }
        if limits.commits.is_some_and(|limit| taken >= limit) {
            return Ok(gave_up);
        }
        let Some((_, id)) = queue.pop() else { break };
        taken += 1;
        let Some(commit) = graph.get_mut(&id) else {
            continue;
        };
        let side = commit.data & BOTH;
        commit.data = (commit.data & !QUEUED) | SEEN;
        match side {
            LOCAL => {
                counts.ahead += 1;
                if commit.parents.len() > 1 {
                    counts.ahead_merges += 1;
                }
            }
            UPSTREAM => counts.behind += 1,
            _ => {}
        }
        if side != BOTH {
            counts.one_sided -= 1;
            oldest_counted = oldest_counted.min(time);
        }
        let parents = commit.parents.clone();
        for parent in parents {
            mark(graph, &mut queue, &mut counts, parent, side)?;
        }
    }
    if counts.missing && limits.stop_at_missing {
        return Ok(gave_up);
    }
    Ok(Walk {
        ahead: counts.ahead,
        behind: counts.behind,
        ahead_merge: counts.ahead_merges > 0,
        shared: counts.shared,
        gave_up: false,
    })
}

/// Adds the `side` flags to commit `id` and queues it if that changed anything. A commit
/// already counted as one-sided that turns out to be reachable from both (clock skew made the
/// walk reach it early) is uncounted, a merge among them too, and walked again so its
/// ancestors learn it too.
fn mark(
    graph: &mut gix::revwalk::Graph<'_, '_, Commit<u8>>,
    queue: &mut BinaryHeap<(i64, ObjectId)>,
    counts: &mut Counts,
    id: ObjectId,
    side: u8,
) -> Result<()> {
    let commit = graph
        .get_or_insert_commit(id, |_| {})
        .map_err(|e| read_error("Could not read a commit.", e))?;
    let Some(commit) = commit else {
        // Missing in a shallow clone: the walk ends here on this path.
        counts.missing = true;
        return Ok(());
    };
    let before = commit.data;
    let after = before | side;
    if after & BOTH == before & BOTH {
        return Ok(());
    }
    commit.data = after;
    if after & BOTH == BOTH {
        counts.shared = true;
    }
    let time = commit.commit_time;
    if before & QUEUED != 0 {
        if after & BOTH == BOTH && before & BOTH != 0 {
            counts.one_sided -= 1;
        }
        return Ok(());
    }
    if before & SEEN != 0 {
        match before & BOTH {
            LOCAL => {
                counts.ahead -= 1;
                if commit.parents.len() > 1 {
                    counts.ahead_merges -= 1;
                }
            }
            UPSTREAM => counts.behind -= 1,
            _ => {}
        }
    }
    commit.data |= QUEUED;
    if after & BOTH != BOTH {
        counts.one_sided += 1;
    }
    queue.push((time, id));
    Ok(())
}

/// The entries of the `refs/stash` reflog, newest first.
fn stashes(gix: &gix::Repository) -> Result<Vec<StashInfo>> {
    let Some(reference) = gix
        .try_find_reference("refs/stash")
        .map_err(|e| read_error("Could not read the stash.", e))?
    else {
        return Ok(Vec::new());
    };
    let mut platform = reference.log_iter();
    let Some(lines) = platform
        .rev()
        .map_err(|e| read_error("Could not read the stash.", e))?
    else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for line in lines {
        let line = line.map_err(|e| read_error("Could not read a stash entry.", e))?;
        out.push(StashInfo {
            index: out.len() as u32,
            message: lossy(line.message.as_ref()),
            oid: line.new_oid.to_string(),
        });
    }
    Ok(out)
}

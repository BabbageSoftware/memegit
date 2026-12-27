//! Where a walk of the history starts in each [`GraphScope`]: the references read once, in
//! the order both the graph's walk and the search of the whole history take them.

use gix::bstr::{BString, ByteSlice};
use gix::hash::ObjectId;

use super::GraphScope;
use crate::read::refs::RefKind;

/// One reference a walk can start from.
pub(super) struct Tip {
    /// The full name (`refs/heads/main`); the references are sorted by it.
    pub full: BString,
    /// Local branch, remote branch or tag.
    pub kind: RefKind,
    /// The short name, decoded lossily.
    pub name: String,
    /// The commit (or other object) it points at, peeled; the target itself when peeling
    /// fails, so a missing object is still reported.
    pub id: ObjectId,
}

/// The references of one repository as a walk reads them.
pub(super) struct Tips {
    /// HEAD's commit, when HEAD points at one.
    pub head: Option<ObjectId>,
    /// The upstream's commit of the branch HEAD is on (see [`super::store::upstream_of`]),
    /// when it has one that exists; read in `CurrentBranch` only.
    pub upstream: Option<ObjectId>,
    /// Every local branch, remote branch (not a symbolic one such as `origin/HEAD`) and
    /// tag that can be read, sorted by full name.
    pub refs: Vec<Tip>,
    /// Every other worktree's HEAD: its path and its commit.
    pub worktrees: Vec<(String, ObjectId)>,
}

impl Tips {
    /// Reads HEAD, the references and the other worktrees' HEADs of `gix`, and in
    /// `CurrentBranch` (only) the upstream. `None` when `stopped` says so while the
    /// references are read (asked once per reference).
    pub(super) fn read(
        gix: &gix::Repository,
        scope: GraphScope,
        stopped: impl Fn() -> bool,
    ) -> Option<Tips> {
        let mut head = None;
        let mut upstream = None;
        if let Ok(h) = gix.head() {
            head = h.id().map(|id| id.detach());
            if scope == GraphScope::CurrentBranch
                && let Some(branch) = h.referent_name()
            {
                upstream = super::store::upstream_of(gix, branch);
            }
        }
        let mut refs = Vec::new();
        if let Ok(platform) = gix.references() {
            let lists = [
                (platform.local_branches(), RefKind::Local),
                (platform.remote_branches(), RefKind::Remote),
                (platform.tags(), RefKind::Tag),
            ];
            for (iter, kind) in lists {
                let Ok(iter) = iter else { continue };
                // A reference that cannot be read has no label; the rest still show.
                for mut reference in iter.flatten() {
                    if stopped() {
                        return None;
                    }
                    // `origin/HEAD` only names another remote branch.
                    if kind == RefKind::Remote && reference.target().try_name().is_some() {
                        continue;
                    }
                    // Peeling fails for a missing object: keep the id so the walk reports it.
                    let target = reference.target().try_id().map(ToOwned::to_owned);
                    let Some(id) = reference.peel_to_id().ok().map(|id| id.detach()).or(target)
                    else {
                        continue;
                    };
                    refs.push(Tip {
                        full: reference.name().as_bstr().to_owned(),
                        kind: kind.clone(),
                        name: reference.name().shorten().to_str_lossy().into_owned(),
                        id,
                    });
                }
            }
        }
        refs.sort_by(|a, b| a.full.cmp(&b.full));
        let worktrees = crate::read::worktrees::list(gix)
            .into_iter()
            .filter(|w| !w.is_current)
            .filter_map(|w| {
                let id = ObjectId::from_hex(w.head.as_deref()?.as_bytes()).ok()?;
                Some((w.path, id))
            })
            .collect();
        Some(Tips {
            head,
            upstream,
            refs,
            worktrees,
        })
    }

    /// The commits a walk in `scope` starts from, in order. In `All` and `Mine`: HEAD's
    /// commit first, then every reference's by full name, then every other worktree's
    /// HEAD. In `CurrentBranch`: HEAD's commit, then its branch's upstream's.
    pub(super) fn starts(&self, scope: GraphScope) -> Vec<ObjectId> {
        let mut starts: Vec<ObjectId> = self.head.into_iter().collect();
        if scope == GraphScope::CurrentBranch {
            starts.extend(self.upstream);
        } else {
            starts.extend(self.refs.iter().map(|r| r.id));
            starts.extend(self.worktrees.iter().map(|(_, id)| *id));
        }
        starts
    }
}

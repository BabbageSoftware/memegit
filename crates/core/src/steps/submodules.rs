//! The submodules a step left behind: GitPerseus never updates a submodule's working tree
//! (the runner turns `submodule.recurse` off, see
//! [`KEEPS_SUBMODULE_RECURSE`](crate::write::runner)), so after a step that moved HEAD
//! (a switch, a pull, a merge, a rebase, a reset, an undo) a submodule can be checked out
//! at another commit than the one HEAD now records. The person is told once, through
//! [`RepoWriter::on_submodules_left_behind`](crate::write::RepoWriter), so that the
//! changes panel's row for it is not taken for their own change.
//!
//! A submodule counts only when the step left it behind: HEAD's new commit records
//! another commit for its path than HEAD's old commit did, the index stages that same new
//! commit, and the submodule is checked out at another commit than the new one. A
//! submodule the person moved themselves does not count: one whose commit the branch
//! records the same on both sides, or whose own move is staged (after an undo or a soft
//! reset of the commit that recorded it). Nor does a conflicted one. A submodule that was
//! never initialised here (no `.git` in its folder) is not looked at; a `.git` file that
//! points elsewhere is followed, read only.
//!
//! The look runs on its own after the write has freed the repository's turn
//! (`RepoWriter::tell_left_behind`), so it delays neither the write's result nor the next
//! write. Cost: in a repository with no `.gitmodules` file in the working tree one
//! file-system look and nothing else (`worth_a_look`). A submodule `git submodule update`
//! cannot update has an entry there, so none is missed that the notice could help with.
//! Otherwise the index is read once, and for each submodule entry two tree lookups and
//! a read of the submodule's HEAD. Everything is read in-process (gix): no Git program,
//! no hook, no network; each submodule is opened isolated (its own files only).

use gix::ObjectId;

use crate::Repo;
use crate::steps::StepKind;
use crate::steps::record::HeadRecord;

/// Whether a step of `kind` that moved HEAD may leave a submodule behind. A commit
/// records what the index holds, which the person staged: not a submodule the step left.
pub(crate) fn may_leave_behind(kind: StepKind) -> bool {
    !matches!(kind, StepKind::Commit | StepKind::Amend)
}

/// The commit HEAD is at, if any.
fn commit_of(head: &HeadRecord) -> Option<ObjectId> {
    match head {
        HeadRecord::Branch { id, .. } | HeadRecord::Detached(id) => Some(*id),
        HeadRecord::Unborn(_) => None,
    }
}

/// Whether HEAD moved to another commit (from none, too).
pub(crate) fn moved(before: &HeadRecord, after: &HeadRecord) -> bool {
    let after = commit_of(after);
    after.is_some() && commit_of(before) != after
}

/// Whether there is anything to look at: HEAD moved to a commit, and the working tree
/// has a `.gitmodules` (one look at the file system).
pub(crate) fn worth_a_look(repo: &Repo, before: &HeadRecord, after: &HeadRecord) -> bool {
    let after = commit_of(after);
    after.is_some()
        && commit_of(before) != after
        && repo
            .workdir()
            .join(".gitmodules")
            .symlink_metadata()
            .is_ok()
}

/// The paths of the submodules HEAD's move from `before` to `after` left behind (see the
/// module comment), in index order. Empty when [`worth_a_look`] says there is nothing to
/// look at, and when anything cannot be read: the notice is a help, never a failure.
pub(crate) fn left_behind(repo: &Repo, before: &HeadRecord, after: &HeadRecord) -> Vec<String> {
    if !worth_a_look(repo, before, after) {
        return Vec::new();
    }
    let Ok(gix) = repo.gix_for_read() else {
        return Vec::new();
    };
    let tree_of = |id: ObjectId| gix.find_commit(id).ok()?.tree().ok();
    let Some(new_tree) = commit_of(after).and_then(tree_of) else {
        return Vec::new();
    };
    let old_tree = commit_of(before).and_then(tree_of);
    let Ok(index) = gix.index_or_empty() else {
        return Vec::new();
    };
    let recorded = |tree: &gix::Tree<'_>, path: &str| {
        tree.lookup_entry_by_path(path)
            .ok()
            .flatten()
            .filter(|e| e.mode().is_commit())
            .map(|e| e.object_id())
    };
    let mut paths: Vec<String> = Vec::new();
    for entry in index.entries() {
        // A conflicted submodule is the person's to resolve: not told.
        if entry.mode != gix::index::entry::Mode::COMMIT
            || entry.stage() != gix::index::entry::Stage::Unconflicted
        {
            continue;
        }
        let path = entry.path(&index).to_string();
        let Some(new) = recorded(&new_tree, &path) else {
            continue;
        };
        // Staged at another commit than HEAD records: the person's own move (an undone or
        // soft-reset commit of it), which `git submodule update` would undo, not finish.
        if entry.id != new {
            continue;
        }
        if old_tree.as_ref().and_then(|t| recorded(t, &path)) == Some(new) {
            continue;
        }
        let folder = repo.workdir().join(&path);
        // Not checked out here: nothing of it is on disk to be behind.
        if folder.join(".git").symlink_metadata().is_err() {
            continue;
        }
        let at = gix::open_opts(&folder, gix::open::Options::isolated())
            .ok()
            .and_then(|sub| sub.head_id().ok().map(|id| id.detach()));
        if at.is_some_and(|at| at != new) {
            paths.push(path);
        }
    }
    paths
}

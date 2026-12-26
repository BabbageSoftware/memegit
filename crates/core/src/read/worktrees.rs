//! The repository's worktrees, read in-process: a listing of `<common dir>/worktrees` and a
//! few small files per worktree. No Git process is started.

use std::path::{Path, PathBuf};

use gix::bstr::ByteSlice;
use serde::Serialize;

use super::lossy;

/// One worktree of the repository: the main one or a linked one.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct WorktreeInfo {
    /// The absolute path of its folder. Not UTF-8 bytes are replaced: such a worktree is
    /// listed but no operation acts on it.
    pub path: String,
    /// The folder's name.
    pub name: String,
    /// The branch checked out there; `None` when its HEAD is detached.
    pub branch: Option<String>,
    /// The commit its HEAD is at; `None` on a branch with no commits yet or when it cannot
    /// be read.
    pub head: Option<String>,
    /// The main worktree, which can never be removed.
    pub is_main: bool,
    /// The worktree the tab that read this shows.
    pub is_current: bool,
    /// Locked with `git worktree lock`.
    pub locked: bool,
    /// Its folder is gone.
    pub missing: bool,
}

/// A worktree as read, with what the operations need beyond [`WorktreeInfo`].
pub(crate) struct Worktree {
    /// What the interface is shown of it.
    pub info: WorktreeInfo,
    /// The folder, as Git recorded it (canonical when it exists).
    pub folder: PathBuf,
    /// Its git directory (`<common>/worktrees/<id>` for a linked one), canonical.
    pub git_dir: PathBuf,
    /// The branch a rebase in progress there is rebasing (its HEAD is detached meanwhile):
    /// Git counts it as checked out there too.
    pub rebasing: Option<String>,
}

/// Every worktree of `gix`'s repository: the main one first (when the repository has one),
/// then the linked ones by folder name, then by path. A linked worktree whose record cannot
/// be read is left out, as `git worktree list` leaves it out.
pub fn list(gix: &gix::Repository) -> Vec<WorktreeInfo> {
    read(gix).into_iter().map(|w| w.info).collect()
}

/// The worktree branch `name` is checked out in, as Git refuses to move or check out a
/// branch twice: its HEAD is on it, or a rebase there is rebasing it. The one way the core
/// knows where a branch is checked out. A bare main repository is no worktree: its HEAD
/// checks nothing out.
pub(crate) fn holding(gix: &gix::Repository, name: &str) -> Option<Worktree> {
    read(gix)
        .into_iter()
        .find(|w| w.info.branch.as_deref() == Some(name) || w.rebasing.as_deref() == Some(name))
}

/// Every worktree, in `list`'s order, with what the operations need. Reads the worktree
/// records and each one's `HEAD` and rebase files as files, then each branch's reference
/// and its tip object (only to peel a tag); no history is walked.
pub(crate) fn read(gix: &gix::Repository) -> Vec<Worktree> {
    let current = canonical(gix.git_dir());
    let common = canonical(gix.common_dir());
    let mut out = Vec::new();
    if let Some(folder) = main_folder(gix, &common) {
        out.push(describe(gix, folder, common.clone(), &current, true, false));
    }
    let mut linked: Vec<Worktree> = gix
        .worktrees()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|proxy| {
            let folder = proxy.base().ok()?;
            let folder = crate::platform::canonical(&folder).unwrap_or(folder);
            let git_dir = canonical(proxy.git_dir());
            Some(describe(
                gix,
                folder,
                git_dir,
                &current,
                false,
                proxy.is_locked(),
            ))
        })
        .collect();
    linked.sort_by(|a, b| {
        a.info
            .name
            .cmp(&b.info.name)
            .then_with(|| a.folder.cmp(&b.folder))
    });
    out.extend(linked);
    out
}

/// The main worktree's folder: this repository's own when this tab shows it; otherwise the
/// folder holding the common `.git` directory, as `git worktree list` names it. `None` for a
/// bare main repository.
fn main_folder(gix: &gix::Repository, common: &Path) -> Option<PathBuf> {
    if gix.kind() != gix::repository::Kind::LinkedWorkTree {
        return gix.workdir().map(canonical);
    }
    // Seen from a linked worktree: the shared configuration says whether the main
    // repository is bare (its `.git`-named folder then holds no working folder).
    if gix.config_snapshot().boolean("core.bare") == Some(true) {
        return None;
    }
    if common.file_name().is_some_and(|n| n == ".git") {
        return common.parent().map(Path::to_path_buf);
    }
    // A separate git directory: only its configuration knows the working folder.
    gix.main_repo().ok()?.workdir().map(canonical)
}

/// The worktree whose folder is `folder` and whose git directory is `git_dir`: its HEAD,
/// a rebase in progress, and whether the folder is still there. `is_current` when
/// `git_dir` is `current`.
fn describe(
    gix: &gix::Repository,
    folder: PathBuf,
    git_dir: PathBuf,
    current: &Path,
    is_main: bool,
    locked: bool,
) -> Worktree {
    let (branch, head) = head_of(gix, &git_dir);
    let rebasing = rebasing_in(&git_dir);
    let name = match folder.file_name() {
        Some(name) => name.to_string_lossy().into_owned(),
        None => folder.to_string_lossy().into_owned(),
    };
    Worktree {
        info: WorktreeInfo {
            path: folder.to_string_lossy().into_owned(),
            name,
            branch,
            head,
            is_main,
            is_current: git_dir == current,
            locked,
            missing: folder.symlink_metadata().is_err(),
        },
        folder,
        git_dir,
        rebasing,
    }
}

/// The branch a rebase in progress in `git_dir` is rebasing, from its `head-name` file.
fn rebasing_in(git_dir: &Path) -> Option<String> {
    ["rebase-merge/head-name", "rebase-apply/head-name"]
        .iter()
        .find_map(|f| std::fs::read(git_dir.join(f)).ok())
        .and_then(|bytes| {
            bytes
                .trim()
                .strip_prefix(b"refs/heads/")
                .map(|short| lossy(short.as_bstr()))
        })
}

/// The branch and commit of the HEAD file in `git_dir`, read as a file: the branch when it
/// names one under `refs/heads/`, the commit it or the branch points at.
fn head_of(gix: &gix::Repository, git_dir: &Path) -> (Option<String>, Option<String>) {
    let Ok(bytes) = std::fs::read(git_dir.join("HEAD")) else {
        return (None, None);
    };
    let line = bytes.trim();
    if let Some(target) = line.strip_prefix(b"ref:") {
        let target = target.trim();
        let Some(short) = target.strip_prefix(b"refs/heads/") else {
            return (None, None);
        };
        let head = gix
            .try_find_reference(target.as_bstr())
            .ok()
            .flatten()
            .and_then(|mut r| r.peel_to_id().ok().map(|id| id.to_string()));
        return (Some(lossy(short.as_bstr())), head);
    }
    let head = gix::ObjectId::from_hex(line).ok().map(|id| id.to_string());
    (None, head)
}

/// `path` with its symlinks resolved, or as it is when it cannot be (a missing folder).
fn canonical(path: &Path) -> PathBuf {
    crate::platform::canonical(path).unwrap_or_else(|_| path.to_path_buf())
}

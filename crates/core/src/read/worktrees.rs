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
    pub info: WorktreeInfo,
    /// The folder, as Git recorded it (canonical when it exists).
    pub folder: PathBuf,
}

/// Every worktree of `gix`'s repository: the main one first (when the repository has one),
/// then the linked ones by folder name, then by path. A linked worktree whose record cannot
/// be read is left out, as `git worktree list` leaves it out.
pub fn list(gix: &gix::Repository) -> Vec<WorktreeInfo> {
    read(gix).into_iter().map(|w| w.info).collect()
}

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
            let folder = folder.canonicalize().unwrap_or(folder);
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
    if common.file_name().is_some_and(|n| n == ".git") {
        return common.parent().map(Path::to_path_buf);
    }
    // A separate git directory: only its configuration knows the working folder.
    gix.main_repo().ok()?.workdir().map(canonical)
}

fn describe(
    gix: &gix::Repository,
    folder: PathBuf,
    git_dir: PathBuf,
    current: &Path,
    is_main: bool,
    locked: bool,
) -> Worktree {
    let (branch, head) = head_of(gix, &git_dir);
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
    }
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

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

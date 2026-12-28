//! Adding and removing linked worktrees, and the look the removal dialog takes at one.
//!
//! Every refusal about a worktree or a branch checked out in one is known from the
//! worktree list ([`crate::read::worktrees`]) before Git runs; no Git text is matched. A
//! worktree's path from the interface is acted on only when it is, byte for byte, the
//! path of a linked worktree listed in the same write turn, never the main one's; paths
//! reach Git after `--`. A new worktree's folder is a full path outside every worktree's
//! working folder, missing or empty.
//!
//! Removing a worktree and its branch is one step in one write turn: the worktree first,
//! the branch only once that succeeded.

use std::path::{Path, PathBuf};

use gix::ObjectId;
use serde::{Deserialize, Serialize};

use crate::read::read_error;
use crate::read::status::{GitStatus, Status, status};
use crate::read::worktrees::{self, Worktree};
use crate::steps::StepKind;
use crate::steps::engine::blocking;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::{check_branch_name, check_created_branch_name, has_ref};
use crate::write::history_ops::{refused, revision_arg};
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{Repo, Result, platform};

/// The most commits [`look`] counts on a worktree's branch; past it the count stops and
/// [`WorktreeLook::commits_more`] is set.
pub const LOOK_COMMIT_LIMIT: u32 = 10_000;

/// The refusal for a path that is not a listed linked worktree: the path itself, sent by
/// the interface, is never echoed.
pub const NOT_LISTED: &str = "That worktree is no longer listed.";

/// The refusal of a removal whose confirmation no longer describes the worktree.
pub const STALE: &str = "The worktree changed since you confirmed. Open the dialog again.";

/// What a removal would lose, from a look at a linked worktree made when the dialog
/// opens; the removal is given it back and refuses when the worktree changed since.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Debug)]
pub struct WorktreeLook {
    /// Files with changes that are not committed (staged, unstaged, untracked, in
    /// conflict); an untracked folder counts once. 0 for a worktree whose folder is gone.
    pub changed: u32,
    /// Commits on its branch that are on no other local branch and no remote-tracking
    /// branch; with no branch, commits its HEAD reaches that no branch, remote-tracking
    /// branch or tag reaches.
    pub commits: u32,
    /// The count stopped at [`LOOK_COMMIT_LIMIT`]: there are more.
    pub commits_more: bool,
    /// The commit its HEAD is at.
    pub head: Option<String>,
    /// The branch checked out there; `None` when its HEAD is detached. The removal
    /// deletes this branch only, and refuses when another is checked out by then.
    pub branch: Option<String>,
    /// Identifies the set of changed files and their states, to tell a different set
    /// with the same count; empty when nothing changed.
    pub changes: String,
    /// Submodules checked out in it (each with its own repository), deleted with it.
    pub submodules: u32,
}

/// Looks at the linked worktree at `path` (byte for byte as listed): its uncommitted
/// files and the commits only its branch has. Takes no write turn.
///
/// Bounded: one status read of that worktree (as the tab showing it makes on every
/// change), and a walk of at most [`LOOK_COMMIT_LIMIT`] commits.
pub fn look(repo: &Repo, git: &GitStatus, path: &str) -> Result<WorktreeLook> {
    let gix = repo.gix_for_read()?;
    let worktree = linked_at(&gix, path)?;
    look_at(&gix, git, &worktree)
}

/// `look` at `worktree`, already found in the list, through the handle `gix`: also what
/// a removal takes again inside its turn to compare with the dialog's look.
fn look_at(gix: &gix::Repository, git: &GitStatus, worktree: &Worktree) -> Result<WorktreeLook> {
    // Opened once, for its status and its submodules; a worktree that cannot be opened
    // gets the app's sentence, never a count of 0 submodules and Git's refusal.
    let (changed, changes, submodules) = if worktree.info.missing {
        (0, String::new(), 0)
    } else {
        let unopenable = |e: &dyn std::fmt::Display| {
            read_error(
                format!("Could not open the worktree at {}.", worktree.info.path),
                e,
            )
        };
        let opened = Repo::open(&worktree.folder).map_err(|e| unopenable(&e))?;
        let wt_gix = opened.gix_for_read().map_err(|e| unopenable(&e))?;
        let (changed, changes) = changed_files(&status(&opened, git)?);
        (changed, changes, submodules(&wt_gix, worktree))
    };
    // Commits another worktree's HEAD reaches are not lost with this one. A worktree whose
    // folder is gone is left out: a prune (or `git gc`) drops its HEAD, so it keeps nothing.
    let others: Vec<ObjectId> = worktrees::read(gix)
        .iter()
        .filter(|w| w.git_dir != worktree.git_dir && !w.info.missing)
        .filter_map(|w| w.info.head.as_deref())
        .filter_map(|head| ObjectId::from_hex(head.as_bytes()).ok())
        .collect();
    let (commits, commits_more) = match &worktree.info.head {
        Some(head) => only_on(gix, worktree.info.branch.as_deref(), head, others)?,
        None => (0, false),
    };
    Ok(WorktreeLook {
        changed,
        commits,
        commits_more,
        head: worktree.info.head.clone(),
        branch: worktree.info.branch.clone(),
        changes,
        submodules,
    })
}

/// Paths with changes that are not committed, each once; and a digest of every change
/// (its list, kind, path and old path) that tells a different set with the same count.
/// The digest is compared only within one run of the app (look, then the press).
pub(crate) fn changed_files(status: &Status) -> (u32, String) {
    use std::hash::{Hash, Hasher};
    let mut paths: Vec<&str> = status
        .staged
        .iter()
        .chain(&status.unstaged)
        .map(|c| c.path.as_str())
        .chain(status.conflicted.iter().map(String::as_str))
        .collect();
    paths.sort_unstable();
    paths.dedup();
    let count = u32::try_from(paths.len()).unwrap_or(u32::MAX);
    if count == 0 {
        return (0, String::new());
    }
    let mut entries: Vec<String> = status
        .staged
        .iter()
        .map(|c| ('S', c))
        .chain(status.unstaged.iter().map(|c| ('U', c)))
        .map(|(list, c)| {
            format!(
                "{list}{:?}\0{}\0{}",
                c.kind,
                c.path,
                c.old_path.as_deref().unwrap_or("")
            )
        })
        .chain(status.conflicted.iter().map(|p| format!("C\0{p}")))
        .collect();
    entries.sort_unstable();
    let mut hasher = std::hash::DefaultHasher::new();
    entries.hash(&mut hasher);
    (count, format!("{count}:{:016x}", hasher.finish()))
}

/// Submodules checked out in `worktree`, as Git counts them when it refuses to remove a
/// worktree without force: entries of its index that are submodules with their own
/// repository in place; at least 1 when its git directory keeps submodule repositories
/// (`modules`).
fn submodules(opened: &gix::Repository, worktree: &Worktree) -> u32 {
    let populated = opened.index_or_empty().ok().map_or(0, |index| {
        index
            .entries()
            .iter()
            .filter(|e| e.mode == gix::index::entry::Mode::COMMIT)
            .filter(|e| {
                let rel = e.path(&index).to_string();
                worktree.folder.join(rel).join(".git").exists()
            })
            .count()
    });
    let kept = worktree.git_dir.join("modules").is_dir();
    let n = u32::try_from(populated).unwrap_or(u32::MAX);
    if kept { n.max(1) } else { n }
}

/// The commits reachable from `head` and from no other local branch, no remote-tracking
/// branch and none of `others` (the other worktrees' HEADs) (with `branch`, the worktree's
/// branch, set aside); with no branch, from no tag either. Counted up to
/// [`LOOK_COMMIT_LIMIT`].
fn only_on(
    gix: &gix::Repository,
    branch: Option<&str>,
    head: &str,
    others: Vec<ObjectId>,
) -> Result<(u32, bool)> {
    let unreadable = |e: &dyn std::fmt::Display| read_error("Could not read the branches.", e);
    let tip = ObjectId::from_hex(head.as_bytes()).map_err(|e| unreadable(&e))?;
    let own = branch
        .map(|b| format!("refs/heads/{b}"))
        .unwrap_or_default();
    let platform = gix.references().map_err(|e| unreadable(&e))?;
    let mut hidden = others;
    let mut lists = vec![
        platform.local_branches().map_err(|e| unreadable(&e))?,
        platform.remote_branches().map_err(|e| unreadable(&e))?,
    ];
    if branch.is_none() {
        lists.push(platform.tags().map_err(|e| unreadable(&e))?);
    }
    for list in lists {
        for mut reference in list.flatten() {
            if reference.name().as_bstr() == own.as_bytes() {
                continue;
            }
            if let Ok(id) = reference.peel_to_id() {
                hidden.push(id.detach());
            }
        }
    }
    let walk = gix
        .rev_walk([tip])
        .with_hidden(hidden)
        .all()
        .map_err(|e| unreadable(&e))?;
    let mut count = 0u32;
    for commit in walk {
        commit.map_err(|e| unreadable(&e))?;
        if count == LOOK_COMMIT_LIMIT {
            return Ok((count, true));
        }
        count += 1;
    }
    Ok((count, false))
}

/// The thread each removal's check before its step read the worktree list on, by the path
/// it was given: for a test that the read stays off the async runtime.
#[cfg(any(test, feature = "test-support"))]
static LIST_READS: std::sync::Mutex<Vec<(String, std::thread::ThreadId)>> =
    std::sync::Mutex::new(Vec::new());

/// Records that the worktree list was read for the removal of `path`, on this thread.
#[cfg(any(test, feature = "test-support"))]
fn note_list_read(path: &str) {
    let mut reads = LIST_READS.lock().unwrap_or_else(|e| e.into_inner());
    reads.retain(|(p, _)| p != path);
    reads.push((path.to_string(), std::thread::current().id()));
}

/// Tests: the thread the last removal of `path` read the worktree list on before its step.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn removal_list_read_thread(path: &str) -> Option<std::thread::ThreadId> {
    LIST_READS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(p, _)| p == path)
        .map(|(_, thread)| *thread)
}

/// The linked worktree whose path is `path`, byte for byte (and UTF-8: a path that is not
/// is never matched); never the main worktree. Any other path is refused with
/// `NOT_LISTED`, which does not repeat it. Windows compares the two in one normal form
/// ([`platform::listed_path_matches`]: Git writes `C:/…`), still whole, never a prefix.
fn linked_at(gix: &gix::Repository, path: &str) -> Result<Worktree> {
    let listed = |text: &str| platform::listed_path_matches(text, path);
    worktrees::read(gix)
        .into_iter()
        .find(|w| !w.info.is_main && w.folder.to_str().is_some_and(listed) && listed(&w.info.path))
        .ok_or_else(|| refused(NOT_LISTED))
}

/// The other worktree branch `name` is checked out in, if any: `(path, is_main)`.
pub(crate) fn checked_out_elsewhere(repo: &Repo, name: &str) -> Result<Option<(String, bool)>> {
    let gix = repo.gix_for_read()?;
    Ok(worktrees::holding(&gix, name)
        .filter(|w| !w.info.is_current)
        .map(|w| (w.info.path, w.info.is_main)))
}

/// The worktree branch `name` is checked out in, this one included: its path.
fn checked_out_anywhere(gix: &gix::Repository, name: &str) -> Option<String> {
    worktrees::holding(gix, name).map(|w| w.info.path)
}

/// The folder's name, for titles and sentences.
pub(crate) fn folder_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// `folder` (a full path) without `.` and `..` parts, decided on the text: a `..` takes
/// away the part before it. `None` when it is not a full path or a `..` would go above
/// the root. A leading drive or share (Windows' `C:`, `\\srv\share`) is kept; a prefix
/// anywhere else is refused.
fn normalised(folder: &Path) -> Option<PathBuf> {
    use std::path::Component;
    if !folder.is_absolute() {
        return None;
    }
    let mut out = PathBuf::new();
    for part in folder.components() {
        match part {
            Component::RootDir => out.push(part),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() || out.as_os_str().is_empty() {
                    return None;
                }
            }
            Component::Normal(name) => out.push(name),
            // Only first: `pop` never takes it away (`C:\` has no parent), so a `..` above
            // the root is still refused.
            Component::Prefix(_) if out.as_os_str().is_empty() => out.push(part),
            Component::Prefix(_) => return None,
        }
    }
    Some(out)
}

/// `folder` as it will be: normalised ([`normalised`]), then the deepest part that
/// exists made canonical, with the rest joined on. `None` when it is not a full path, a
/// `..` goes above the root, or no part exists. Every check and Git use this path.
fn resolved(folder: &Path) -> Option<PathBuf> {
    let folder = &normalised(folder)?;
    let existing = folder.ancestors().find(|p| p.symlink_metadata().is_ok())?;
    let rest = folder.strip_prefix(existing).ok()?;
    Some(platform::canonical(existing).ok()?.join(rest))
}

/// Checks a new worktree's folder before Git runs: a full path, outside every worktree's
/// working folder and the git directory, missing or an empty folder. Its resolved path.
fn check_folder(gix: &gix::Repository, folder: &str) -> Result<PathBuf> {
    let path = Path::new(folder);
    if folder.contains('\0') || !path.is_absolute() {
        return Err(refused(format!("{folder:?} is not a full path.")));
    }
    let Some(target) = resolved(path) else {
        return Err(refused(format!("{folder:?} is not a full path.")));
    };
    let common =
        platform::canonical(gix.common_dir()).unwrap_or_else(|_| gix.common_dir().to_path_buf());
    let inside = platform::path_starts_with(&target, &common)
        || worktrees::read(gix)
            .iter()
            .any(|w| platform::path_starts_with(&target, &w.folder));
    if inside {
        return Err(refused("Choose a folder outside the repository."));
    }
    if let Ok(meta) = target.symlink_metadata() {
        let empty = meta.is_dir()
            && std::fs::read_dir(&target).is_ok_and(|mut entries| entries.next().is_none());
        if !empty {
            return Err(refused(format!("{folder} exists and is not empty.")));
        }
    }
    Ok(target)
}

impl RepoWriter {
    /// Adds a linked worktree at `folder` (a full path) with `branch` checked out: an
    /// existing local branch checked out nowhere when `start` is `None`, else a new branch
    /// made at `start` (a branch, remote branch, tag or full commit id). Its path, as the
    /// worktree list will give it.
    pub async fn worktree_add(
        &self,
        folder: &str,
        branch: &str,
        start: Option<&str>,
    ) -> Result<String> {
        let target = resolved(Path::new(folder))
            .map_or_else(|| folder.to_string(), |p| p.to_string_lossy().into_owned());
        let spec = StepSpec {
            kind: StepKind::WorktreeAdd,
            args: StepArgs::WorktreeAdd {
                folder: target,
                branch: branch.into(),
                created: start.is_some(),
            },
        };
        self.step(spec, async |turn| {
            let gix = turn.repo().gix_for_read()?;
            let target = check_folder(&gix, folder)?;
            let path = target
                .to_str()
                .ok_or_else(|| refused(format!("{folder:?} is not a full path.")))?
                .to_string();
            let args: Vec<String> = match start {
                Some(start) => {
                    check_created_branch_name(turn, branch).await?;
                    if has_ref(turn.repo(), &format!("refs/heads/{branch}")) {
                        return Err(refused(format!("A branch named {branch} exists.")));
                    }
                    let start = revision_arg(turn.repo(), start)?;
                    let mut args = vec!["worktree", "add", "-b", branch, "--", &path];
                    args.push(&start);
                    args.into_iter().map(str::to_string).collect()
                }
                None => {
                    check_branch_name(turn, branch).await?;
                    if !has_ref(turn.repo(), &format!("refs/heads/{branch}")) {
                        return Err(refused(format!("There is no branch named {branch:?}.")));
                    }
                    if let Some(at) = checked_out_anywhere(&gix, branch) {
                        return Err(refused(format!(
                            "{branch} is checked out in the worktree at {at}."
                        )));
                    }
                    ["worktree", "add", "--", &path, branch]
                        .into_iter()
                        .map(str::to_string)
                        .collect()
                }
            };
            turn.run(GitCmd::new(args)).await?;
            Ok(path)
        })
        .await
    }

    /// Removes the linked worktree at `path` (byte for byte as listed; never the main one,
    /// nor the one this tab shows), forced when `confirmed` named uncommitted files, then,
    /// when `delete_branch`, its branch; the branch only once the worktree is gone.
    /// Refuses a locked worktree, and with [`STALE`] when the worktree differs from what
    /// `confirmed` (the dialog's [`look`]) says: another branch, HEAD elsewhere, another
    /// set of changed files, other submodules, or more commits only it has. The branch
    /// deleted is only ever `confirmed`'s.
    pub async fn worktree_remove(
        &self,
        path: &str,
        delete_branch: bool,
        confirmed: &WorktreeLook,
    ) -> Result<()> {
        // Checked before a step exists, so a step's title and record hold only what the
        // worktree list gives: the path as listed, and the dialog's branch only when it is
        // that worktree's. Checked again in the turn.
        // The list is read from disk: on the blocking pool, off the async runtime.
        let (repo, asked) = (self.repo().clone(), path.to_string());
        let listed = blocking(move || {
            #[cfg(any(test, feature = "test-support"))]
            note_list_read(&asked);
            linked_at(&repo.gix_for_read()?, &asked)
        })
        .await??;
        if listed.info.branch != confirmed.branch {
            return Err(refused(STALE));
        }
        // Only ever the branch the dialog named.
        let branch = listed.info.branch.clone();
        let spec = StepSpec {
            kind: StepKind::WorktreeRemove,
            args: StepArgs::WorktreeRemove {
                path: listed.info.path.clone(),
                branch: branch.clone(),
                delete_branch: delete_branch && branch.is_some(),
                changed: confirmed.changed,
                submodules: confirmed.submodules,
            },
        };
        self.step(spec, async |turn| {
            remove_in_turn(turn, path, branch.as_deref(), delete_branch, confirmed).await
        })
        .await
    }
}

/// The body of `RepoWriter::worktree_remove`, inside its turn: `path` must again be a
/// listed linked worktree, not the one this tab shows, not locked, with `branch` checked
/// out; a look taken now must match `confirmed` (same HEAD, branch, changed files and
/// submodules, no more commits only it has), else `STALE`. `--force` is passed only when
/// that look has uncommitted files or submodules, which the dialog then named; the branch
/// is deleted (`-D`) only when asked, only `branch`, and only after the worktree is gone.
async fn remove_in_turn(
    turn: &WriteTurn<'_>,
    path: &str,
    branch: Option<&str>,
    delete_branch: bool,
    confirmed: &WorktreeLook,
) -> Result<()> {
    let gix = turn.repo().gix_for_read()?;
    let worktree = linked_at(&gix, path)?;
    if worktree.info.is_current {
        return Err(refused(
            "This tab shows this worktree. Remove it from another tab.",
        ));
    }
    if worktree.info.locked {
        return Err(refused(format!(
            "{} is locked. Unlock it with git worktree unlock, then remove it.",
            worktree.info.name
        )));
    }
    if worktree.info.branch.as_deref() != branch {
        return Err(refused(STALE));
    }
    let delete = if delete_branch { branch } else { None };
    if let Some(name) = delete {
        check_branch_name(turn, name).await?;
    }
    let git = turn.git_status();
    // Git is given the path as the core listed it (on Unix the very bytes asked for).
    let listed_path = worktree.info.path.clone();
    let now = blocking(move || look_at(&gix, &git, &worktree)).await??;
    let stale = now.head != confirmed.head
        || now.branch.as_deref() != branch
        || now.changes != confirmed.changes
        || now.submodules != confirmed.submodules
        || now.commits > confirmed.commits
        || now.commits_more && !confirmed.commits_more;
    if stale {
        return Err(refused(STALE));
    }
    // Forced only for what the dialog named: uncommitted files, checked-out submodules.
    let mut args = vec!["worktree", "remove"];
    if now.changed > 0 || now.submodules > 0 {
        args.push("--force");
    }
    args.extend(["--", listed_path.as_str()]);
    turn.run(GitCmd::new(args)).await?;
    if let Some(name) = delete {
        turn.run(GitCmd::new(["branch", "-D", "--end-of-options", name]))
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    /// Unix: decided on the text as before; a `..` above the root and a relative path are
    /// refused.
    #[cfg(unix)]
    #[test]
    fn a_folder_is_normalised_on_its_text() {
        let n = |s: &str| super::normalised(Path::new(s));
        assert_eq!(n("/a/./b/../c"), Some(PathBuf::from("/a/c")));
        assert_eq!(n("/a/.."), Some(PathBuf::from("/")));
        assert_eq!(n("/.."), None);
        assert_eq!(n("a/b"), None);
    }

    /// Windows: the leading drive or share is kept, and still nothing climbs above it.
    #[cfg(windows)]
    #[test]
    fn a_windows_folder_keeps_its_drive_or_share() {
        let n = |s: &str| super::normalised(Path::new(s));
        assert_eq!(n(r"C:\a\..\b"), Some(PathBuf::from(r"C:\b")));
        assert_eq!(n(r"C:\a\.\b"), Some(PathBuf::from(r"C:\a\b")));
        assert_eq!(n(r"C:\.."), None);
        assert_eq!(n(r"C:\a\.."), Some(PathBuf::from(r"C:\")));
        assert_eq!(n(r"C:\a\..\.."), None);
        assert_eq!(
            n(r"\\srv\share\x\..\y"),
            Some(PathBuf::from(r"\\srv\share\y"))
        );
        assert_eq!(n(r"C:a"), None);
    }
}

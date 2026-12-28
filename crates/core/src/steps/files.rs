//! The index and file content: index copies, raw content copies, the checks on them, the
//! planners of the index and content kinds, and what `undo_cover` sizes.
//!
//! An index copy is the index file copied into the undo folder (a clone on APFS). Content
//! is saved as the bytes on disk, read without following a symbolic link (a link as its
//! target text), written into the object store as unreachable blobs: no Git command, no
//! filter. Undo writes those bytes back itself and puts an index copy in place through
//! `index.lock`.
//!
//! What undo compares with the step's after-record lives only in each action's check and
//! guard: the in-process work never compares, because in a hard-reset undo `reset --keep`
//! changes the index and the files before it runs.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gix::ObjectId;
use gix::bstr::{BStr, ByteSlice};

use crate::read::commits::ChangeKind;
use crate::read::diff::{TreeEntry, blob_id, tree_entry_at};
use crate::read::status::{GitStatus, in_process_status};
use crate::steps::engine::{
    Action, ActionRun, Check, Guard, Late, LateCheck, PlanCtx, Planned, Reads, Refusal, WorkFailed,
    cut_list,
};
use crate::steps::record::{HeadRecord, Recorded, UndoStore};
use crate::steps::spec::{StepArgs, StepSpec};
use crate::steps::{CannotUndo, Cover, CoverRequest, StepKind, UndoLine};
use crate::write::conflict_ops::save_file;
use crate::{CoreError, ErrorKind, Repo, Result, platform};

/// The in-process line of an index put.
const PUT_INDEX: &str = "GitPerseus puts the saved staging area in place";
/// The plan's line for an index put-back.
const STAGING_LINE: &str = "Puts the staging area back as it was.";
/// The refusal when the index entries are not those the step left.
const STAGING_CHANGED: &str = "The staging area changed after this step.";
/// A finish's refusal when the staging area changed after the undo stopped: a stage made
/// since may sit beneath a push, where Cmd+Z cannot reach it.
const STAGING_CHANGED_SINCE_STOP: &str = "The staging area changed after the undo stopped \
     half-way. Put it back as it was then (unstage what you staged since), and press ⌘Z again.";
/// Why a write whose confirmation promised undo is refused when its copy is over the limit.
const OUTGREW: &str = "the changes grew past what undo keeps after the confirmation promised undo";

/// What an index or content kind recorded.
///
/// Nothing here is a reference: the saved blobs are unreachable objects. Only the kinds
/// `refs::holds_gc` lists keep the app's automatic gc off while they can be undone; for
/// the others (a discard, a conflict step, and the index-copy kinds: stage, unstage, stage
/// or unstage lines, mark resolved, stash apply) the blobs rely on Git's prune age, and a
/// check refuses with "the data is gone" when one is missing.
#[derive(Default, Debug)]
pub(crate) struct FilesRecord {
    /// The kinds that put the staging area back.
    pub index: Option<IndexCopy>,
    /// Before: the copy set; empty after.
    pub content: Vec<Saved>,
    /// After: every path the step wrote, deleted or created, as it is now.
    pub paths: Vec<(String, PathState)>,
    /// Apply/pop: the changed paths that the before index holds.
    pub tracked_before: Vec<String>,
    /// Before: the folders that did not exist above a path saved as absent, so undo removes
    /// the folders the step created along with its files.
    pub new_folders: Vec<String>,
    /// After: the paths of `paths` (recorded `Absent` there) that the step left as a
    /// folder, beneath a file, or as something else.
    pub left_as: Vec<(String, Shape)>,
    /// After a hard reset that did not move HEAD to its target (Git stopped part-way): the
    /// tracked paths, not in the copy set and not submodules, that now differ from the
    /// index or HEAD. They were as HEAD has them before the step, so undo restores them from
    /// the index put back; each is in `paths` too, as the step left it.
    pub rewritten: Vec<String>,
    /// Before a hard reset: the tracked paths the status listed as changed, which
    /// `rewritten` leaves out (a change there is not the reset's).
    pub tracked_changed: BTreeSet<String>,
}

/// An index copy in the undo folder; dropping the record deletes the file.
#[derive(Debug)]
pub(crate) enum IndexCopy {
    /// The copy, at `<undo folder>/<step>-<phase>.index`.
    File(PathBuf),
    /// There was no index file.
    Absent,
}

impl Drop for IndexCopy {
    fn drop(&mut self) {
        if let IndexCopy::File(path) = self {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// One path of a copy set, as it was before the write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    /// The path, relative to the working tree, `/`-separated.
    pub path: String,
    /// What was there.
    pub was: PathState,
}

/// What was at a path: nothing, or a file or link whose raw bytes are blob `id`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PathState {
    /// Nothing; in a record, also what is neither a file nor a link (see `recorded`).
    Absent,
    /// A file or link of kind `kind`, its raw bytes saved as blob `id` (a link: its
    /// target text).
    Present { kind: SavedKind, id: ObjectId },
}

/// What a saved path was: undo writes it back as the same kind, the executable bit
/// included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SavedKind {
    /// A regular file without the executable bit.
    File,
    /// A regular file with the executable bit.
    Executable,
    /// A symbolic link.
    Link,
}

impl SavedKind {
    /// `file`, `executable` or `link`, as the undo's notes name it.
    fn word(self) -> &'static str {
        match self {
            SavedKind::File => "file",
            SavedKind::Executable => "executable",
            SavedKind::Link => "link",
        }
    }
}

/// The kinds whose undo puts the staging area back.
fn copies_index(kind: StepKind) -> bool {
    use StepKind as K;
    matches!(
        kind,
        K::Stage
            | K::Unstage
            | K::StageLines
            | K::UnstageLines
            | K::MarkResolved
            | K::MergeTool
            | K::TakeOurs
            | K::TakeTheirs
            | K::Discard
            | K::ResetMixed
            | K::ResetHard
            | K::StashApply
            | K::StashPop
    )
}

/// An I/O error whose sentence is `message`, the cause in its detail.
fn io_error(message: String, e: impl std::fmt::Display) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message,
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    }
}

/// Records, before the write of step `number`, what `spec`'s kind can change in the index
/// and the working tree.
///
/// With it, for a hard reset, the tracked paths the status lists as changed, as read for
/// its copy set: the check before the reset ([`folder_where_a_tracked_file_was_given`])
/// uses that read, made in the same turn, instead of reading again.
pub(crate) fn record_before(
    spec: &StepSpec,
    number: u32,
    repo: &Repo,
    gix: &gix::Repository,
    store: &UndoStore,
    promised: bool,
) -> Result<(Recorded<FilesRecord>, Option<BTreeSet<String>>)> {
    let mut record = FilesRecord::default();
    let mut cannot = None;
    let mut tracked_read = None;
    if !copies_index(spec.kind) {
        return Ok((
            Recorded {
                record,
                cannot,
                holds_gc: false,
            },
            None,
        ));
    }
    if matches!(spec.kind, StepKind::StashApply | StepKind::StashPop) && uncommitted(repo)? {
        cannot = Some(CannotUndo::UncommittedChanges);
    }
    record.index = Some(copy_index(gix, store, number, "before")?);
    let set = match (spec.kind, &spec.args) {
        (StepKind::TakeOurs | StepKind::TakeTheirs | StepKind::MergeTool, StepArgs::Path(path)) => {
            Some(vec![path.clone()])
        }
        (StepKind::Discard, StepArgs::Paths(paths)) => Some(discard_copy_set(repo, gix, paths)?),
        (StepKind::ResetHard, StepArgs::Reset { oid }) => Some(match target_commit(gix, oid) {
            Some(target) => {
                let tracked = changes(repo)?.tracked;
                tracked_read = Some(tracked.clone());
                record.tracked_changed = tracked.clone();
                hard_reset_copy_set_from(repo, target, tracked)?
            }
            // Not a commit: the reset itself refuses.
            None => Vec::new(),
        }),
        (StepKind::StashApply | StepKind::StashPop, StepArgs::Stash { oid, .. }) => {
            // Which of the stash's paths are absent now: what the apply creates. No bytes
            // are kept: Git refuses to overwrite an untracked file, and a tracked change
            // makes the step not undoable.
            let hash = gix.object_hash();
            for path in stash_paths(gix, oid)? {
                if state_now(repo.workdir(), hash, &path)? == Now::State(PathState::Absent) {
                    record.content.push(Saved {
                        path,
                        was: PathState::Absent,
                    });
                }
            }
            record.new_folders = new_folders(repo.workdir(), &record.content);
            None
        }
        _ => None,
    };
    if let Some(paths) = set {
        count("copies", repo.git_dir());
        let limits = (store.limit(), store.file_limit());
        match save_content(repo, gix, &paths, limits)? {
            Content::Saved(saved) => {
                record.new_folders = new_folders(repo.workdir(), &saved);
                record.content = saved;
            }
            outgrew @ (Content::TooLarge(_) | Content::TooManyFiles(_)) if promised => {
                let message = match outgrew {
                    Content::TooManyFiles(files) => format!(
                        "What undo needs is {files} files, more than the {} it keeps a copy of.",
                        store.file_limit()
                    ),
                    _ => "What undo needs is larger than it keeps.".into(),
                };
                return Err(CoreError {
                    kind: ErrorKind::Io,
                    message,
                    detail: Some(OUTGREW.into()),
                    log_entry: None,
                    access: None,
                });
            }
            Content::TooLarge(bytes) => {
                cannot = Some(CannotUndo::TooLarge {
                    megabytes: megabytes(bytes),
                });
            }
            Content::TooManyFiles(files) => {
                cannot = Some(CannotUndo::TooManyFiles { files });
            }
        }
    }
    Ok((
        Recorded {
            record,
            cannot,
            holds_gc: false,
        },
        tracked_read,
    ))
}

/// Records, after the write of step `number`, what the check at undo compares with.
pub(crate) fn record_after(
    spec: &StepSpec,
    number: u32,
    before: &FilesRecord,
    repo: &Repo,
    gix: &gix::Repository,
    store: &UndoStore,
) -> Result<FilesRecord> {
    let mut record = FilesRecord::default();
    if before.index.is_none() {
        return Ok(record);
    }
    let hash = gix.object_hash();
    record.index = Some(copy_index(gix, store, number, "after")?);
    let mut left_as = Vec::new();
    let mut state = |path: &str| -> Result<PathState> {
        let (state, shape) = recorded(&state_now(repo.workdir(), hash, path)?);
        if let Some(shape) = shape {
            left_as.push((path.to_owned(), shape));
        }
        Ok(state)
    };
    match (spec.kind, &spec.args) {
        (StepKind::StashApply | StepKind::StashPop, StepArgs::Stash { oid, .. }) => {
            let changed = stash_changed_paths(repo, gix, oid)?;
            let before_index = match &before.index {
                Some(IndexCopy::File(copy)) => read_index(copy, hash)?,
                _ => None,
            };
            for path in &changed {
                record.paths.push((path.clone(), state(path)?));
                let tracked = before_index
                    .as_ref()
                    .is_some_and(|index| index.entry_by_path(path.as_bytes().as_bstr()).is_some());
                if tracked {
                    record.tracked_before.push(path.clone());
                }
            }
        }
        _ => {
            for saved in &before.content {
                record.paths.push((saved.path.clone(), state(&saved.path)?));
            }
        }
    }
    if let (StepKind::ResetHard, StepArgs::Reset { oid }) = (spec.kind, &spec.args)
        && let Some(target) = target_commit(gix, oid)
        && gix.head_id().ok().map(|id| id.detach()) != Some(target)
    {
        // Git writes the files before it moves HEAD: a reset stopped part-way left HEAD
        // where it was and some files as the target has them. A reset refused before Git
        // ran changed none: what differs now differed before.
        let saved: BTreeSet<&str> = before.content.iter().map(|s| s.path.as_str()).collect();
        let index = gix.index_or_empty().ok();
        let gitlink = |path: &str| {
            index.as_ref().is_some_and(|index| {
                index
                    .entry_by_path(path.as_bytes().as_bstr())
                    .is_some_and(|e| e.mode == gix::index::entry::Mode::COMMIT)
            })
        };
        for path in changes(repo)?.tracked {
            if saved.contains(path.as_str())
                || before.tracked_changed.contains(&path)
                || gitlink(&path)
            {
                continue;
            }
            record.paths.push((path.clone(), state(&path)?));
            record.rewritten.push(path);
        }
    }
    record.left_as = left_as;
    Ok(record)
}

/// Whether the index or files recorded differ. Cheap: two index copies are compared by
/// the checksum Git ends each with, and a differing or missing checksum counts as a
/// change.
pub(crate) fn changed(before: &FilesRecord, after: &FilesRecord) -> bool {
    let index_differs = match (&before.index, &after.index) {
        (None, None) | (Some(IndexCopy::Absent), Some(IndexCopy::Absent)) => false,
        (Some(IndexCopy::File(a)), Some(IndexCopy::File(b))) => match (checksum(a), checksum(b)) {
            (Some(a), Some(b)) => a != b || a.iter().all(|byte| *byte == 0),
            _ => true,
        },
        _ => true,
    };
    if index_differs || !after.rewritten.is_empty() {
        return true;
    }
    // Matched by path: for apply and pop the before-record keeps only the stash's paths
    // that were absent, and the after-record every path the stash changes. A path with no
    // before state (present before, no bytes kept) is left to the index comparison.
    let was: HashMap<&str, &PathState> = before
        .content
        .iter()
        .map(|saved| (saved.path.as_str(), &saved.was))
        .collect();
    after
        .paths
        .iter()
        .any(|(path, now)| was.get(path.as_str()).is_some_and(|was| *was != now))
}

/// The last 20 bytes of an index file: the checksum of what precedes it.
fn checksum(path: &Path) -> Option<[u8; 20]> {
    let mut file = std::fs::File::open(path).ok()?;
    file.seek(SeekFrom::End(-20)).ok()?;
    let mut out = [0u8; 20];
    file.read_exact(&mut out).ok()?;
    Some(out)
}

/// Whether a discard or hard reset asked about will be undoable (`limit`, `file_limit`:
/// the most content and the most files one step copies). Every file it sizes is opened,
/// so one the copy could not read is answered "cannot be undone" before it is promised.
pub(crate) fn cover(
    request: &CoverRequest,
    repo: &Repo,
    limit: u64,
    file_limit: u32,
) -> Result<Cover> {
    let gix = repo.gix_for_read()?;
    let paths = match request {
        CoverRequest::Discard { paths } => discard_copy_set(repo, &gix, paths)?,
        CoverRequest::ResetHard { oid } => {
            let tracked = changes(repo)?.tracked;
            // The reset itself will be refused (Git would delete the folder's files):
            // nothing to promise.
            if folder_where_a_tracked_file_was_among(repo, tracked.clone())?.is_some() {
                return Ok(Cover {
                    undoable: false,
                    reason: None,
                });
            }
            match target_commit(&gix, oid) {
                Some(target) => hard_reset_copy_set_from(repo, target, tracked)?,
                None => Vec::new(),
            }
        }
        CoverRequest::References => Vec::new(),
    };
    let (bytes, found) = sizes(repo.workdir(), &paths);
    let files = file_count(&found);
    let readable = || {
        found.iter().all(|(path, meta)| match meta {
            None => true,
            Some(meta) if meta.file_type().is_symlink() => {
                std::fs::read_link(repo.workdir().join(path)).is_ok()
            }
            Some(_) => std::fs::File::open(repo.workdir().join(path)).is_ok(),
        })
    };
    Ok(if files > file_limit {
        Cover {
            undoable: false,
            reason: Some(CannotUndo::TooManyFiles { files }),
        }
    } else if bytes > limit {
        Cover {
            undoable: false,
            reason: Some(CannotUndo::TooLarge {
                megabytes: megabytes(bytes),
            }),
        }
    } else if !readable() {
        // A file the copy cannot open: what undo needs could not be kept.
        Cover {
            undoable: false,
            reason: Some(CannotUndo::NoCopy),
        }
    } else {
        Cover {
            undoable: true,
            reason: None,
        }
    })
}

/// The undo of an index or content step.
pub(crate) fn plan(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    use StepKind as K;
    match ctx.spec.kind {
        K::Stage | K::Unstage | K::StageLines | K::UnstageLines | K::MarkResolved => Ok(Planned {
            lines: vec![staging_line()],
            actions: vec![put_index_back(ctx)?],
            notes: notes(ctx),
            commit_message: None,
        }),
        K::TakeOurs | K::TakeTheirs | K::MergeTool => {
            let StepArgs::Path(path) = &ctx.spec.args else {
                return Err(Refusal::Cannot(CannotUndo::NotSupported));
            };
            let mut actions = Vec::new();
            actions.extend(write_content_back(ctx)?);
            actions.extend(remove_created(ctx)?);
            actions.push(put_index_back(ctx)?);
            Ok(Planned {
                lines: vec![
                    UndoLine {
                        text: format!("Puts back {path} as it was, with its conflict."),
                        paths: Vec::new(),
                    },
                    staging_line(),
                ],
                actions,
                notes: notes(ctx),
                commit_message: None,
            })
        }
        K::Discard => {
            let mut actions = Vec::new();
            actions.extend(write_content_back(ctx)?);
            actions.extend(remove_created(ctx)?);
            actions.push(put_index_back(ctx)?);
            let mut lines = Vec::new();
            lines.extend(content_line(ctx));
            lines.extend(created_line(ctx, "discard"));
            lines.push(staging_line());
            Ok(Planned {
                lines,
                actions,
                notes: notes(ctx),
                commit_message: None,
            })
        }
        _ => Err(Refusal::Cannot(CannotUndo::NotSupported)),
    }
}

/// `1 file`, `3 files`.
fn files(n: usize) -> String {
    match n {
        1 => "1 file".into(),
        n => format!("{n} files"),
    }
}

/// `ceil(bytes / 1 MiB)`.
fn megabytes(bytes: u64) -> u32 {
    u32::try_from(bytes.div_ceil(1_048_576)).unwrap_or(u32::MAX)
}

/// "Puts the staging area back as it was."
pub(crate) fn staging_line() -> UndoLine {
    UndoLine {
        text: STAGING_LINE.into(),
        paths: Vec::new(),
    }
}

/// "Puts back the content of 3 files:" with the paths written back; `None` when none.
pub(crate) fn content_line(ctx: &PlanCtx<'_>) -> Option<UndoLine> {
    let paths: Vec<String> = present(ctx).into_iter().map(|(path, ..)| path).collect();
    (!paths.is_empty()).then(|| UndoLine {
        text: format!("Puts back the content of {}:", files(paths.len())),
        paths,
    })
}

/// "Deletes again the 2 files the discard brought back:" with the paths the step created
/// (`what`: the step, as a noun), which the undo removes; `None` when none.
pub(crate) fn created_line(ctx: &PlanCtx<'_>, what: &str) -> Option<UndoLine> {
    let created = created_paths(ctx);
    (!created.is_empty()).then(|| UndoLine {
        text: format!(
            "Deletes again the {} the {what} brought back:",
            files(created.len())
        ),
        paths: created,
    })
}

/// The saved data an undo uses, one line each: `index copy: <path>`, `content: <path>
/// <file|executable|link> <id>`.
pub(crate) fn notes(ctx: &PlanCtx<'_>) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(IndexCopy::File(copy)) = &ctx.before.files.index {
        out.push(format!("index copy: {}", copy.display()));
    }
    for (path, kind, id) in present(ctx) {
        out.push(format!("content: {path} {} {id}", kind.word()));
    }
    out
}

/// The saved paths that were files or links. For a discard, only those the discard changed:
/// a path whose state after the step is its state before (an ignored file Git's clean
/// kept, a tracked file under a named folder) is never checked, listed or written back.
/// Other kinds keep every saved path: in a hard-reset undo, `reset --keep` rewrites files
/// the reset left as they were, and the write-back puts them back.
fn present(ctx: &PlanCtx<'_>) -> Vec<(String, SavedKind, ObjectId)> {
    let unchanged: HashSet<&str> = match ctx.spec.kind {
        StepKind::Discard => {
            let shaped: HashSet<&str> = ctx
                .after
                .files
                .left_as
                .iter()
                .map(|(path, _)| path.as_str())
                .collect();
            let after: HashMap<&str, PathState> = ctx
                .after
                .files
                .paths
                .iter()
                .map(|(path, state)| (path.as_str(), *state))
                .collect();
            ctx.before
                .files
                .content
                .iter()
                .filter(|saved| {
                    !shaped.contains(saved.path.as_str())
                        && after.get(saved.path.as_str()) == Some(&saved.was)
                })
                .map(|saved| saved.path.as_str())
                .collect()
        }
        _ => HashSet::new(),
    };
    ctx.before
        .files
        .content
        .iter()
        .filter(|saved| !unchanged.contains(saved.path.as_str()))
        .filter_map(|saved| match saved.was {
            PathState::Present { kind, id } => Some((saved.path.clone(), kind, id)),
            PathState::Absent => None,
        })
        .collect()
}

/// The paths whose saved content is not on disk now: what an undo stopped half-way has
/// not put back yet, which dropping its step gives up. A path that cannot be looked at
/// counts as not put back.
pub(crate) fn not_put_back(ctx: &PlanCtx<'_>) -> Vec<String> {
    let Ok(hash) = ctx.repo.gix_for_read().map(|gix| gix.object_hash()) else {
        return present(ctx).into_iter().map(|(path, ..)| path).collect();
    };
    present(ctx)
        .into_iter()
        .filter(|(path, kind, id)| {
            !matches!(
                state_now(ctx.repo.workdir(), hash, path),
                Ok(Now::State(PathState::Present { kind: k, id: i })) if k == *kind && i == *id
            )
        })
        .map(|(path, ..)| path)
        .collect()
}

/// The paths absent before the step and present after it.
fn created_paths(ctx: &PlanCtx<'_>) -> Vec<String> {
    let after: HashMap<&str, &PathState> = ctx
        .after
        .files
        .paths
        .iter()
        .map(|(path, state)| (path.as_str(), state))
        .collect();
    ctx.before
        .files
        .content
        .iter()
        .filter(|saved| saved.was == PathState::Absent)
        .filter(|saved| {
            matches!(
                after.get(saved.path.as_str()),
                Some(PathState::Present { .. })
            )
        })
        .map(|saved| saved.path.clone())
        .collect()
}

// ---------------------------------------------------------------------------------------
// The staging area

/// Copies the index of `gix`'s worktree to `<undo dir>/<number>-<phase>.index`, with the
/// index's modification time: [`put_index`] gives it back, because Git re-reads a file
/// only when its entry is not older than the index, and a newer index would make Git
/// trust entries it must re-read.
fn copy_index(
    gix: &gix::Repository,
    store: &UndoStore,
    number: u32,
    phase: &str,
) -> Result<IndexCopy> {
    let index = gix.index_path();
    let copy = store.copy_path(number, phase);
    // The time is read before the bytes: an index Git renames in between gives the copy
    // an older time than its bytes, so Git re-reads entries rather than trust them.
    let written = match std::fs::metadata(&index).and_then(|meta| meta.modified()) {
        Ok(written) => written,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(IndexCopy::Absent),
        Err(e) => {
            return Err(io_error(
                format!("Could not copy the index to {}.", copy.display()),
                e,
            ));
        }
    };
    let copied = std::fs::copy(&index, &copy).and_then(|_| {
        std::fs::File::options()
            .write(true)
            .open(&copy)?
            .set_modified(written)
    });
    match copied {
        Ok(()) => Ok(IndexCopy::File(copy)),
        // The index went between the two reads: no copy is left behind.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !index.exists() => {
            let _ = std::fs::remove_file(&copy);
            Ok(IndexCopy::Absent)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&copy);
            Err(io_error(
                format!("Could not copy the index to {}.", copy.display()),
                e,
            ))
        }
    }
}

/// The index file at `path`, read without checking its checksum; `None` when there is no
/// file.
fn read_index(path: &Path, hash: gix::hash::Kind) -> Result<Option<gix::index::File>> {
    if !path.exists() {
        return Ok(None);
    }
    gix::index::File::at(path, hash, true, Default::default())
        .map(Some)
        .map_err(|e| io_error(format!("Could not read the index {}.", path.display()), e))
}

/// The index now.
fn index_now(repo: &Repo) -> Result<Option<gix::index::File>> {
    let gix = repo.gix_for_read()?;
    read_index(&gix.index_path(), gix.object_hash())
}

/// Whether two indexes hold the same entries: path, stage, mode and object id, in order.
/// File times and extensions do not count.
fn same_entries(a: Option<&gix::index::State>, b: Option<&gix::index::State>) -> bool {
    let (ea, eb) = (entries(a), entries(b));
    ea.len() == eb.len()
        && ea.iter().zip(eb).all(|(x, y)| {
            x.id == y.id
                && x.mode == y.mode
                && x.stage() == y.stage()
                && a.is_some_and(|a| b.is_some_and(|b| x.path(a) == y.path(b)))
        })
}

/// The entries of `state`; none for no index.
fn entries(state: Option<&gix::index::State>) -> &[gix::index::Entry] {
    state.map(|s| s.entries()).unwrap_or(&[])
}

/// Every object an entry of `before` names that `against` does not hold the same way
/// still exists; else the data is gone.
fn data_exists(
    repo: &Repo,
    before: &gix::index::State,
    against: Option<&gix::index::State>,
) -> std::result::Result<(), Refusal> {
    let gix = repo.gix_for_read().map_err(Refusal::Failed)?;
    let theirs = entries(against);
    let mut j = 0;
    for entry in before.entries() {
        let key = (entry.path(before), entry.stage());
        let mut same = false;
        if let Some(against) = against {
            while j < theirs.len() && (theirs[j].path(against), theirs[j].stage()) < key {
                j += 1;
            }
            if let Some(other) = theirs.get(j) {
                same = (other.path(against), other.stage()) == key
                    && other.id == entry.id
                    && other.mode == entry.mode;
            }
        }
        if !same && entry.mode != gix::index::entry::Mode::COMMIT && !gix.has_object(entry.id) {
            return Err(Refusal::Cannot(CannotUndo::DataGone));
        }
    }
    Ok(())
}

/// The copy recorded: `Ok(None)` when there was no index; the data is gone when the copy
/// file is.
fn copy_of(copy: &Option<IndexCopy>) -> std::result::Result<Option<PathBuf>, Refusal> {
    match copy {
        None => Err(Refusal::Cannot(CannotUndo::NoCopy)),
        Some(IndexCopy::Absent) => Ok(None),
        Some(IndexCopy::File(path)) if path.exists() => Ok(Some(path.clone())),
        Some(IndexCopy::File(_)) => Err(Refusal::Cannot(CannotUndo::DataGone)),
    }
}

/// Reads an index copy for a check: gone is data gone.
fn read_copy(
    repo: &Repo,
    copy: Option<&Path>,
) -> std::result::Result<Option<gix::index::File>, Refusal> {
    let Some(copy) = copy else {
        return Ok(None);
    };
    if !copy.exists() {
        return Err(Refusal::Cannot(CannotUndo::DataGone));
    }
    let hash = repo.gix_for_read().map_err(Refusal::Failed)?.object_hash();
    read_index(copy, hash).map_err(Refusal::Failed)
}

/// Checks the index entries (path, stage, mode, id) equal `after`'s copy, then puts
/// `before`'s copy in place through `index.lock` and a rename; words `GitPerseus puts the
/// saved staging area in place`. The work compares the entries again once it holds the
/// lock, so a `git add` made after the check is never overwritten.
pub(crate) fn put_index_back(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal> {
    put_index_back_checked(ctx, true)
}

/// [`put_index_back`] after an action that rewrites the index itself (`reset --keep`):
/// the entries its check saw are not those the work then finds, so the work does not
/// compare them again.
pub(crate) fn put_index_back_after_git(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal> {
    put_index_back_checked(ctx, false)
}

/// The entries the latest check of a put-back passed on, which the work expects to find.
type Passed = Arc<Mutex<Option<Arc<Option<gix::index::File>>>>>;

/// The index put-back, `recheck`: the work compares the entries again under the lock
/// with those the up-front check passed on.
///
/// Baselines: the up-front check compares the index with the step's after copy; a guard
/// with the entries the last check passed on, or else the index as the stop left it; the
/// late check with the after copy, or for the action that failed the before copy, or the
/// tree the undo's own `reset --keep` went back to. None compares with the index as it is
/// when the check runs.
fn put_index_back_checked(
    ctx: &PlanCtx<'_>,
    recheck: bool,
) -> std::result::Result<Action, Refusal> {
    let before = copy_of(&ctx.before.files.index)?;
    let after = copy_of(&ctx.after.files.index)?;
    let passed: Passed = Arc::new(Mutex::new(None));
    // The up-front check keeps what it passed on only when nothing rewrites the index
    // before the work (`recheck`). A finish's checks (the guard's, the late one) always
    // keep it: in a finish no `reset --keep` runs before the put-back, so the work
    // compares the entries again under `index.lock` there too.
    let keep = |passed: &Passed, seen: Arc<Option<gix::index::File>>| {
        *passed.lock().unwrap_or_else(|e| e.into_inner()) = Some(seen);
    };
    let pass = move |passed: &Passed, seen: Arc<Option<gix::index::File>>| {
        if recheck {
            keep(passed, seen);
        }
    };

    let (b, a, p) = (before.clone(), after.clone(), passed.clone());
    let check: Check = Box::new(move |repo: &Repo| {
        let left = read_copy(repo, a.as_deref())?;
        let now = index_now(repo).map_err(Refusal::Failed)?;
        if !same_entries(now.as_deref(), left.as_deref()) {
            return Err(Refusal::Moved(STAGING_CHANGED.into()));
        }
        saved_data_exists(repo, b.as_deref(), left.as_deref())?;
        pass(&p, Arc::new(now));
        Ok(())
    });
    let (b, p) = (before.clone(), passed.clone());
    let guard: Guard = Arc::new(move |repo: &Repo| {
        // The entries the check passed on, when the work compares them under the lock: a
        // stage made between that check and the lock is not taken as the baseline.
        let held = p.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let captured = match held {
            Some(entries) => entries,
            None => Arc::new(index_now(repo)?),
        };
        let (b, p) = (b.clone(), p.clone());
        let check: Check = Box::new(move |repo: &Repo| {
            let now = index_now(repo).map_err(Refusal::Failed)?;
            if !same_entries(now.as_deref(), captured.as_deref()) {
                return Err(Refusal::Moved(
                    platform::with_undo_keys(STAGING_CHANGED_SINCE_STOP).into_owned(),
                ));
            }
            saved_data_exists(repo, b.as_deref(), captured.as_deref())?;
            keep(&p, captured.clone());
            Ok(())
        });
        Ok(check)
    });
    // Late: the entries as the step left them; for the put-back that failed, also as the
    // saved staging area it puts back.
    let (b, a, p) = (before.clone(), after.clone(), passed.clone());
    let reset = ResetRan::of(ctx);
    let late: LateCheck = Arc::new(move |repo: &Repo, ran: bool| {
        let now = index_now(repo).map_err(Refusal::Failed)?;
        let left = read_copy(repo, a.as_deref())?;
        let matches = same_entries(now.as_deref(), left.as_deref())
            || (ran && same_entries(now.as_deref(), read_copy(repo, b.as_deref())?.as_deref()))
            || match &reset {
                Some(reset) => match reset.ran(repo)? {
                    Some(commit) => {
                        same_entries(now.as_deref(), tree_index(repo, commit)?.as_deref())
                    }
                    None => false,
                },
                None => false,
            };
        if !matches {
            return Err(Refusal::Moved(STAGING_CHANGED.into()));
        }
        saved_data_exists(repo, b.as_deref(), now.as_deref())?;
        keep(&p, Arc::new(now));
        Ok(())
    });
    let work = Arc::new(move |repo: &Repo| {
        let expected = passed.lock().unwrap_or_else(|e| e.into_inner()).clone();
        put_index(repo, before.as_deref(), expected.as_deref())
    });
    Ok(Action {
        run: ActionRun::InProcess {
            words: PUT_INDEX.into(),
            work,
        },
        check,
        guard,
        late: Some(Late {
            reads: Reads::StagingArea,
            check: late,
        }),
    })
}

/// The index `commit`'s tree makes (as `reset --keep` to it leaves the entries); none
/// for no commit.
fn tree_index(
    repo: &Repo,
    commit: Option<ObjectId>,
) -> std::result::Result<Option<gix::index::File>, Refusal> {
    let Some(commit) = commit else {
        return Ok(None);
    };
    let unreadable =
        |e: &dyn std::fmt::Display| Refusal::Failed(io_error("Could not read a commit.".into(), e));
    let gix = repo.gix_for_read().map_err(Refusal::Failed)?;
    let tree = gix
        .find_commit(commit)
        .map_err(|e| unreadable(&e))?
        .tree_id()
        .map_err(|e| unreadable(&e))?;
    gix.index_from_tree(&tree)
        .map(Some)
        .map_err(|e| unreadable(&e))
}

/// The objects the saved index (at `before`) names beyond `against` still exist.
fn saved_data_exists(
    repo: &Repo,
    before: Option<&Path>,
    against: Option<&gix::index::State>,
) -> std::result::Result<(), Refusal> {
    match read_copy(repo, before)? {
        Some(saved) => data_exists(repo, &saved, against),
        None => Ok(()),
    }
}

/// Puts the index copy at `before` in place (no copy: removes the index), holding
/// `index.lock` as Git does. The index gets the copy's modification time, the time Git
/// gave it; when that cannot be set, nothing is put in place. When `index.lock` cannot be
/// taken, or, with the lock held, the entries are not `expected`'s (the entries the check
/// passed on), nothing was changed.
fn put_index(
    repo: &Repo,
    before: Option<&Path>,
    expected: Option<&Option<gix::index::File>>,
) -> std::result::Result<String, WorkFailed> {
    let gix = repo.gix_for_read().map_err(WorkFailed::unchanged)?;
    let index = gix.index_path();
    let mut name = index.clone().into_os_string();
    name.push(".lock");
    let lock = PathBuf::from(name);
    let mut held = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock)
        .map_err(|e| {
            WorkFailed::unchanged(io_error(
                format!(
                    "Could not put the staging area back: {} exists (another Git may be running).",
                    lock.display()
                ),
                e,
            ))
        })?;
    if let Some(expected) = expected {
        let moved = match index_now(repo) {
            Ok(now) => (!same_entries(now.as_deref(), expected.as_deref()))
                .then(|| CoreError::new(ErrorKind::GitFailed, STAGING_CHANGED)),
            Err(e) => Some(e),
        };
        if let Some(e) = moved {
            drop(held);
            let _ = std::fs::remove_file(&lock);
            return Err(WorkFailed::unchanged(e));
        }
    }
    let done = match before {
        Some(copy) => std::fs::File::open(copy)
            .and_then(|mut saved| std::io::copy(&mut saved, &mut held))
            .and_then(|_| held.set_modified(std::fs::metadata(copy)?.modified()?))
            .and_then(|()| held.sync_all())
            .and_then(|()| {
                drop(held);
                std::fs::rename(&lock, &index)
            }),
        None => {
            drop(held);
            match std::fs::remove_file(&index) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => std::fs::remove_file(&lock),
            }
        }
    };
    if let Err(e) = done {
        let _ = std::fs::remove_file(&lock);
        return Err(io_error("Could not put the staging area back.".into(), e).into());
    }
    Ok(String::new())
}

// ---------------------------------------------------------------------------------------
// File content

/// What is at a path now, found without following a symbolic link. Recording and
/// checking both read a path through [`state_now`], so they cannot disagree.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Now {
    /// Nothing, or a file or link with its content.
    State(PathState),
    /// A real folder is at the path.
    Folder,
    /// A folder on the way is a file (named): the path lies beneath it.
    BeneathFile(String),
    /// Something that is neither a file, a link nor a folder.
    Other,
    /// A folder on the way is a symbolic link (named): undo never goes through it.
    Linked(String),
}

/// How a step left a path that is not absent, a file or a link; such a path is recorded
/// `Absent` in [`FilesRecord::paths`] and its shape here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// A real folder is at the path.
    Folder,
    /// A folder on the way is a file.
    BeneathFile,
    /// Neither a file, a link nor a folder.
    Other,
}

/// What a path's state is recorded as: its [`PathState`], and its [`Shape`] when it is
/// none of absent, file or link. A path beyond a symbolic link is recorded `Absent`: the
/// check refuses it whatever the record says.
fn recorded(now: &Now) -> (PathState, Option<Shape>) {
    match now {
        Now::State(state) => (*state, None),
        Now::Folder => (PathState::Absent, Some(Shape::Folder)),
        Now::BeneathFile(_) => (PathState::Absent, Some(Shape::BeneathFile)),
        Now::Other => (PathState::Absent, Some(Shape::Other)),
        Now::Linked(_) => (PathState::Absent, None),
    }
}

/// What a check expects at a path: as recorded, or nothing known (never equal).
type Expected = Option<(PathState, Option<Shape>)>;

/// What is at `rel` in `workdir` now. A path the system cannot hold as a path
/// ([`platform::listed_path_allowed`]) is never looked at: an error.
fn state_now(workdir: &Path, hash: gix::hash::Kind, rel: &str) -> Result<Now> {
    let failed = |e: std::io::Error| io_error(format!("Could not look at {rel:?}."), e);
    if !platform::listed_path_allowed(rel) {
        return Err(failed(std::io::Error::from(
            std::io::ErrorKind::InvalidInput,
        )));
    }
    let mut full = workdir.to_path_buf();
    let mut walked = String::new();
    let mut names = rel.split('/').peekable();
    while let Some(name) = names.next() {
        full.push(name);
        if !walked.is_empty() {
            walked.push('/');
        }
        walked.push_str(name);
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Now::State(PathState::Absent));
            }
            Err(e) => return Err(failed(e)),
        };
        if names.peek().is_some() {
            if meta.file_type().is_symlink() {
                return Ok(Now::Linked(walked));
            }
            if !meta.is_dir() {
                return Ok(Now::BeneathFile(walked));
            }
            continue;
        }
        if meta.is_dir() {
            return Ok(Now::Folder);
        }
        if !(meta.is_file() || meta.file_type().is_symlink()) {
            return Ok(Now::Other);
        }
        let (bytes, kind) = read_raw(&full, &meta, None).map_err(failed)?;
        let id = blob_id(hash, &bytes)?;
        return Ok(Now::State(PathState::Present { kind, id }));
    }
    Ok(Now::State(PathState::Absent))
}

/// The raw bytes at `full` (a link: its target text) and their kind; `meta` is what an
/// earlier look found there. A file is opened without following a link and checked again
/// on the open handle, so one swapped for a link or a FIFO since is not followed; with a
/// `bound`, at most one byte past it is read (the caller sees the file grew past it).
fn read_raw(
    full: &Path,
    meta: &std::fs::Metadata,
    bound: Option<u64>,
) -> std::io::Result<(Vec<u8>, SavedKind)> {
    if meta.file_type().is_symlink() {
        let target = std::fs::read_link(full)?;
        let bytes = gix::path::into_bstr(target)
            .map_err(std::io::Error::other)?
            .into_owned()
            .into();
        return Ok((bytes, SavedKind::Link));
    }
    let file = platform::open_no_follow(full)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(std::io::Error::other("no longer a regular file"));
    }
    let expected = opened
        .len()
        .min(bound.map_or(u64::MAX, |b| b.saturating_add(1)));
    let mut bytes = Vec::with_capacity(usize::try_from(expected).unwrap_or(0));
    match bound {
        Some(bound) => file.take(bound.saturating_add(1)).read_to_end(&mut bytes)?,
        None => (&file).read_to_end(&mut bytes)?,
    };
    let kind = match platform::working_file_executable(full) {
        true => SavedKind::Executable,
        false => SavedKind::File,
    };
    Ok((bytes, kind))
}

/// Compares each path with what is expected there; the refusal names what moved.
///
/// A path beyond a symbolic link is always in the way. A path that is a folder, or lies
/// beneath a file, is as the step left it only when the step left it so; otherwise that
/// folder or file is in the way.
fn compare(repo: &Repo, expected: &[(String, Expected)]) -> std::result::Result<(), Refusal> {
    compare_any(
        repo,
        expected
            .iter()
            .map(|(path, want)| (path, std::slice::from_ref(want))),
        &|_, _| Ok(false),
    )
}

/// [`compare`], each path passing when it is as any one of its expected states, or when
/// `also` accepts what is there now.
fn compare_any<'a>(
    repo: &Repo,
    expected: impl IntoIterator<Item = (&'a String, &'a [Expected])>,
    also: &dyn Fn(&str, &Now) -> std::result::Result<bool, Refusal>,
) -> std::result::Result<(), Refusal> {
    let hash = repo.gix_for_read().map_err(Refusal::Failed)?.object_hash();
    let (mut in_way, mut changed) = (Vec::new(), Vec::new());
    let mut block = |name: String| {
        if !in_way.contains(&name) {
            in_way.push(name);
        }
    };
    for (path, wants) in expected {
        let now = state_now(repo.workdir(), hash, path).map_err(Refusal::Failed)?;
        if let Now::Linked(link) = now {
            block(link);
            continue;
        }
        if wants.iter().any(|want| Some(recorded(&now)) == *want) || also(path, &now)? {
            continue;
        }
        match now {
            Now::BeneathFile(file) => block(file),
            Now::Folder => block(path.clone()),
            _ => changed.push(path.clone()),
        }
    }
    if !in_way.is_empty() {
        return Err(Refusal::Moved(format!(
            "Files Git does not track are where the undo would write: {}. Move them away first.",
            cut_list(&in_way)
        )));
    }
    if !changed.is_empty() {
        return Err(Refusal::Moved(format!(
            "These files changed after this step: {}.",
            cut_list(&changed)
        )));
    }
    Ok(())
}

/// Each path is as `after.paths` says; used by [`write_content_back`] and by the restore
/// of the tracked files an apply or pop changed (`mixed.rs`). The guard captures each path
/// as it is when it runs.
///
/// The check's baseline is the after-record; the guard runs only at a stop, in the undo's
/// own turn, so its baseline is the state the undo left, never the state when a finish
/// runs.
pub(crate) fn paths_as_left(ctx: &PlanCtx<'_>, paths: &[String]) -> (Check, Guard) {
    let expected = left_as(ctx, paths);
    let check: Check = Box::new(move |repo: &Repo| compare(repo, &expected));
    let paths = paths.to_vec();
    let guard: Guard = Arc::new(move |repo: &Repo| {
        let hash = repo.gix_for_read()?.object_hash();
        let captured = paths
            .iter()
            .map(|path| {
                let now = state_now(repo.workdir(), hash, path)?;
                Ok((path.clone(), Some(recorded(&now))))
            })
            .collect::<Result<Vec<_>>>()?;
        let check: Check = Box::new(move |repo: &Repo| compare(repo, &captured));
        Ok(check)
    });
    (check, guard)
}

/// The late check of an action over `paths` checked by [`paths_as_left`]: each path as
/// the step left it; for the action that failed, also as it was before the step (what
/// the undo puts back), when that is saved.
pub(crate) fn paths_late(ctx: &PlanCtx<'_>, paths: &[String]) -> Late {
    let either: Vec<(String, [Expected; 2])> = left_as(ctx, paths)
        .into_iter()
        .zip(put_back(ctx, paths))
        .map(|((path, left), back)| (path, [left, back]))
        .collect();
    let reset = ResetRan::of(ctx);
    let git = ctx.git.clone();
    let check: LateCheck = Arc::new(move |repo: &Repo, ran: bool| {
        let wants = if ran { 2 } else { 1 };
        let commit = match &reset {
            Some(reset) => reset.ran(repo)?,
            None => None,
        };
        // Git's answer for `core.symlinks`: asked at most once in this run of the check.
        let asked = Cell::new(None);
        compare_any(
            repo,
            either.iter().map(|(path, w)| (path, &w[..wants])),
            &|path, now| match commit {
                Some(commit) => as_reset_left(repo, &git, &asked, commit, path, now),
                None => Ok(false),
            },
        )
    });
    Late {
        reads: Reads::Files,
        check,
    }
}

/// In a hard-reset undo, the commit its own `reset --keep` went back to: while HEAD is
/// where it was before the step, that reset ran, and what it left (each path as that
/// commit has it, the index as its tree) is a third state a stuck finish accepts besides
/// the after-record and the saved before-state. Never the state as it is now.
#[derive(Clone)]
struct ResetRan {
    /// Where HEAD was before the step: the undo's reset ran while HEAD is there.
    head: HeadRecord,
    /// The commit HEAD was at before the step; `None` on an unborn branch.
    commit: Option<ObjectId>,
}

impl ResetRan {
    /// For a hard-reset step, what its undo's reset goes back to, from the before-record;
    /// `None` for every other kind.
    fn of(ctx: &PlanCtx<'_>) -> Option<ResetRan> {
        if ctx.spec.kind != StepKind::ResetHard {
            return None;
        }
        let commit = match &ctx.before.head {
            HeadRecord::Branch { id, .. } | HeadRecord::Detached(id) => Some(*id),
            HeadRecord::Unborn(_) => None,
        };
        Some(ResetRan {
            head: ctx.before.head.clone(),
            commit,
        })
    }

    /// `Some(commit)` (`Some(None)`: unborn, no tree) when HEAD is where it was before
    /// the step, so the undo's reset ran.
    fn ran(&self, repo: &Repo) -> std::result::Result<Option<Option<ObjectId>>, Refusal> {
        let now = HeadRecord::read(repo).map_err(Refusal::Failed)?;
        Ok((now == self.head).then_some(self.commit))
    }
}

/// Whether `now` at `path` is as `commit`'s tree has it (absent where it has nothing), a
/// file compared as Git would store it (a link entry also as the file Git checks it out
/// as where links are off: [`file_for_link`]).
fn as_reset_left(
    repo: &Repo,
    git: &GitStatus,
    asked: &Cell<Option<bool>>,
    commit: Option<ObjectId>,
    path: &str,
    now: &Now,
) -> std::result::Result<bool, Refusal> {
    let gix = repo.gix_for_read().map_err(Refusal::Failed)?;
    let entry = match commit {
        Some(commit) => blob_at(&gix, commit, path)?,
        None => None,
    };
    match (now, entry) {
        (Now::State(PathState::Absent), None) => Ok(true),
        (Now::State(PathState::Present { kind, id }), Some((mode, blob))) => {
            Ok((same_kind(*kind, mode)
                && (*id == blob
                    || (*kind != SavedKind::Link
                        && converted_is_one_of(repo, &gix, path, &[blob])?)))
                || file_for_link(*kind, *id, mode, blob, asked, repo, git))
        }
        _ => Ok(false),
    }
}

/// Each path in `paths` as `before.files.content` saved it, when it did.
fn put_back(ctx: &PlanCtx<'_>, paths: &[String]) -> Vec<Expected> {
    let saved: HashMap<&str, PathState> = ctx
        .before
        .files
        .content
        .iter()
        .map(|saved| (saved.path.as_str(), saved.was))
        .collect();
    paths
        .iter()
        .map(|path| saved.get(path.as_str()).map(|was| (*was, None)))
        .collect()
}

/// Each path in `paths` with the state `after.paths` and `after.files.left_as` record.
fn left_as(ctx: &PlanCtx<'_>, paths: &[String]) -> Vec<(String, Expected)> {
    let after: HashMap<&str, PathState> = ctx
        .after
        .files
        .paths
        .iter()
        .map(|(path, state)| (path.as_str(), *state))
        .collect();
    let shapes: HashMap<&str, Shape> = ctx
        .after
        .files
        .left_as
        .iter()
        .map(|(path, shape)| (path.as_str(), *shape))
        .collect();
    // A path the after-record does not hold cannot be shown unchanged.
    paths
        .iter()
        .map(|path| {
            let left = after
                .get(path.as_str())
                .map(|state| (*state, shapes.get(path.as_str()).copied()));
            (path.clone(), left)
        })
        .collect()
}

/// Every blob in `ids` exists.
fn blobs_exist(repo: &Repo, ids: &[ObjectId]) -> std::result::Result<(), Refusal> {
    let gix = repo.gix_for_read().map_err(Refusal::Failed)?;
    match ids.iter().all(|id| gix.has_object(id)) {
        true => Ok(()),
        false => Err(Refusal::Cannot(CannotUndo::DataGone)),
    }
}

/// Writes the saved bytes of every `Present` path back, raw, kind and executable bit
/// restored; checks each path is as `after.paths` says, and that a folder the step left
/// where content goes back holds nothing the after index does not track (what it does
/// track, `reset --keep` takes away). `None` when nothing was saved.
pub(crate) fn write_content_back(
    ctx: &PlanCtx<'_>,
) -> std::result::Result<Option<Action>, Refusal> {
    let present = present(ctx);
    if present.is_empty() {
        return Ok(None);
    }
    let paths: Vec<String> = present.iter().map(|(path, ..)| path.clone()).collect();
    let ids: Vec<ObjectId> = present.iter().map(|(_, _, id)| *id).collect();
    let (as_left, _) = paths_as_left(ctx, &paths);
    let folders: Vec<String> = ctx
        .after
        .files
        .left_as
        .iter()
        .filter(|(path, shape)| *shape == Shape::Folder && paths.contains(path))
        .map(|(path, _)| path.clone())
        .collect();
    let after_index = match folders.is_empty() {
        true => None,
        false => copy_of(&ctx.after.files.index)?,
    };
    let Late { check: either, .. } = paths_late(ctx, &paths);
    // Late, never ran: as left, or as the undo's own reset left it; failed: also as
    // written back. A folder still there holds only what the after index tracks.
    let folders = Arc::new(folders);
    let (kept, held, index) = (ids.clone(), folders.clone(), after_index.clone());
    let late: LateCheck = Arc::new(move |repo: &Repo, ran: bool| {
        blobs_exist(repo, &kept)?;
        either(repo, ran)?;
        let still: Vec<String> = held
            .iter()
            .filter(|folder| repo.workdir().join(folder).is_dir())
            .cloned()
            .collect();
        if still.is_empty() {
            return Ok(());
        }
        let tracked = read_copy(repo, index.as_deref())?;
        folders_hold_only_tracked(repo, &still, tracked.as_deref())
    });
    let kept = ids.clone();
    let makes_link = links_to_prove(
        platform::MAKING_LINKS_MAY_BE_REFUSED,
        present.iter().map(|(_, kind, _)| *kind),
    );
    let check: Check = Box::new(move |repo: &Repo| {
        blobs_exist(repo, &kept)?;
        as_left(repo)?;
        if makes_link {
            links_can_be_made(repo)?;
        }
        if folders.is_empty() {
            return Ok(());
        }
        let tracked = read_copy(repo, after_index.as_deref())?;
        folders_hold_only_tracked(repo, &folders, tracked.as_deref())
    });
    let guard: Guard = Arc::new(move |repo: &Repo| {
        let inner = emptied_or_as_now(repo, &paths)?;
        let ids = ids.clone();
        let check: Check = Box::new(move |repo: &Repo| {
            blobs_exist(repo, &ids)?;
            inner(repo)
        });
        Ok(check)
    });
    let words = format!(
        "GitPerseus writes the saved content of {} back",
        files(present.len())
    );
    let work = Arc::new(move |repo: &Repo| write_back(repo, &present));
    Ok(Some(Action {
        run: ActionRun::InProcess { words, work },
        check,
        guard,
        late: Some(Late {
            reads: Reads::Files,
            check: late,
        }),
    }))
}

/// Whether an undo that writes back `kinds` must first prove the system lets GitPerseus make
/// a link: only where making one may be refused (`may_be_refused`, Windows; Unix never
/// asks) and only when at least one of them is a link.
fn links_to_prove(may_be_refused: bool, mut kinds: impl Iterator<Item = SavedKind>) -> bool {
    may_be_refused && kinds.any(|kind| kind == SavedKind::Link)
}

/// `This undo would recreate a link, …`: the system did not let GitPerseus make one.
const LINKS_REFUSED: &str = "This undo would recreate a link, and Windows will not let GitPerseus \
                             make links here. Turn on Developer Mode, then try again.";

/// Refuses, before anything is written, when the system will not let GitPerseus make a link:
/// makes one throw-away link in the undo store's own folder (inside the git directory,
/// never the working tree; it holds the copies this undo writes back), then removes it.
/// Reached only where making a link may be refused ([`links_to_prove`]).
fn links_can_be_made(repo: &Repo) -> std::result::Result<(), Refusal> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let probe = repo
        .git_dir()
        .join(crate::steps::UNDO_DIR)
        .join(format!(".link-check-{}-{nanos}", std::process::id()));
    match platform::make_symlink(b"perseus", &probe) {
        Ok(()) => {
            // Never followed: removing a link removes the link itself.
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(Refusal::Failed(CoreError {
            kind: ErrorKind::Io,
            message: LINKS_REFUSED.into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })),
    }
}

/// `Files Git does not track are where the undo would write: …`
fn in_the_way(paths: &[String]) -> Refusal {
    Refusal::Moved(format!(
        "Files Git does not track are where the undo would write: {}. Move them away first.",
        cut_list(paths)
    ))
}

/// Refuses, as in the way, the first entry under each folder (walked without following a
/// link, in name order) that `tracked` does not hold at its path: a file, a link, anything
/// else, or an empty folder.
fn folders_hold_only_tracked(
    repo: &Repo,
    folders: &[String],
    tracked: Option<&gix::index::State>,
) -> std::result::Result<(), Refusal> {
    for folder in folders {
        if let Some(found) = untracked_under(repo.workdir(), folder, tracked)
            .map_err(|e| Refusal::Failed(io_error(format!("Could not look at {folder:?}."), e)))?
        {
            return Err(in_the_way(&[found]));
        }
    }
    Ok(())
}

/// The first entry under `rel` that `tracked` does not hold, if any.
fn untracked_under(
    workdir: &Path,
    rel: &str,
    tracked: Option<&gix::index::State>,
) -> std::io::Result<Option<String>> {
    let mut names: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(workdir.join(rel))? {
        let name = entry?.file_name();
        names.push(name.to_string_lossy().into_owned());
    }
    if names.is_empty() {
        return Ok(Some(rel.to_owned()));
    }
    names.sort();
    for name in names {
        let path = format!("{rel}/{name}");
        let meta = std::fs::symlink_metadata(workdir.join(&path))?;
        if meta.is_dir() {
            if let Some(found) = untracked_under(workdir, &path, tracked)? {
                return Ok(Some(found));
            }
            continue;
        }
        let held =
            tracked.is_some_and(|index| index.entry_by_path(path.as_bytes().as_bstr()).is_some());
        if !held {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// The guard of [`write_content_back`], run at a stop in the undo's own turn: each path
/// as the stop left it (its baseline, never the state when a finish runs), except that a
/// path where a folder is now passes later when that folder is empty or gone (the write
/// removes an empty folder first). A non-empty folder there, or a file or link that
/// appeared, does not pass.
fn emptied_or_as_now(repo: &Repo, paths: &[String]) -> Result<Check> {
    let hash = repo.gix_for_read()?.object_hash();
    let (mut folders, mut others) = (Vec::new(), Vec::new());
    for path in paths {
        match state_now(repo.workdir(), hash, path)? {
            Now::Folder => folders.push(path.clone()),
            now => others.push((path.clone(), Some(recorded(&now)))),
        }
    }
    Ok(Box::new(move |repo: &Repo| {
        compare(repo, &others)?;
        let hash = repo.gix_for_read().map_err(Refusal::Failed)?.object_hash();
        for path in &folders {
            match state_now(repo.workdir(), hash, path).map_err(Refusal::Failed)? {
                Now::State(PathState::Absent) => {}
                Now::Folder => {
                    let found = untracked_under(repo.workdir(), path, None).map_err(|e| {
                        Refusal::Failed(io_error(format!("Could not look at {path:?}."), e))
                    })?;
                    match found {
                        // Only the folder itself: it is empty.
                        Some(found) if found == *path => {}
                        Some(found) => return Err(in_the_way(&[found])),
                        None => return Err(in_the_way(std::slice::from_ref(path))),
                    }
                }
                Now::BeneathFile(file) | Now::Linked(file) => return Err(in_the_way(&[file])),
                Now::State(PathState::Present { .. }) | Now::Other => {
                    return Err(in_the_way(std::slice::from_ref(path)));
                }
            }
        }
        Ok(())
    }))
}

/// Checks every folder on the way to `rel` is a real folder or missing (`create`: makes
/// the missing ones). A symbolic link or a file on the way is in the way.
fn parents(repo: &Repo, rel: &str, create: bool) -> Result<()> {
    repo.check_relative(rel)?;
    let names: Vec<&str> = rel.split('/').collect();
    let mut full = repo.workdir().to_path_buf();
    for name in &names[..names.len() - 1] {
        full.push(name);
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(CoreError::new(
                    ErrorKind::Io,
                    format!(
                        "{} is in the way of {rel:?}: it is not a folder.",
                        full.strip_prefix(repo.workdir()).unwrap_or(&full).display()
                    ),
                ));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => {
                std::fs::create_dir(&full)
                    .map_err(|e| io_error(format!("Could not create a folder for {rel:?}."), e))?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_error(format!("Could not look at {rel:?}."), e)),
        }
    }
    Ok(())
}

/// The first pass of the in-process work: nothing on the way to `rel` is a link or a
/// file, and no folder is at `rel` itself (`empty_folder`: except an empty real folder,
/// which the write removes first).
fn writable(repo: &Repo, rel: &str, empty_folder: bool) -> Result<()> {
    parents(repo, rel, false)?;
    let full = repo.workdir().join(rel);
    if std::fs::symlink_metadata(&full).is_ok_and(|meta| meta.is_dir())
        && !(empty_folder && is_empty_folder(&full))
    {
        return Err(CoreError::new(
            ErrorKind::Io,
            format!("A folder is at {rel:?}; GitPerseus does not replace it."),
        ));
    }
    Ok(())
}

/// A real folder (not a link) with nothing in it.
fn is_empty_folder(full: &Path) -> bool {
    std::fs::symlink_metadata(full).is_ok_and(|meta| meta.is_dir())
        && std::fs::read_dir(full).is_ok_and(|mut entries| entries.next().is_none())
}

/// The in-process work of [`write_content_back`]: every path is checked first, so a
/// path in the way stops it before anything is written. Safe to run again after it
/// stopped part-way: a file that already holds its saved bytes is written once more.
fn write_back(
    repo: &Repo,
    present: &[(String, SavedKind, ObjectId)],
) -> std::result::Result<String, WorkFailed> {
    for (path, ..) in present {
        writable(repo, path, true).map_err(WorkFailed::unchanged)?;
    }
    let gix = repo.gix_for_read().map_err(WorkFailed::unchanged)?;
    for (path, kind, id) in present {
        parents(repo, path, true)?;
        let full = repo.workdir().join(path);
        if is_empty_folder(&full) {
            // `remove_dir` removes only an empty folder, never a link.
            std::fs::remove_dir(&full)
                .map_err(|e| io_error(format!("Could not write {path:?} back."), e))?;
        }
        let blob = gix
            .find_blob(*id)
            .map_err(|e| io_error(format!("The saved content of {path:?} is gone."), e))?;
        write_one(repo, path, *kind, &blob.data)?;
    }
    Ok(present
        .iter()
        .map(|(path, ..)| path.as_str())
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Writes `bytes` at `rel` as `kind`, replacing a file or link there. The kind is the one
/// recorded from the disk, so a saved link was a real link there and goes back as one,
/// whatever `core.symlinks` says (on Windows, where Git may check link entries out as
/// files, such a file was recorded as a file and goes back as a file).
fn write_one(repo: &Repo, rel: &str, kind: SavedKind, bytes: &[u8]) -> Result<()> {
    let full = repo.workdir().join(rel);
    let failed = |e: std::io::Error| io_error(format!("Could not write {rel:?} back."), e);
    let there = match std::fs::symlink_metadata(&full) {
        Ok(meta) if meta.is_dir() => {
            return Err(CoreError::new(
                ErrorKind::Io,
                format!("A folder is where {rel:?} goes back."),
            ));
        }
        Ok(meta) => Some(meta),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(failed(e)),
    };
    match kind {
        SavedKind::Link => {
            if there.is_some() {
                std::fs::remove_file(&full).map_err(failed)?;
            }
            platform::make_symlink(bytes, &full).map_err(failed)
        }
        SavedKind::File | SavedKind::Executable => {
            let regular = there.as_ref().is_some_and(|meta| meta.is_file());
            if !regular {
                if there.is_some() {
                    std::fs::remove_file(&full).map_err(failed)?;
                }
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&full)
                    .map_err(failed)?;
            }
            // No sync per file: the saved content stays in the object store, so a crash
            // loses nothing, and a sync per file made a folder's undo take seconds.
            save_file(repo, rel, bytes, None, false)?;
            platform::set_executable(&full, kind == SavedKind::Executable).map_err(failed)
        }
    }
}

/// After a hard-reset undo's `reset --keep` (and the index), removes each tracked file the
/// person had deleted before the step that `reset --keep` checked out again: a path saved
/// absent before and left absent by the step. Up front each such path must still be
/// absent. A path is removed only when it is a file or link holding the blob the commit
/// before or after the step has there (a file compared as Git would store it, through
/// its line-ending and encoding conversions, without a filter driver); never through a
/// link, never a folder. `None` when there is no such path.
///
/// Baselines: up front, absent as the after-record has it; the guard and the late check,
/// the blobs the recorded commits (before and after the step) hold, never the state as it
/// is when they run.
pub(crate) fn remove_left_by_git(
    ctx: &PlanCtx<'_>,
) -> std::result::Result<Option<Action>, Refusal> {
    let commit = |head: &HeadRecord| match head {
        HeadRecord::Branch { id, .. } | HeadRecord::Detached(id) => Some(*id),
        HeadRecord::Unborn(_) => None,
    };
    let commits = [commit(&ctx.before.head), commit(&ctx.after.head)];
    let shaped: HashSet<&str> = ctx
        .after
        .files
        .left_as
        .iter()
        .map(|(path, _)| path.as_str())
        .collect();
    let after: HashMap<&str, PathState> = ctx
        .after
        .files
        .paths
        .iter()
        .map(|(path, state)| (path.as_str(), *state))
        .collect();
    let deleted: Vec<String> = ctx
        .before
        .files
        .content
        .iter()
        .filter(|saved| saved.was == PathState::Absent)
        .filter(|saved| {
            after.get(saved.path.as_str()) == Some(&PathState::Absent)
                && !shaped.contains(saved.path.as_str())
        })
        .map(|saved| saved.path.clone())
        .collect();
    if deleted.is_empty() {
        return Ok(None);
    }
    let expected: Vec<(String, Expected)> = deleted
        .iter()
        .map(|path| (path.clone(), Some((PathState::Absent, None))))
        .collect();
    let check: Check = Box::new(move |repo: &Repo| compare(repo, &expected));
    let (again, later) = (deleted.clone(), deleted.clone());
    let (git_late, git_guard, git_work) = (ctx.git.clone(), ctx.git.clone(), ctx.git.clone());
    let late: LateCheck = Arc::new(move |repo: &Repo, _ran: bool| {
        git_wrote_or_nothing(repo, &git_late, &later, &commits).map(|_| ())
    });
    let guard: Guard = Arc::new(move |_: &Repo| {
        let paths = again.clone();
        let git = git_guard.clone();
        let check: Check = Box::new(move |repo: &Repo| {
            git_wrote_or_nothing(repo, &git, &paths, &commits).map(|_| ())
        });
        Ok(check)
    });
    let words = format!(
        "GitPerseus removes {} Git wrote where none was before the step",
        files(deleted.len())
    );
    let work = Arc::new(move |repo: &Repo| {
        let remove =
            git_wrote_or_nothing(repo, &git_work, &deleted, &commits).map_err(|refusal| {
                WorkFailed::unchanged(match refusal {
                    Refusal::Moved(sentence) => CoreError::new(ErrorKind::Io, sentence),
                    Refusal::Failed(e) => e,
                    Refusal::Cannot(_) => CoreError::new(ErrorKind::Io, "The saved data is gone."),
                })
            })?;
        for path in &remove {
            std::fs::remove_file(repo.workdir().join(path))
                .map_err(|e| io_error(format!("Could not remove {path:?}."), e))?;
        }
        Ok(remove.join("\n"))
    });
    Ok(Some(Action {
        run: ActionRun::InProcess { words, work },
        check,
        guard,
        late: Some(Late {
            reads: Reads::Nothing,
            check: late,
        }),
    }))
}

/// `GitPerseus cannot tell whether G is the file Git wrote back. …`
fn not_known_as_gits(path: &str) -> Refusal {
    Refusal::Moved(format!(
        "GitPerseus cannot tell whether {path} is the file Git wrote back. {path} was not there \
         before this step: delete it and press {} to finish the undo, or keep it.",
        platform::UNDO_KEYS
    ))
}

/// Each path is absent, a real folder, or a file or link holding exactly the blob one of
/// `commits` has at that path (a link: its text; a file: its raw bytes, or those bytes as
/// Git would store them; the executable bit aside): the paths of the last sort, which Git
/// wrote. Anything else refuses, naming it; a path beyond a link or a file is in the way.
fn git_wrote_or_nothing(
    repo: &Repo,
    git: &GitStatus,
    paths: &[String],
    commits: &[Option<ObjectId>],
) -> std::result::Result<Vec<String>, Refusal> {
    let gix = repo.gix_for_read().map_err(Refusal::Failed)?;
    let hash = gix.object_hash();
    let mut git_wrote = Vec::new();
    // Git's answer for `core.symlinks`, asked once, and only when a link entry meets a file.
    let asked = Cell::new(None);
    for path in paths {
        let (kind, id) = match state_now(repo.workdir(), hash, path).map_err(Refusal::Failed)? {
            Now::State(PathState::Absent) | Now::Folder => continue,
            Now::State(PathState::Present { kind, id }) => (kind, id),
            Now::BeneathFile(file) | Now::Linked(file) => return Err(in_the_way(&[file])),
            Now::Other => return Err(in_the_way(std::slice::from_ref(path))),
        };
        let mut blobs = Vec::new();
        let mut link_text = false;
        for commit in commits.iter().flatten() {
            if let Some((mode, blob)) = blob_at(&gix, *commit, path)? {
                if same_kind(kind, mode) {
                    blobs.push(blob);
                } else if file_for_link(kind, id, mode, blob, &asked, repo, git) {
                    link_text = true;
                }
            }
        }
        let held = link_text
            || blobs.contains(&id)
            || (kind != SavedKind::Link && converted_is_one_of(repo, &gix, path, &blobs)?);
        if !held {
            return Err(not_known_as_gits(path));
        }
        git_wrote.push(path.clone());
    }
    Ok(git_wrote)
}

/// Whether the file at `path`, converted as Git would store it (line endings, `text` and
/// `eol` attributes, encodings; no filter driver is run), hashes to one of `blobs`.
fn converted_is_one_of(
    repo: &Repo,
    gix: &gix::Repository,
    path: &str,
    blobs: &[ObjectId],
) -> std::result::Result<bool, Refusal> {
    if blobs.is_empty() {
        return Ok(false);
    }
    let bytes = std::fs::read(repo.workdir().join(path))
        .map_err(|e| Refusal::Failed(io_error(format!("Could not read {path:?}."), e)))?;
    let index = gix
        .index_or_empty()
        .map_err(|e| Refusal::Failed(io_error("Could not read the index.".into(), e)))?;
    for blob in blobs {
        let indexed = gix.find_blob(*blob).map(|b| b.data.clone()).ok();
        let stored =
            crate::read::diff::to_git_form(gix, &index, path, bytes.clone(), indexed.as_deref())
                .map_err(Refusal::Failed)?;
        if blob_id(gix.object_hash(), &stored).map_err(Refusal::Failed)? == *blob {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The mode and blob `commit`'s tree has at `path`, if a blob or link is there.
fn blob_at(
    gix: &gix::Repository,
    commit: ObjectId,
    path: &str,
) -> std::result::Result<Option<(gix::object::tree::EntryKind, ObjectId)>, Refusal> {
    let unreadable =
        |e: &dyn std::fmt::Display| Refusal::Failed(io_error("Could not read a commit.".into(), e));
    let Some(object) = gix.try_find_object(commit).map_err(|e| unreadable(&e))? else {
        return Err(Refusal::Cannot(CannotUndo::DataGone));
    };
    let tree = object
        .try_into_commit()
        .map_err(|e| unreadable(&e))?
        .tree()
        .map_err(|e| unreadable(&e))?;
    let entry = tree
        .lookup_entry_by_path(path)
        .map_err(|e| unreadable(&e))?;
    Ok(entry
        .map(|e| (e.mode().kind(), e.object_id()))
        .filter(|(kind, _)| {
            !matches!(
                kind,
                gix::object::tree::EntryKind::Tree | gix::object::tree::EntryKind::Commit
            )
        }))
}

/// Whether the plain file now on disk (`kind`, blob `id`) is how Git checked out the link
/// entry `mode` (blob `blob`): only where link entries may be files
/// ([`platform::LINKS_MAY_BE_FILES`], never on Unix, which asks nothing), when the file
/// holds exactly the link's text (`id == blob`, no conversion), and Git itself says it
/// checks links out as files ([`links_checked_out`], asked at most once per check through
/// `asked`, and only when a link entry meets such a file). The baseline is the recorded
/// commit's blob, never the state as it is now.
fn file_for_link(
    kind: SavedKind,
    id: ObjectId,
    mode: gix::object::tree::EntryKind,
    blob: ObjectId,
    asked: &Cell<Option<bool>>,
    repo: &Repo,
    git: &GitStatus,
) -> bool {
    platform::LINKS_MAY_BE_FILES
        && kind == SavedKind::File
        && mode == gix::object::tree::EntryKind::Link
        && id == blob
        && !asked.get().unwrap_or_else(|| {
            let links = links_checked_out(repo, git);
            asked.set(Some(links));
            links
        })
}

/// Whether Git checks link entries out as links in `repo`: its own effective answer for
/// `core.symlinks` (`git config --type=bool --get`, run as the app runs Git), unset or
/// unreadable counting as Git for Windows' default, false ([`platform::links_checked_out`]).
/// Reached only where link entries may be files.
fn links_checked_out(repo: &Repo, git: &GitStatus) -> bool {
    let env = git.env.get_blocking();
    let probe = crate::write::runner::probe_blocking(
        &git.git,
        &env,
        repo.workdir(),
        &["config", "--type=bool", "--get", "core.symlinks"],
    );
    platform::links_checked_out(platform::config_bool(probe))
}

/// A saved kind matches a tree entry's: a file either way for a blob, a link for a link.
fn same_kind(kind: SavedKind, mode: gix::object::tree::EntryKind) -> bool {
    use gix::object::tree::EntryKind as E;
    match kind {
        SavedKind::File | SavedKind::Executable => matches!(mode, E::Blob | E::BlobExecutable),
        SavedKind::Link => mode == E::Link,
    }
}

/// The first path (in path order) that is a file in the index or in HEAD's commit and is
/// now, on disk, a real folder holding at least one file, link or other entry at any
/// depth: Git's hard reset deletes those to write the file back. Only the paths the
/// status lists as changed are looked at (a file replaced by a folder is listed as
/// deleted, a staged deletion too), and every index entry flagged assume-valid
/// (`--assume-unchanged`, `core.ignoreStat`), which the status skips and Git's reset does
/// not; a submodule is skipped. Reads the status the way the copy set does, so no filter
/// program runs in-process; needs no undo record.
pub(crate) fn folder_where_a_tracked_file_was(repo: &Repo) -> Result<Option<String>> {
    folder_where_a_tracked_file_was_among(repo, changes(repo)?.tracked)
}

/// [`folder_where_a_tracked_file_was`], given the tracked paths the status listed when
/// they were read in this same turn (the hard reset's record, [`record_before`]); read
/// now when not given.
pub(crate) fn folder_where_a_tracked_file_was_given(
    repo: &Repo,
    tracked: Option<BTreeSet<String>>,
) -> Result<Option<String>> {
    match tracked {
        Some(tracked) => folder_where_a_tracked_file_was_among(repo, tracked),
        None => folder_where_a_tracked_file_was(repo),
    }
}

/// [`folder_where_a_tracked_file_was`], given the tracked paths the status lists.
fn folder_where_a_tracked_file_was_among(
    repo: &Repo,
    mut tracked: BTreeSet<String>,
) -> Result<Option<String>> {
    let gix = repo.gix_for_read()?;
    let index = gix
        .index_or_empty()
        .map_err(|e| list_failed("Could not read the index.", &e))?;
    tracked.extend(
        index
            .entries()
            .iter()
            .filter(|entry| entry.flags.contains(gix::index::entry::Flags::ASSUME_VALID))
            .filter_map(|entry| entry.path(&index).to_str().ok().map(str::to_owned)),
    );
    for path in tracked {
        if !platform::listed_path_allowed(&path) {
            continue;
        }
        let full = repo.workdir().join(&path);
        if !std::fs::symlink_metadata(&full).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let submodule = match index.entry_by_path(BStr::new(&path)) {
            Some(entry) => entry.mode == gix::index::entry::Mode::COMMIT,
            None => gix
                .head_tree()
                .ok()
                .and_then(|tree| tree.lookup_entry_by_path(&path).ok().flatten())
                .is_none_or(|entry| {
                    entry.mode().kind() != gix::object::tree::EntryKind::Blob
                        && entry.mode().kind() != gix::object::tree::EntryKind::BlobExecutable
                        && entry.mode().kind() != gix::object::tree::EntryKind::Link
                }),
        };
        if !submodule && holds_an_entry(&full) {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Whether the folder `full` holds anything but folders, at any depth (never entering a
/// link).
fn holds_an_entry(full: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(full) else {
        return false;
    };
    entries.flatten().any(|entry| match entry.file_type() {
        Ok(t) if t.is_dir() => holds_an_entry(&entry.path()),
        _ => true,
    })
}

/// Removes the paths absent before and present after (and folders the step created that
/// are now empty); same check.
pub(crate) fn remove_created(ctx: &PlanCtx<'_>) -> std::result::Result<Option<Action>, Refusal> {
    let created = created_paths(ctx);
    if created.is_empty() {
        return Ok(None);
    }
    let (check, guard) = paths_as_left(ctx, &created);
    let late = paths_late(ctx, &created);
    // The new folders above what is removed, deepest first.
    let mut folders: Vec<String> = ctx
        .before
        .files
        .new_folders
        .iter()
        .filter(|folder| {
            created
                .iter()
                .any(|path| path.starts_with(&format!("{folder}/")))
        })
        .cloned()
        .collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.matches('/').count()));
    let words = format!(
        "GitPerseus removes {} the step created",
        files(created.len())
    );
    let work = Arc::new(move |repo: &Repo| remove_paths(repo, &created, &folders));
    Ok(Some(Action {
        run: ActionRun::InProcess { words, work },
        check,
        guard,
        late: Some(late),
    }))
}

/// The in-process work of [`remove_created`]: every path is checked first, so a path in
/// the way stops it before anything is removed.
fn remove_paths(
    repo: &Repo,
    paths: &[String],
    folders: &[String],
) -> std::result::Result<String, WorkFailed> {
    for path in paths {
        writable(repo, path, false).map_err(WorkFailed::unchanged)?;
    }
    for path in paths {
        let full = repo.workdir().join(path);
        match std::fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_dir() => {
                return Err(CoreError::new(
                    ErrorKind::Io,
                    format!("{path:?} is a folder now; GitPerseus does not remove it."),
                )
                .into());
            }
            Ok(_) => std::fs::remove_file(&full)
                .map_err(|e| io_error(format!("Could not remove {path:?}."), e))?,
            Err(_) => {}
        }
    }
    for folder in folders {
        // Never a folder outside the working tree, whatever the record says.
        if repo.check_relative(folder).is_err() {
            continue;
        }
        let full = repo.workdir().join(folder);
        // Only a real folder, and only when empty.
        if std::fs::symlink_metadata(&full).is_ok_and(|meta| meta.is_dir()) {
            let _ = std::fs::remove_dir(&full);
        }
    }
    Ok(paths.join("\n"))
}

// ---------------------------------------------------------------------------------------
// Copy sets

/// What saving a copy set gave.
enum Content {
    /// Every path, saved.
    Saved(Vec<Saved>),
    /// Over the limit: the bytes counted.
    TooLarge(u64),
    /// More files than the file limit: the files counted.
    TooManyFiles(u32),
}

/// How many of `found` are files or links to copy.
fn file_count(found: &[Found]) -> u32 {
    let files = found.iter().filter(|(_, meta)| meta.is_some()).count();
    u32::try_from(files).unwrap_or(u32::MAX)
}

/// A path of a copy set as found on disk: a file or link (its metadata), or absent.
type Found = (String, Option<std::fs::Metadata>);

/// The bytes the files and links among `paths` hold (a link: its text), and each path
/// found (a folder holding only empty folders: as absent); other folders and paths beyond
/// a link or file are left out.
fn sizes(workdir: &Path, paths: &[String]) -> (u64, Vec<Found>) {
    let mut total = 0u64;
    let mut found = Vec::new();
    for path in paths {
        match tree_entry_at(workdir, path) {
            Ok(TreeEntry::Found(meta)) if meta.is_file() || meta.file_type().is_symlink() => {
                total += meta.len();
                found.push((path.clone(), Some(meta)));
            }
            Ok(TreeEntry::Missing) => found.push((path.clone(), None)),
            // A folder holding nothing but empty folders where a tracked file was: saved
            // as absent, so the undo removes the file the step writes there.
            Ok(TreeEntry::Found(meta)) if meta.is_dir() && !holds_an_entry(&workdir.join(path)) => {
                found.push((path.clone(), None))
            }
            // Folders (submodules) are not copied; a path beyond a link or a file is
            // refused by the write itself.
            _ => {}
        }
    }
    (total, found)
}

/// Saves the raw bytes of `paths` as blobs, unless they are more files than `file_limit`
/// or come to more bytes than `limit`.
fn save_content(
    repo: &Repo,
    gix: &gix::Repository,
    paths: &[String],
    (limit, file_limit): (u64, u32),
) -> Result<Content> {
    let (total, found) = sizes(repo.workdir(), paths);
    let files = file_count(&found);
    if files > file_limit {
        return Ok(Content::TooManyFiles(files));
    }
    if total > limit {
        return Ok(Content::TooLarge(total));
    }
    let mut read = 0u64;
    let mut saved = Vec::with_capacity(found.len());
    for (path, meta) in found {
        let Some(meta) = meta else {
            saved.push(Saved {
                path,
                was: PathState::Absent,
            });
            continue;
        };
        let full = repo.workdir().join(&path);
        let keep_failed = |e: &dyn std::fmt::Display| {
            io_error(format!("Could not keep a copy of {path:?} for undo."), e)
        };
        let (bytes, kind) =
            read_raw(&full, &meta, Some(limit - read)).map_err(|e| keep_failed(&e))?;
        read += bytes.len() as u64;
        if read > limit {
            return Ok(Content::TooLarge(read));
        }
        let id = gix
            .write_blob(&bytes)
            .map_err(|e| keep_failed(&e))?
            .detach();
        saved.push(Saved {
            path,
            was: PathState::Present { kind, id },
        });
    }
    Ok(Content::Saved(saved))
}

/// The folders missing above each path saved as absent, shallowest first.
fn new_folders(workdir: &Path, saved: &[Saved]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in saved.iter().filter(|s| s.was == PathState::Absent) {
        let names: Vec<&str> = s.path.split('/').collect();
        let mut missing = false;
        for end in 1..names.len() {
            let folder = names[..end].join("/");
            missing = missing || std::fs::symlink_metadata(workdir.join(&folder)).is_err();
            if missing && !out.contains(&folder) {
                out.push(folder);
            }
        }
    }
    out
}

/// Every file and link under the folder `rel`, never entering a link or a `.git`.
fn files_under(workdir: &Path, rel: &str, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(workdir.join(rel)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        let path = format!("{rel}/{name}");
        match entry.file_type() {
            Ok(t) if t.is_dir() => files_under(workdir, &path, out),
            Ok(_) => out.push(path),
            Err(_) => {}
        }
    }
}

/// Every file and link under the folder `rel` that Git's clean can remove, and the tracked
/// ones: a file Git ignores is left out and a folder Git ignores is not entered, judged
/// in-process by `excludes` (Git's rules: every `.gitignore` on the way,
/// `.git/info/exclude`, `core.excludesFile`). Never enters a link or a `.git`. A path
/// whose rules cannot be read counts as not ignored, so more is copied, never less.
fn files_git_clean_reaches(
    workdir: &Path,
    rel: &str,
    excludes: &mut gix::AttributeStack<'_>,
    tracked: &dyn Fn(&str) -> bool,
    out: &mut Vec<String>,
) {
    let Ok(entries) = std::fs::read_dir(workdir.join(rel)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        let path = format!("{rel}/{name}");
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let mode = kind.is_dir().then_some(gix::index::entry::Mode::DIR);
        let ignored = excludes
            .at_path(&path, mode)
            .is_ok_and(|platform| platform.is_excluded());
        if kind.is_dir() {
            if !ignored {
                files_git_clean_reaches(workdir, &path, excludes, tracked, out);
            }
        } else if !ignored || tracked(&path) {
            out.push(path);
        }
    }
}

/// What a discard of `paths` can destroy: each named path (a tracked path absent on disk
/// too, saved as absent), and every file under a named folder that Git's clean can remove
/// (its ignored files and folders are not read: the clean keeps them), with the tracked
/// files there. Submodules are skipped.
fn discard_copy_set(repo: &Repo, gix: &gix::Repository, paths: &[String]) -> Result<Vec<String>> {
    let mut index: Option<Option<gix::index::File>> = None;
    let mut excludes: Option<Option<gix::AttributeStack<'_>>> = None;
    let mut out = Vec::new();
    for path in paths {
        let name = path.strip_suffix('/').unwrap_or(path);
        if repo.check_relative(name).is_err() {
            continue;
        }
        let found = tree_entry_at(repo.workdir(), name);
        if matches!(found, Ok(TreeEntry::Found(_) | TreeEntry::Missing)) && index.is_none() {
            index = Some(read_index(&gix.index_path(), gix.object_hash())?);
        }
        let held = index.as_ref().and_then(Option::as_ref);
        let entry_mode = |name: &str| {
            held.and_then(|i| i.entry_by_path(name.as_bytes().as_bstr()))
                .map(|e| e.mode)
        };
        match found {
            Ok(TreeEntry::Found(meta)) if meta.is_dir() => {
                if entry_mode(name) == Some(gix::index::entry::Mode::COMMIT) {
                    continue;
                }
                let stack = excludes.get_or_insert_with(|| {
                    let empty = gix::index::State::new(gix.object_hash());
                    let state: &gix::index::State = match held {
                        Some(file) => file,
                        None => &empty,
                    };
                    gix.excludes(
                        state,
                        None,
                        gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
                    )
                    .ok()
                });
                match stack {
                    Some(stack) => {
                        let tracked = |path: &str| entry_mode(path).is_some();
                        files_git_clean_reaches(repo.workdir(), name, stack, &tracked, &mut out);
                    }
                    // No ignore rules to judge by: every file, as Git's clean -x would.
                    None => files_under(repo.workdir(), name, &mut out),
                }
            }
            Ok(TreeEntry::Found(_)) => out.push(name.to_owned()),
            Ok(TreeEntry::Missing) => {
                if entry_mode(name).is_some() {
                    out.push(name.to_owned());
                }
            }
            Ok(TreeEntry::Blocked) | Err(_) => {}
        }
    }
    let mut seen = HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    Ok(out)
}

/// Tests: the copy set of a discard of `paths`.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn discard_copy_set_of(repo: &Repo, paths: &[String]) -> Result<Vec<String>> {
    let gix = repo.gix_for_read()?;
    discard_copy_set(repo, &gix, paths)
}

/// The commit whose full id `oid` is, if it is one (a reset names its target by id).
fn target_commit(gix: &gix::Repository, oid: &str) -> Option<ObjectId> {
    let id = ObjectId::from_hex(oid.as_bytes()).ok()?;
    gix.find_commit(id).ok().map(|commit| commit.id)
}

/// Whether the write a confirmation was promised undo for is this one: a discard of a
/// subset of the paths asked about, or a hard reset to the commit asked about.
pub(crate) fn promise_covers(promised: &CoverRequest, spec: &StepSpec) -> bool {
    match (promised, spec.kind, &spec.args) {
        (CoverRequest::Discard { paths: asked }, StepKind::Discard, StepArgs::Paths(paths)) => {
            paths.iter().all(|path| asked.contains(path))
        }
        (CoverRequest::ResetHard { oid: asked }, StepKind::ResetHard, StepArgs::Reset { oid }) => {
            asked == oid
        }
        _ => false,
    }
}

/// An I/O error for a failed listing of what changed, with `message` as its sentence.
fn list_failed(message: &str, e: &dyn std::fmt::Display) -> CoreError {
    io_error(message.into(), e)
}

/// The hard-reset copy set: every path the status lists as staged or unstaged
/// (tracked changes, staged new files, deletions), plus, for each blob path `P` of the
/// target commit's tree that is not in the current index, `P` itself if a file or
/// symbolic link is there (if a folder is there, every file under it), and each proper
/// prefix of any `P` that is a file or symbolic link not in the index. Sorted.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn hard_reset_copy_set(repo: &Repo, target: ObjectId) -> Result<Vec<String>> {
    hard_reset_copy_set_from(repo, target, changes(repo)?.tracked)
}

/// The paths a hard reset to `target` overwrites that a stash with untracked files does
/// not save, which are ignored by Git: the untracked part of the hard-reset copy set (files
/// and links not in the index where `target` has a file, or where `target` needs a folder),
/// less what the status lists as untracked (`untracked`), which the stash takes. A path under
/// a folder the status lists as untracked as a whole (an entry ending in `/`) may still be
/// ignored, which the stash leaves: each such path is asked of the ignore rules, and kept
/// when it, or a folder above it, is ignored. At most `limit` paths are asked; past that the
/// answer is incomplete (`more`). Sorted.
pub(crate) fn ignored_in_the_way(
    repo: &Repo,
    target: ObjectId,
    untracked: &[String],
    limit: usize,
) -> Result<InTheWay> {
    let set = hard_reset_copy_set_from(repo, target, BTreeSet::new())?;
    let gix = repo.gix_for_read()?;
    let mut excludes: Option<Option<gix::AttributeStack<'_>>> = None;
    let mut asked = 0usize;
    let mut out = InTheWay::default();
    let untracked: HashSet<&str> = untracked.iter().map(String::as_str).collect();
    // A folder the status lists as untracked as a whole, `a/b/`, holding `path`.
    let in_untracked_folder = |path: &str| {
        path.match_indices('/')
            .any(|(at, _)| untracked.contains(&path[..=at]))
    };
    for path in set {
        if untracked.contains(path.as_str()) {
            continue;
        }
        if !in_untracked_folder(&path) {
            out.paths.push(path);
            continue;
        }
        if asked == limit {
            out.more = true;
            break;
        }
        asked += 1;
        let stack = excludes.get_or_insert_with(|| {
            let index = gix.index_or_empty().ok()?;
            gix.excludes(
                &index,
                None,
                gix::worktree::stack::state::ignore::Source::WorktreeThenIdMappingIfNotSkipped,
            )
            .ok()
        });
        let Some(stack) = stack.as_mut() else {
            // No ignore rules to judge by: kept, as if ignored, so it is never missed.
            out.paths.push(path);
            continue;
        };
        // The path, or a folder above it: Git leaves what is under an ignored folder too.
        let mut ignored = stack
            .at_path(&path, Some(gix::index::entry::Mode::FILE))
            .is_ok_and(|platform| platform.is_excluded());
        let mut at = 0;
        while !ignored && let Some(slash) = path[at..].find('/') {
            let folder = &path[..at + slash];
            at += slash + 1;
            ignored = stack
                .at_path(folder, Some(gix::index::entry::Mode::DIR))
                .is_ok_and(|platform| platform.is_excluded());
        }
        if ignored {
            out.paths.push(path);
        }
    }
    Ok(out)
}

/// What [`ignored_in_the_way`] found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct InTheWay {
    /// The ignored paths a hard reset overwrites, sorted.
    pub(crate) paths: Vec<String>,
    /// More paths were left to ask the ignore rules about than the limit: `paths` may miss
    /// some.
    pub(crate) more: bool,
}

/// Whether a step could keep a copy of `paths` (at most `limit` bytes and `file_limit`
/// files, every one readable), as [`cover`] answers it for a hard reset.
pub(crate) fn copy_fits(repo: &Repo, paths: &[String], limit: u64, file_limit: u32) -> bool {
    let (bytes, found) = sizes(repo.workdir(), paths);
    file_count(&found) <= file_limit
        && bytes <= limit
        && found.iter().all(|(path, meta)| match meta {
            None => true,
            Some(meta) if meta.file_type().is_symlink() => {
                std::fs::read_link(repo.workdir().join(path)).is_ok()
            }
            Some(_) => std::fs::File::open(repo.workdir().join(path)).is_ok(),
        })
}

/// [`hard_reset_copy_set`], given the tracked paths the status lists.
fn hard_reset_copy_set_from(
    repo: &Repo,
    target: ObjectId,
    mut set: BTreeSet<String>,
) -> Result<Vec<String>> {
    const FAILED: &str = "Could not list what a hard reset would overwrite.";

    let gix = repo.gix_for_read()?;
    let index = gix.index_or_empty().map_err(|e| list_failed(FAILED, &e))?;
    let tracked = |path: &str| index.entry_by_path(BStr::new(path)).is_some();
    let tree = gix
        .find_commit(target)
        .map_err(|e| list_failed(FAILED, &e))?
        .tree()
        .map_err(|e| list_failed(FAILED, &e))?;
    let entries = tree
        .traverse()
        .breadthfirst
        .files()
        .map_err(|e| list_failed(FAILED, &e))?;
    let workdir = repo.workdir();
    let mut prefixes = HashSet::new();
    for entry in entries {
        if !entry.mode.is_blob_or_symlink() {
            continue;
        }
        let Ok(path) = entry.filepath.to_str() else {
            continue;
        };
        // A name the system cannot hold as a path (committed elsewhere): the copy set
        // cannot be known, so the step is refused rather than promised.
        if !platform::listed_path_allowed(path) {
            return Err(list_failed(
                FAILED,
                &format!("{path:?} cannot be a path on this system."),
            ));
        }
        let mut at = 0;
        while let Some(slash) = path[at..].find('/') {
            let prefix = &path[..at + slash];
            at += slash + 1;
            if !prefixes.insert(prefix.to_owned()) {
                continue;
            }
            let is_file =
                std::fs::symlink_metadata(workdir.join(prefix)).is_ok_and(|meta| !meta.is_dir());
            if is_file && !tracked(prefix) {
                set.insert(prefix.to_owned());
            }
        }
        if tracked(path) {
            continue;
        }
        match tree_entry_at(workdir, path) {
            Ok(TreeEntry::Found(meta)) if meta.is_dir() => {
                let mut under = Vec::new();
                files_under(workdir, path, &mut under);
                set.extend(under);
            }
            Ok(TreeEntry::Found(_)) => {
                set.insert(path.to_owned());
            }
            _ => {}
        }
    }
    Ok(set.into_iter().collect())
}

/// What [`changes`] reads and what [`record_before`] copies, counted per repository (by
/// its git directory, canonical): for tests of how much a write costs.
#[cfg(any(test, feature = "test-support"))]
static COUNTS: std::sync::Mutex<Vec<(&str, PathBuf, usize)>> = std::sync::Mutex::new(Vec::new());

/// Counts one `what` (`"changes"`, `"copies"`) for the repository at `git_dir`. Only in
/// test builds: the app counts nothing.
#[cfg(not(any(test, feature = "test-support")))]
fn count(_what: &'static str, _git_dir: &Path) {}

/// Counts one `what` (`"changes"`, `"copies"`) for the repository at `git_dir`.
#[cfg(any(test, feature = "test-support"))]
fn count(what: &'static str, git_dir: &Path) {
    let key = git_dir
        .canonicalize()
        .unwrap_or_else(|_| git_dir.to_path_buf());
    let mut counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    match counts
        .iter_mut()
        .find(|(w, dir, _)| *w == what && *dir == key)
    {
        Some((_, _, n)) => *n += 1,
        None => counts.push((what, key, 1)),
    }
}

/// Tests: how many times, in this process, the changes of the repository whose git
/// directory is `git_dir` were read for steps (their copy sets and checks).
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn changes_reads(git_dir: &Path) -> usize {
    counted("changes", git_dir)
}

/// Tests: how many times, in this process, a step's record copied files of the
/// repository whose git directory is `git_dir` (one per step that copied).
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn content_copies(git_dir: &Path) -> usize {
    counted("copies", git_dir)
}

/// How many `what` were counted for the repository at `git_dir`.
#[cfg(any(test, feature = "test-support"))]
fn counted(what: &str, git_dir: &Path) -> usize {
    let key = git_dir
        .canonicalize()
        .unwrap_or_else(|_| git_dir.to_path_buf());
    COUNTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(w, dir, _)| *w == what && *dir == key)
        .map_or(0, |(_, _, n)| *n)
}

/// What has changed in the working tree and the index, for a copy set.
struct Changes {
    /// Tracked paths with a staged or unstaged change or a conflict, with the old path of
    /// a rename.
    tracked: BTreeSet<String>,
    /// Untracked files and folders (ending in `/`), as the status lists them.
    untracked: Vec<String>,
}

/// The changes, read in-process and never through a Git process. A repository that
/// configures a filter driver (whose program must not run inside GitPerseus) is read by
/// [`changes_by_times`] instead, which lists more than changed, never less.
fn changes(repo: &Repo) -> Result<Changes> {
    count("changes", repo.git_dir());
    let Some(status) = in_process_status(repo)? else {
        return changes_by_times(repo);
    };
    let mut changes = Changes {
        tracked: status.conflicted.iter().cloned().collect(),
        untracked: Vec::new(),
    };
    for change in status.staged.iter().chain(&status.unstaged) {
        if change.kind == ChangeKind::Untracked {
            changes.untracked.push(change.path.clone());
            continue;
        }
        changes.tracked.insert(change.path.clone());
        if let Some(old) = &change.old_path {
            changes.tracked.insert(old.clone());
        }
    }
    Ok(changes)
}

/// The tracked changes without comparing any content: an index entry differs from HEAD,
/// is conflicted, or its file's kind, size, executable bit or modification time differs
/// from what the index recorded (or is too recent to tell); a HEAD path the index lacks.
/// Untracked files are not listed.
fn changes_by_times(repo: &Repo) -> Result<Changes> {
    const FAILED: &str = "Could not read what changed.";
    let gix = repo.gix_for_read()?;
    let index_path = gix.index_path();
    let index = read_index(&index_path, gix.object_hash())?;
    let file_mode = gix
        .config_snapshot()
        .boolean("core.fileMode")
        .unwrap_or(true);
    // Only where Git may check link entries out as files (never on Unix, which reads
    // nothing here): whether it does in this repository, unset counting as yes.
    let links_as_files = platform::LINKS_MAY_BE_FILES
        && !platform::links_checked_out(gix.config_snapshot().boolean("core.symlinks"));
    let index_secs = std::fs::metadata(&index_path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(u64::MAX, |since| since.as_secs());
    let mut head: HashMap<String, (ObjectId, u32)> = HashMap::new();
    if let Ok(id) = gix.head_id() {
        let tree = id
            .object()
            .and_then(|object| object.peel_to_tree())
            .map_err(|e| list_failed(FAILED, &e))?;
        for entry in tree
            .traverse()
            .breadthfirst
            .files()
            .map_err(|e| list_failed(FAILED, &e))?
        {
            if let Ok(path) = entry.filepath.to_str() {
                head.insert(path.to_owned(), (entry.oid, u32::from(entry.mode.value())));
            }
        }
    }
    let mut tracked = BTreeSet::new();
    if let Some(index) = &index {
        for entry in index.entries() {
            let Ok(path) = entry.path(index).to_str() else {
                continue;
            };
            if entry.stage() != gix::index::entry::Stage::Unconflicted {
                tracked.insert(path.to_owned());
                continue;
            }
            if head.remove(path) != Some((entry.id, entry.mode.bits())) {
                tracked.insert(path.to_owned());
            }
            if entry.mode != gix::index::entry::Mode::COMMIT
                && differs_by_times(
                    repo.workdir(),
                    path,
                    entry,
                    index_secs,
                    file_mode,
                    links_as_files,
                )
            {
                tracked.insert(path.to_owned());
            }
        }
    }
    // In HEAD, not in the index: a staged deletion.
    tracked.extend(head.into_keys());
    Ok(Changes {
        tracked,
        untracked: Vec::new(),
    })
}

/// Whether the file at `path` may differ from `entry`, judged by what `lstat` gives: any
/// stat field the index holds differs (kind, executable bit, size, mtime, ctime, inode,
/// owner, group, each truncated to 32 bits as Git writes it), or the file is not
/// older than the index. A nanosecond field of 0 in the index means its writer kept none,
/// so it is not compared. The executable bit is compared as the system's Git compares it
/// given `core.fileMode` (`file_mode`, see [`platform::compares_executable_bit`]). A path
/// the system cannot hold as a path ([`platform::listed_path_allowed`]) differs. Where Git
/// checks link entries out as plain files (`links_as_files`, Windows with `core.symlinks`
/// off), a link entry's plain file is of the entry's kind, as Git's stat check takes it.
/// Never misses a change Git's stat check would see.
fn differs_by_times(
    workdir: &Path,
    path: &str,
    entry: &gix::index::Entry,
    index_secs: u64,
    file_mode: bool,
    links_as_files: bool,
) -> bool {
    use gix::index::entry::Mode;
    if !platform::listed_path_allowed(path) {
        return true;
    }
    let Ok(meta) = std::fs::symlink_metadata(workdir.join(path)) else {
        return true;
    };
    let link = entry.mode == Mode::SYMLINK;
    // Git checks such an entry out as a plain file; its stat fields below still tell
    // whether it was written since (a new file has new times).
    let link_as_file = link && links_as_files && meta.is_file();
    if !link_as_file && (link != meta.file_type().is_symlink() || (!link && !meta.is_file())) {
        return true;
    }
    if !link
        && platform::compares_executable_bit(file_mode)
        && (entry.mode == Mode::FILE_EXECUTABLE)
            != platform::working_file_executable(&workdir.join(path))
    {
        return true;
    }
    let stat = &entry.stat;
    let time_differs = |time: &gix::index::entry::stat::Time, (secs, nsecs): (i64, i64)| {
        time.secs != secs as u32 || (time.nsecs != 0 && time.nsecs != nsecs as u32)
    };
    // A field the system records none of (`None`) is not compared: Git records none either.
    let fields = platform::stat_fields(&meta);
    fields.size as u32 != stat.size
        || time_differs(&stat.mtime, fields.mtime)
        || time_differs(&stat.ctime, fields.ctime)
        || fields.ino.is_some_and(|ino| ino as u32 != stat.ino)
        // The device is not compared: Git compares it only when built with USE_STDEV, and a
        // remount would mark every entry changed.
        || fields.uid.is_some_and(|uid| uid != stat.uid)
        || fields.gid.is_some_and(|gid| gid != stat.gid)
        // Written in the same second as the index, or later: Git cannot tell either.
        || u64::try_from(fields.mtime.0).map_or(true, |secs| secs >= index_secs)
}

/// Whether a tracked file has a staged or unstaged change, or a conflict.
fn uncommitted(repo: &Repo) -> Result<bool> {
    Ok(!changes(repo)?.tracked.is_empty())
}

/// The paths an apply or pop of stash `oid` changed: the changes after (tracked, and
/// untracked files), and [`stash_paths`]. Sorted.
fn stash_changed_paths(repo: &Repo, gix: &gix::Repository, oid: &str) -> Result<Vec<String>> {
    let changes = changes(repo)?;
    let mut set = changes.tracked;
    for path in changes.untracked {
        match path.strip_suffix('/') {
            Some(folder) => {
                let mut under = Vec::new();
                files_under(repo.workdir(), folder, &mut under);
                set.extend(under);
            }
            None => {
                set.insert(path);
            }
        }
    }
    set.extend(stash_paths(gix, oid)?);
    Ok(set.into_iter().collect())
}

/// The paths stash `oid` holds a change for: its changes against its first parent, and
/// its untracked files. Empty when `oid` is not a commit.
fn stash_paths(gix: &gix::Repository, oid: &str) -> Result<BTreeSet<String>> {
    const FAILED: &str = "Could not read what the stash changed.";
    let mut set = BTreeSet::new();
    let Some(stash) = ObjectId::from_hex(oid.as_bytes())
        .ok()
        .and_then(|id| gix.find_commit(id).ok())
    else {
        return Ok(set);
    };
    let files_of = |commit: ObjectId| -> Result<HashMap<String, (ObjectId, u16)>> {
        let tree = gix
            .find_commit(commit)
            .map_err(|e| list_failed(FAILED, &e))?
            .tree()
            .map_err(|e| list_failed(FAILED, &e))?;
        Ok(tree
            .traverse()
            .breadthfirst
            .files()
            .map_err(|e| list_failed(FAILED, &e))?
            .into_iter()
            .filter(|e| e.mode.is_blob_or_symlink())
            .filter_map(|e| {
                let path = e.filepath.to_str().ok()?.to_owned();
                Some((path, (e.oid, e.mode.value())))
            })
            .collect())
    };
    let parents: Vec<ObjectId> = stash.parent_ids().map(|id| id.detach()).collect();
    let stashed = files_of(stash.id)?;
    if let Some(first) = parents.first() {
        let base = files_of(*first)?;
        for (path, entry) in &stashed {
            if base.get(path) != Some(entry) {
                set.insert(path.clone());
            }
        }
        set.extend(
            base.keys()
                .filter(|path| !stashed.contains_key(*path))
                .cloned(),
        );
    }
    if let Some(untracked) = parents.get(2) {
        set.extend(files_of(*untracked)?.into_keys());
    }
    Ok(set)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::oplog::OpLog;
    use crate::steps::engine::PlanCtx;
    use crate::write::{EnvSource, GitRunner, RepoWriter, ResetMode};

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

    fn write(dir: &Path, rel: &str, bytes: &[u8]) {
        let file = dir.join(rel);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    /// A repository in `root` on `main`, and a writer on it.
    fn repo_and_writer(root: &tempfile::TempDir) -> (PathBuf, RepoWriter) {
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "commit.gpgsign", "false"]);
        let env = crate::test_env::git_env(&dir);
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        let writer = RepoWriter::new(Repo::open_isolated(&dir).unwrap(), Arc::new(runner), 1);
        (dir, writer)
    }

    /// Runs `f` with the plan context of step `number`.
    fn with_ctx<T>(writer: &RepoWriter, number: u32, f: impl FnOnce(&PlanCtx<'_>) -> T) -> T {
        let timeline = writer.steps.timeline();
        let step = timeline.get(number).expect("the step is kept");
        let ctx = PlanCtx {
            repo: writer.repo(),
            git: &writer.git_status(),
            spec: &step.spec,
            title: &step.title,
            before: &step.before,
            after: &step.after,
        };
        f(&ctx)
    }

    /// `target` holds `files`; the next commit no longer tracks them.
    fn untracked_since(dir: &Path, files: &[(&str, &[u8])]) -> String {
        write(dir, "base.txt", b"base\n");
        for (rel, bytes) in files {
            write(dir, rel, bytes);
        }
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", "target"]);
        let target = git(dir, &["rev-parse", "HEAD"]);
        let names: Vec<&str> = files.iter().map(|(rel, _)| *rel).collect();
        let mut args = vec!["rm", "-q", "-r"];
        args.extend(names);
        git(dir, &args);
        git(dir, &["commit", "-q", "-m", "untrack"]);
        target
    }

    #[tokio::test]
    async fn a_path_the_step_left_as_a_folder_passes_the_check() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        let target = untracked_since(&dir, &[("p/q", b"in the target\n")]);
        write(&dir, "p", b"an untracked file\n");
        writer.reset(&target, ResetMode::Hard).await.unwrap();
        assert!(dir.join("p").is_dir());

        let (check, guard) = with_ctx(&writer, 1, |ctx| paths_as_left(ctx, &["p".into()]));
        assert!(check(writer.repo()).is_ok());
        assert!(guard(writer.repo()).unwrap()(writer.repo()).is_ok());

        // Not as the step left it: a file where the folder was.
        std::fs::remove_dir_all(dir.join("p")).unwrap();
        write(&dir, "p", b"written later\n");
        assert!(matches!(
            check(writer.repo()),
            Err(Refusal::Moved(m)) if m == "These files changed after this step: p."
        ));
    }

    #[tokio::test]
    async fn a_path_the_step_left_beneath_a_file_passes_the_check() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        let target = untracked_since(&dir, &[("d", b"a file in the target\n")]);
        write(&dir, "d/x.txt", b"in an untracked folder\n");
        writer.reset(&target, ResetMode::Hard).await.unwrap();
        assert!(dir.join("d").is_file());

        let (check, _) = with_ctx(&writer, 1, |ctx| paths_as_left(ctx, &["d/x.txt".into()]));
        assert!(check(writer.repo()).is_ok());

        // A link where the file was is always in the way.
        std::fs::remove_file(dir.join("d")).unwrap();
        let made = platform::make_symlink(b"base.txt", &dir.join("d"));
        // Windows makes a link only with Developer Mode or administrator rights; without,
        // nothing to test.
        #[cfg(windows)]
        if made.is_err() {
            return;
        }
        made.unwrap();
        assert!(matches!(
            check(writer.repo()),
            Err(Refusal::Moved(m)) if m.starts_with("Files Git does not track are where")
        ));
    }

    /// Step 1 discards `a.txt` (changed to `mine`) and `d.txt` (deleted), both tracked:
    /// its undo writes `a.txt` back, removes `d.txt` and puts the staging area back.
    async fn discarded(root: &tempfile::TempDir) -> (PathBuf, RepoWriter) {
        let (dir, writer) = repo_and_writer(root);
        write(&dir, "a.txt", b"a\n");
        write(&dir, "d.txt", b"d\n");
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "base"]);
        write(&dir, "a.txt", b"mine\n");
        std::fs::remove_file(dir.join("d.txt")).unwrap();
        writer
            .discard(&["a.txt".into(), "d.txt".into()])
            .await
            .unwrap();
        (dir, writer)
    }

    /// The planned actions of step `number`'s undo.
    fn planned(writer: &RepoWriter, number: u32) -> Planned {
        let kind = writer.steps.timeline().get(number).unwrap().kind;
        let plan = crate::steps::engine::planner(kind).expect("a planner");
        let Ok(planned) = with_ctx(writer, number, plan) else {
            panic!("the undo plans");
        };
        planned
    }

    /// Leaves step `number` partly undone with `rest` left to do (`rest[0]` the action
    /// that failed), as an undo leaves it when it stops; `stuck`: no guard could capture
    /// its check, so every check left refuses.
    fn stopped(
        writer: &RepoWriter,
        number: u32,
        lines: Vec<UndoLine>,
        rest: Vec<Action>,
        stuck: bool,
    ) {
        let unread = || CoreError::new(ErrorKind::Io, "Could not look at the files.");
        let rest: Vec<Arc<Action>> = rest
            .into_iter()
            .map(|action| match stuck {
                true => Arc::new(Action {
                    check: Box::new(move |_: &Repo| Err(Refusal::Failed(unread()))),
                    ..action
                }),
                false => Arc::new(action),
            })
            .collect();
        let uncaptured = match stuck {
            true => (0..rest.len()).collect(),
            false => Vec::new(),
        };
        let mut timeline = writer.steps.timeline();
        let step = timeline.get_mut(number).unwrap();
        step.undo = crate::steps::UndoState::PartlyUndone;
        step.remaining = Some(Arc::new(crate::steps::engine::Remaining {
            lines,
            actions: Arc::new(rest),
            uncaptured,
            commit_message: None,
        }));
    }

    /// Leaves step 1 stuck at planned action `at`: the actions before it ran.
    fn stuck_at(writer: &RepoWriter, at: usize) {
        let planned = planned(writer, 1);
        assert_eq!(planned.actions.len(), 3, "content, created, staging");
        let rest = planned.actions.into_iter().skip(at).collect();
        stopped(writer, 1, planned.lines, rest, true);
    }

    /// The finish of step 1 is refused, as stuck (the step can be dropped), with a
    /// sentence that starts with `cause`; the press is refused the same way.
    async fn finish_refuses(writer: &RepoWriter, cause: &str) {
        let plan = writer.undo_plan().await.unwrap();
        let refusal = plan.refusal.expect("the finish is refused");
        assert!(refusal.starts_with(cause), "{refusal}");
        assert!(plan.droppable);
        assert_eq!(writer.undo_run(1).await.unwrap_err().message, refusal);
    }

    /// C1: a stuck finish never takes the files as they are then as its baseline: a tracked
    /// file edited after the stop is refused, and nothing changes.
    #[tokio::test]
    async fn a_stuck_finish_refuses_a_tracked_file_edited_after_the_stop() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        stuck_at(&writer, 0);
        write(&dir, "a.txt", b"edited\n");
        let index = std::fs::read(dir.join(".git/index")).unwrap();

        finish_refuses(&writer, "These files changed after this step: a.txt.").await;
        // a.txt's saved content and the saved staging area are not back: a drop would
        // give both up.
        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(plan.gives_up, ["a.txt"]);
        assert!(plan.gives_up_staging);
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"edited\n");
        assert_eq!(std::fs::read(dir.join("d.txt")).unwrap(), b"d\n");
        assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), index);
    }

    /// C1: a file the step created, edited after the undo stopped while removing it, is
    /// refused and kept.
    #[tokio::test]
    async fn a_stuck_finish_refuses_a_created_file_edited_after_the_stop() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        write(&dir, "a.txt", b"mine\n");
        stuck_at(&writer, 1);
        write(&dir, "d.txt", b"edited\n");
        let index = std::fs::read(dir.join(".git/index")).unwrap();

        finish_refuses(&writer, "These files changed after this step: d.txt.").await;
        // a.txt was written back already: a drop gives up nothing saved.
        assert!(writer.undo_plan().await.unwrap().gives_up.is_empty());
        assert_eq!(std::fs::read(dir.join("d.txt")).unwrap(), b"edited\n");
        assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), index);
    }

    /// C1: staging changed after the stop is refused, and the stage made since stays.
    #[tokio::test]
    async fn a_stuck_finish_refuses_staging_changed_after_the_stop() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        stuck_at(&writer, 0);
        write(&dir, "x.txt", b"x\n");
        git(&dir, &["add", "x.txt"]);

        finish_refuses(&writer, STAGING_CHANGED).await;
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]), "x.txt");
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"a\n");
        assert_eq!(std::fs::read(dir.join("d.txt")).unwrap(), b"d\n");
    }

    /// C1: with nothing changed since the stop (a.txt already written back), the stuck
    /// finish goes ahead and the undo completes.
    #[tokio::test]
    async fn a_stuck_finish_with_nothing_changed_since_the_stop_finishes() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        write(&dir, "a.txt", b"mine\n");
        stuck_at(&writer, 0);

        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(plan.refusal, None);
        writer.undo_run(1).await.unwrap();
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"mine\n");
        assert!(!dir.join("d.txt").exists());
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            crate::steps::UndoState::Undone
        );
    }

    /// Step 1 is a hard reset from `B` (a.txt `a-B`, d.txt `d-B`) to `T` (`a-T`, `d-T`),
    /// with `a.txt` changed to `mine` and staged and `d.txt` deleted, so the reset created
    /// d.txt. Its undo's own `reset --keep` back to `B` has run, and it stopped at the
    /// next action with no guard able to capture. Returns `B`.
    async fn hard_reset_stuck_after_its_reset(dir: &Path, writer: &RepoWriter) -> String {
        write(dir, "a.txt", b"a-B\n");
        write(dir, "d.txt", b"d-B\n");
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", "B"]);
        write(dir, "a.txt", b"a-T\n");
        write(dir, "d.txt", b"d-T\n");
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", "T"]);
        let target = git(dir, &["rev-parse", "HEAD"]);
        git(dir, &["reset", "-q", "--hard", "HEAD~1"]);
        let back = git(dir, &["rev-parse", "HEAD"]);
        write(dir, "a.txt", b"mine\n");
        git(dir, &["add", "a.txt"]);
        std::fs::remove_file(dir.join("d.txt")).unwrap();
        writer.reset(&target, ResetMode::Hard).await.unwrap();

        let planned = planned(writer, 1);
        let shown: Vec<String> = planned.actions.iter().map(Action::shown).collect();
        assert!(
            shown[0].starts_with("git reset --quiet --keep"),
            "{shown:?}"
        );
        assert!(
            shown
                .iter()
                .any(|a| a.contains("removes 1 file the step created")),
            "{shown:?}"
        );
        git(dir, &["reset", "-q", "--keep", &back]);
        let rest = planned.actions.into_iter().skip(1).collect();
        stopped(writer, 1, planned.lines, rest, true);
        back
    }

    /// N1: a stuck hard-reset finish accepts what the undo's own `reset --keep` left (a
    /// dirty file that differs between the commits, a file the reset created), and
    /// finishes.
    #[tokio::test]
    async fn a_stuck_hard_reset_finish_accepts_what_its_own_reset_left() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        hard_reset_stuck_after_its_reset(&dir, &writer).await;
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"a-B\n");
        assert_eq!(std::fs::read(dir.join("d.txt")).unwrap(), b"d-B\n");

        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(plan.refusal, None);
        writer.undo_run(1).await.unwrap();
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"mine\n");
        assert!(!dir.join("d.txt").exists());
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]), "a.txt");
    }

    /// N1: a real edit after the stop is still refused, and nothing changes.
    #[tokio::test]
    async fn a_stuck_hard_reset_finish_refuses_an_edit_made_after_the_stop() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        hard_reset_stuck_after_its_reset(&dir, &writer).await;
        write(&dir, "a.txt", b"edited\n");
        let index = std::fs::read(dir.join(".git/index")).unwrap();

        finish_refuses(&writer, "These files changed after this step: a.txt.").await;
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"edited\n");
        assert_eq!(std::fs::read(dir.join(".git/index")).unwrap(), index);
    }

    /// In a stuck hard-reset finish, a `git add` between the put-back's late
    /// check and its write is not overwritten: the work compares the entries again under
    /// `index.lock`.
    #[tokio::test]
    async fn a_stuck_hard_reset_finish_keeps_a_stage_made_after_its_check() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        hard_reset_stuck_after_its_reset(&dir, &writer).await;
        let put_back = planned(&writer, 1).actions.into_iter().nth(1).unwrap();
        assert_eq!(put_back.shown(), PUT_INDEX);
        let Some(late) = &put_back.late else {
            panic!("a late check");
        };
        assert!((late.check)(writer.repo(), true).is_ok());
        write(&dir, "x.txt", b"x\n");
        git(&dir, &["add", "x.txt"]);
        let staged = git(&dir, &["diff", "--cached", "--name-only"]);
        let ActionRun::InProcess { work, .. } = &put_back.run else {
            panic!("in-process");
        };
        let Err(failed) = work(writer.repo()) else {
            panic!("the put-back wrote over the stage made after its check");
        };
        assert!(!failed.changed);
        assert_eq!(failed.error.message, STAGING_CHANGED);
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]), staged);
        assert!(!dir.join(".git/index.lock").exists());
    }

    /// The undo store's files of step `number` (its index copies).
    fn copies_of(writer: &RepoWriter, number: u32) -> Vec<String> {
        let prefix = format!("{number}-");
        let mut names: Vec<String> = std::fs::read_dir(writer.steps.store.dir())
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| name.starts_with(&prefix))
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }

    /// A drop goes ahead when what it gives up is what its confirmation
    /// named.
    #[tokio::test]
    async fn a_drop_of_what_was_named_goes_ahead() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        stuck_at(&writer, 0);
        // A stage made since keeps the finish refused, so the step is droppable.
        write(&dir, "x.txt", b"x\n");
        git(&dir, &["add", "x.txt"]);
        let plan = writer.undo_plan().await.unwrap();
        assert!(plan.droppable);
        assert_eq!(plan.gives_up, ["a.txt"]);
        assert!(plan.gives_up_staging);

        writer.undo_drop(1, &plan.gives_up, true).await.unwrap();
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            crate::steps::UndoState::Cannot(CannotUndo::Dropped)
        );
        assert!(copies_of(&writer, 1).is_empty());
    }

    /// A path given up since the confirmation was shown refuses the drop;
    /// the step and its saved copies stay. Paths sent that are not the step's (even
    /// nonsense) are only compared.
    #[tokio::test]
    async fn a_drop_that_would_give_up_more_than_was_named_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        write(&dir, "a.txt", b"mine\n");
        stuck_at(&writer, 0);
        write(&dir, "x.txt", b"x\n");
        git(&dir, &["add", "x.txt"]);
        let plan = writer.undo_plan().await.unwrap();
        assert!(plan.droppable);
        assert!(plan.gives_up.is_empty());
        let copies = copies_of(&writer, 1);
        assert!(!copies.is_empty());

        // a.txt is edited outside the app while the confirmation is open.
        write(&dir, "a.txt", b"edited\n");
        let sent = [
            "../../etc/passwd".to_string(),
            "\u{0}\n\u{1b}[31m".to_string(),
        ];
        let err = writer.undo_drop(1, &sent, true).await.unwrap_err();
        assert_eq!(
            err.message,
            "This step changed while you were asked. Look again."
        );
        assert_eq!(
            writer.steps.timeline().get(1).unwrap().undo,
            crate::steps::UndoState::PartlyUndone
        );
        assert_eq!(copies_of(&writer, 1), copies);
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"edited\n");
        // The staging area not named, though it is given up: refused too.
        let err = writer
            .undo_drop(1, &["a.txt".into()], false)
            .await
            .unwrap_err();
        assert_eq!(
            err.message,
            "This step changed while you were asked. Look again."
        );
        // Named as it now is: dropped.
        writer.undo_drop(1, &["a.txt".into()], true).await.unwrap();
    }

    /// I1: a `git add` between a later put-back's check and its lock stops the undo
    /// half-way; the finish then refuses too, and the terminal's staging stays.
    #[tokio::test]
    async fn a_stage_made_before_a_later_put_back_takes_the_lock_survives_the_finish() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = discarded(&root).await;
        write(&dir, "a.txt", b"mine\n");
        write(&dir, "x.txt", b"x\n");
        let planned = planned(&writer, 1);
        let mut rest: Vec<Action> = planned.actions.into_iter().skip(1).collect();
        // The removal runs, then a terminal stages x.txt.
        let removal = rest.remove(0);
        let ActionRun::InProcess { words, work } = removal.run.clone() else {
            panic!("in-process");
        };
        let terminal = dir.clone();
        let work: crate::steps::engine::Work = Arc::new(move |repo: &Repo| {
            let done = work(repo);
            git(&terminal, &["add", "x.txt"]);
            done
        });
        rest.insert(
            0,
            Action {
                run: ActionRun::InProcess { words, work },
                ..removal
            },
        );
        stopped(&writer, 1, planned.lines, rest, false);

        let first = writer.undo_run(1).await.unwrap_err().message;
        assert!(first.starts_with("The undo stopped half-way"), "{first}");
        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(
            plan.refusal.as_deref(),
            Some(crate::platform::with_undo_keys(STAGING_CHANGED_SINCE_STOP).as_ref())
        );
        assert_eq!(
            writer.undo_run(1).await.unwrap_err().message,
            crate::platform::with_undo_keys(STAGING_CHANGED_SINCE_STOP).as_ref()
        );
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]), "x.txt");
    }

    /// A `git add` in a terminal between the check and the work taking `index.lock` is
    /// not overwritten: the work compares the entries again once it holds the lock.
    #[tokio::test]
    async fn putting_the_index_back_refuses_a_staging_area_changed_after_the_check() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        write(&dir, "a.txt", b"a\n");
        write(&dir, "b.txt", b"b\n");
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "base"]);
        write(&dir, "a.txt", b"a, changed\n");
        write(&dir, "b.txt", b"b, changed\n");
        writer.stage(&["a.txt".into()]).await.unwrap();

        let action = with_ctx(&writer, 1, put_index_back).ok().unwrap();
        assert!((action.check)(writer.repo()).is_ok());
        git(&dir, &["add", "b.txt"]);
        let ActionRun::InProcess { work, .. } = &action.run else {
            panic!("in-process");
        };
        let Err(failed) = work(writer.repo()) else {
            panic!("the work put the index back over the terminal's staging");
        };
        assert!(!failed.changed);
        assert_eq!(failed.error.message, STAGING_CHANGED);
        assert_eq!(
            git(&dir, &["diff", "--cached", "--name-only"]),
            "a.txt\nb.txt"
        );
        assert!(!dir.join(".git/index.lock").exists());
    }

    /// A file swapped for a link after it was looked at is not followed, and the
    /// read stops one byte past its bound.
    #[test]
    fn a_raw_read_follows_no_link_and_stops_past_its_bound() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        write(&dir, "f.txt", b"small\n");
        write(&dir, "elsewhere.txt", b"not this file\n");
        let meta = std::fs::symlink_metadata(dir.join("f.txt")).unwrap();
        std::fs::remove_file(dir.join("f.txt")).unwrap();
        let made = platform::make_symlink(b"elsewhere.txt", &dir.join("f.txt"));
        // Windows makes a link only with Developer Mode or administrator rights; without,
        // nothing to test.
        #[cfg(windows)]
        if made.is_err() {
            return;
        }
        made.unwrap();
        assert!(read_raw(&dir.join("f.txt"), &meta, None).is_err());

        write(&dir, "g.txt", b"small\n");
        let meta = std::fs::symlink_metadata(dir.join("g.txt")).unwrap();
        write(&dir, "g.txt", &[7u8; 4096]);
        let (bytes, _) = read_raw(&dir.join("g.txt"), &meta, Some(100)).unwrap();
        assert_eq!(bytes.len(), 101);
    }

    /// A new device number (a remount) alone does not mark an entry changed; Git
    /// compares it only when built with USE_STDEV.
    #[test]
    fn a_new_device_number_alone_is_not_a_change() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        write(&dir, "a.txt", b"a\n");
        git(&dir, &["add", "a.txt"]);
        let index = gix::index::File::at(
            dir.join(".git/index"),
            gix::hash::Kind::Sha1,
            true,
            Default::default(),
        )
        .unwrap();
        let mut entry = index.entries()[0].clone();
        assert!(!differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            true,
            false
        ));
        entry.stat.dev ^= 1;
        assert!(!differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            true,
            false
        ));
        // Windows records no inode number (`platform::stat_fields`), so Git compares none.
        #[cfg(unix)]
        {
            entry.stat.ino ^= 1;
            assert!(differs_by_times(
                &dir,
                "a.txt",
                &entry,
                u64::MAX,
                true,
                false
            ));
        }
    }

    /// The executable bit is compared on Unix whatever `core.fileMode` says, as before the
    /// setting was read (macOS's form; Windows compares it only when the setting is true).
    #[cfg(unix)]
    #[test]
    fn the_executable_bit_is_compared_on_unix_even_with_file_mode_off() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        write(&dir, "a.txt", b"a\n");
        git(&dir, &["add", "a.txt"]);
        let index = gix::index::File::at(
            dir.join(".git/index"),
            gix::hash::Kind::Sha1,
            true,
            Default::default(),
        )
        .unwrap();
        let mut entry = index.entries()[0].clone();
        assert!(!differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            false,
            false
        ));
        // The index says executable; the file on disk is not, and nothing else differs.
        entry.mode = gix::index::entry::Mode::FILE_EXECUTABLE;
        assert!(differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            true,
            false
        ));
        assert!(differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            false,
            false
        ));
    }

    /// Only where the system may refuse a link, and only when a link is to be written, is
    /// making one proved first.
    #[test]
    fn a_link_is_proved_makeable_only_where_it_may_be_refused() {
        use SavedKind::{Executable, File, Link};
        assert!(links_to_prove(true, [File, Link].into_iter()));
        assert!(!links_to_prove(true, [File, Executable].into_iter()));
        assert!(!links_to_prove(true, std::iter::empty()));
        assert!(!links_to_prove(false, [Link].into_iter()));
        #[cfg(unix)]
        const {
            assert!(!platform::MAKING_LINKS_MAY_BE_REFUSED)
        };
    }

    /// The proof makes a throw-away link in the undo store's folder and leaves nothing
    /// behind; where no link can be made there, the undo refuses with the sentence.
    #[test]
    fn the_link_proof_leaves_nothing_and_refuses_where_no_link_can_be_made() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        let store = dir.join(".git").join(crate::steps::UNDO_DIR);
        assert!(matches!(
            links_can_be_made(writer.repo()),
            Err(Refusal::Failed(e)) if e.message == LINKS_REFUSED
        ));
        std::fs::create_dir_all(&store).unwrap();
        // Windows makes a link only with Developer Mode or administrator rights; without,
        // the proof refuses there too.
        #[cfg(windows)]
        if platform::make_symlink(b"x", &root.path().join("probe")).is_err() {
            assert!(matches!(
                links_can_be_made(writer.repo()),
                Err(Refusal::Failed(e)) if e.message == LINKS_REFUSED
            ));
            assert_eq!(std::fs::read_dir(&store).unwrap().count(), 0);
            return;
        }
        assert!(links_can_be_made(writer.repo()).is_ok());
        assert_eq!(std::fs::read_dir(&store).unwrap().count(), 0);
    }

    /// Git's own answer for `core.symlinks`, read as the app runs Git: unset is `None`,
    /// any spelling Git takes for a boolean is normalised by `--type=bool`. On Windows it
    /// decides whether a link entry's plain file is Git's checkout of it; Unix never asks.
    #[test]
    fn git_s_own_answer_for_core_symlinks_is_read_as_the_app_runs_git() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        let git_status = writer.git_status();
        let read = || {
            platform::config_bool(crate::write::runner::probe_blocking(
                &git_status.git,
                &git_status.env.get_blocking(),
                &dir,
                &["config", "--type=bool", "--get", "core.symlinks"],
            ))
        };
        // Git for Windows' `init` writes `core.symlinks = false` where no link can be made.
        #[cfg(windows)]
        let _ = crate::test_env::git(&dir)
            .args(["config", "--unset", "core.symlinks"])
            .output();
        assert_eq!(read(), None);
        assert!(links_checked_out(writer.repo(), &git_status) == !platform::LINKS_MAY_BE_FILES);
        for (value, answer) in [("yes", true), ("true", true), ("off", false)] {
            git(&dir, &["config", "core.symlinks", value]);
            assert_eq!(read(), Some(answer), "{value}");
            assert_eq!(
                links_checked_out(writer.repo(), &git_status),
                answer || !platform::LINKS_MAY_BE_FILES,
                "{value}"
            );
        }
    }

    /// A link entry whose path holds a plain file: a change, unless Git checks links out as
    /// files there (Windows with `core.symlinks` off), when the file's stat fields decide.
    #[test]
    fn a_link_entry_s_plain_file_is_its_form_only_where_links_are_files() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        write(&dir, "a.txt", b"target");
        git(&dir, &["add", "a.txt"]);
        let index = gix::index::File::at(
            dir.join(".git/index"),
            gix::hash::Kind::Sha1,
            true,
            Default::default(),
        )
        .unwrap();
        let mut entry = index.entries()[0].clone();
        entry.mode = gix::index::entry::Mode::SYMLINK;
        assert!(differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            true,
            false
        ));
        assert!(!differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            true,
            true
        ));
        entry.stat.size ^= 1;
        assert!(differs_by_times(
            &dir,
            "a.txt",
            &entry,
            u64::MAX,
            true,
            true
        ));
    }

    #[tokio::test]
    async fn apply_records_which_stash_paths_were_absent_before() {
        let root = tempfile::tempdir().unwrap();
        let (dir, writer) = repo_and_writer(&root);
        write(&dir, "a.txt", b"a\n");
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "base"]);
        write(&dir, "a.txt", b"a, stashed\n");
        write(&dir, "new.txt", b"new and tracked\n");
        git(&dir, &["add", "new.txt"]);
        write(&dir, "untracked.txt", b"untracked\n");
        git(&dir, &["stash", "-q", "-u"]);
        let stash = git(&dir, &["rev-parse", "stash@{0}"]);
        write(&dir, "unrelated.txt", b"was here before\n");

        writer.stash_apply(0, &stash).await.unwrap();
        let created = with_ctx(&writer, 1, created_paths);
        assert_eq!(created, ["new.txt", "untracked.txt"]);
        assert!(with_ctx(&writer, 1, |ctx| present(ctx).is_empty()));
    }

    /// A changes read opens one repository handle, for the route and the read.
    #[test]
    fn a_changes_read_opens_one_handle() {
        let root = tempfile::tempdir().unwrap();
        let (dir, _writer) = repo_and_writer(&root);
        write(&dir, "a.txt", b"a\n");
        // Read with the repository's own configuration only: a global `filter.lfs.*`
        // would send the read down the Git route.
        let repo = Repo::open_isolated(&dir).unwrap();
        let opened = || crate::repo::HANDLES_OPENED.with(|n| n.get());
        let before = opened();
        let read = changes(&repo).unwrap();
        assert_eq!(read.untracked, ["a.txt"]);
        assert_eq!(opened() - before, 1);
    }
}

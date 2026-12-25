//! One file's changes as hunks of lines, bounded so that binary, enormous or hostile content
//! returns promptly. Reads use `gix` only: nothing here runs `git`, and no filter, text
//! conversion or diff program named by the repository's configuration or attributes is
//! ever started. Line endings are handled by `gix`'s built-in conversion.

use std::io::Read;
use std::path::Path;

use gix::bstr::{BStr, ByteSlice};
use gix::diff::blob::sources::byte_lines;
use gix::diff::blob::{Algorithm, InternedInput, diff_with_slider_heuristics};
use gix::hash::ObjectId;
use gix::index::entry::{Mode, Stage};
use gix::objs::tree::{EntryKind, EntryMode};
use serde::{Deserialize, Serialize};

use super::commits::{ChangeKind, commit_and_parent, parse_oid};
use super::{lossy, read_error, renames};
use crate::{CoreError, ErrorKind, Repo, Result, platform};

/// A side larger than this many bytes is not read: the diff is [`DiffBody::TooLarge`].
pub const MAX_DIFF_BYTES: u64 = 8 * 1024 * 1024;
/// At most this many lines are returned across all hunks; beyond it `truncated` is set.
pub const MAX_DIFF_LINES: usize = 20_000;
/// A line longer than this many characters keeps this many, followed by an ellipsis.
pub const MAX_LINE_CHARS: usize = 5_000;
/// A side with more lines than this is not line-diffed: the diff is [`DiffBody::TooLarge`].
/// The line diff's worst case grows faster than linearly; this keeps it well under a second.
pub const MAX_DIFF_INPUT_LINES: usize = 200_000;

/// Unchanged lines shown around each change, as `git diff`.
const CONTEXT: u32 = 3;
/// Git calls content binary when a NUL byte appears this early.
const BINARY_PROBE_BYTES: usize = 8_000;

/// What a line in a hunk is.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Debug)]
pub enum LineKind {
    /// Unchanged: on both sides.
    Context,
    /// Only on the new side.
    Add,
    /// Only on the old side.
    Del,
}

/// One line of a hunk.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct DiffLine {
    /// Whether the line is unchanged, added or deleted.
    pub kind: LineKind,
    /// 1-based line number in the old side; `None` for an added line.
    pub old_no: Option<u32>,
    /// 1-based line number in the new side; `None` for a deleted line.
    pub new_no: Option<u32>,
    /// The line without its line ending (`\n` or `\r\n`), decoded lossily, and cut to
    /// [`MAX_LINE_CHARS`] characters plus `…` when longer.
    pub text: String,
    /// This is its file's last line and no newline follows it.
    pub no_newline: bool,
}

/// A run of changed lines with their context. The numbers follow a `git diff` hunk
/// header (`@@ -old_start,old_lines +new_start,new_lines @@`) and describe the lines
/// actually present, also when the diff was truncated inside this hunk.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct Hunk {
    /// The hunk's first old line, 1-based; when it has no old line, the line before it (0
    /// at the start of the file).
    pub old_start: u32,
    /// Lines of the old side present in the hunk (context and deleted).
    pub old_lines: u32,
    /// The hunk's first new line, 1-based; when it has no new line, the line before it.
    pub new_start: u32,
    /// Lines of the new side present in the hunk (context and added).
    pub new_lines: u32,
    /// The lines, in order; never empty.
    pub lines: Vec<DiffLine>,
}

/// What a file diff contains.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub enum DiffBody {
    /// Line changes; empty when the content is the same.
    Text(Vec<Hunk>),
    /// Either side has a NUL byte in its first 8,000 bytes, or is a working-tree entry that
    /// is neither a file nor a symbolic link (a FIFO, socket or device), which is never opened.
    Binary,
    /// Either side is larger than [`MAX_DIFF_BYTES`] or has more than
    /// [`MAX_DIFF_INPUT_LINES`] lines; `bytes` is the larger side's size.
    TooLarge {
        /// The size described above, in bytes. A working-tree file already over the limit on
        /// disk is never read, so its size on disk is used; one read whole is measured after
        /// Git's conversion.
        // The bindings refuse `u64` because values past 2^53 would round in JavaScript; file
        // sizes stay far below that. `u32` here only selects the TypeScript type `number`;
        // the value is still sent as the full `u64`.
        #[specta(type = u32)]
        bytes: u64,
    },
}

/// One file's diff.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct FileDiff {
    /// The repo-relative path asked for.
    pub path: String,
    /// The path before a rename.
    pub old_path: Option<String>,
    /// How the file changed between the two sides.
    pub kind: ChangeKind,
    /// The changes, or why they are not shown.
    pub body: DiffBody,
    /// More than [`MAX_DIFF_LINES`] lines changed; only the first ones are present.
    pub truncated: bool,
    /// The compared text has CRLF line endings (after Git's line-ending conversion, as
    /// `git diff` compares it). The `\r` is removed from each line's `text`.
    pub crlf: bool,
    /// An opaque fingerprint of the two sides compared: equal stamps mean the same content
    /// on both sides. Line staging is given it back and refuses when the file has changed
    /// since this diff was read, so a selection never lands on other lines.
    pub stamp: String,
}

/// Which pair a working-tree diff compares.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Debug)]
pub enum WorktreeSide {
    /// The index against the working tree, as `git diff`.
    Unstaged,
    /// HEAD against the index, as `git diff --cached`.
    Staged,
}

/// The diff of `path` in commit `oid` against its first parent; for a root commit, or the
/// boundary commit of a shallow clone, the file is all added. A missing parent anywhere
/// else is an error, as in `read::commits::details`. `oid` must be a full 40-character
/// hexadecimal object id. When `path` is new in the commit, its rename source is found as
/// `read::commits::details` finds it.
pub fn commit_file(repo: &Repo, oid: &str, path: &str) -> Result<FileDiff> {
    let id = parse_oid(oid)?;
    repo.check_relative(path)?;
    let gix = repo.gix_for_read()?;
    let (_, tree, parent_tree) = commit_and_parent(&gix, id, oid)?;

    let new = tree_entry(&tree, path)?;
    let mut old = match &parent_tree {
        Some(parent) => tree_entry(parent, path)?,
        None => None,
    };
    let mut old_path = None;
    if let (Some(parent), Some(_), None) = (&parent_tree, new, old)
        && let Some((source, entry)) = rename_source(&gix, parent, &tree, path)?
    {
        old_path = Some(source);
        old = Some(entry);
    }
    let Some(kind) = change_kind(old.map(|e| e.kind), new.map(|e| e.kind)) else {
        return Err(CoreError::new(
            ErrorKind::Internal,
            format!("{path:?} is not a file in commit {oid} or its parent."),
        ));
    };
    let kind = if old_path.is_some() {
        ChangeKind::Renamed
    } else {
        kind
    };
    let stamp = stamp(entry_mark(old), entry_mark(new));
    let old = object_content(&gix, old)?;
    let new = object_content(&gix, new)?;
    Ok(file_diff(path, old_path, kind, &old, &new, stamp))
}

/// The diff of `path` between HEAD and the index ([`WorktreeSide::Staged`]) or between the
/// index and the working tree ([`WorktreeSide::Unstaged`]). An untracked file diffs as all
/// added; a conflicted path is reported as `Conflicted` with no hunks.
///
/// Working-tree content is converted as `git add` would (built-in line-ending and
/// working-tree-encoding handling only), so a CRLF checkout under `core.autocrlf=true`
/// shows no change. A symbolic link diffs as the text of its target and is never followed.
pub fn worktree_file(repo: &Repo, path: &str, side: WorktreeSide) -> Result<FileDiff> {
    worktree_file_sides(repo, path, side).map(|(diff, _)| diff)
}

/// What a working-tree diff compared, for building a patch from it and proving the patch
/// exact: each side's entry kind (`None`: absent) and its bytes as Git compares them (empty
/// unless the side was read whole).
pub(crate) struct DiffSides {
    /// The old side's entry kind; `None` when it is absent.
    pub old_kind: Option<EntryKind>,
    /// The new side's entry kind; `None` when it is absent.
    pub new_kind: Option<EntryKind>,
    /// The old side's bytes as compared; empty unless it was read whole.
    pub old: Vec<u8>,
    /// The new side's bytes as compared (converted as `git add` would, for a working-tree
    /// file); empty unless it was read whole.
    pub new: Vec<u8>,
}

impl DiffSides {
    /// The sides from their kinds and contents: only `Content::Bytes` keeps its bytes.
    fn new(
        old_kind: Option<EntryKind>,
        new_kind: Option<EntryKind>,
        old: Content,
        new: Content,
    ) -> DiffSides {
        let into_bytes = |content| match content {
            Content::Bytes(data) => data,
            _ => Vec::new(),
        };
        DiffSides {
            old_kind,
            new_kind,
            old: into_bytes(old),
            new: into_bytes(new),
        }
    }
}

/// [`worktree_file`] together with the sides it compared, read in the same pass.
pub(crate) fn worktree_file_sides(
    repo: &Repo,
    path: &str,
    side: WorktreeSide,
) -> Result<(FileDiff, DiffSides)> {
    repo.check_relative(path)?;
    let gix = repo.gix_for_read()?;
    worktree_file_sides_in(repo, &gix, path, side).map(|(diff, sides, _)| (diff, sides))
}

/// [`worktree_file_sides`] on the open handle `gix`, also giving back the index it read
/// the diff from. `path` must already be checked ([`Repo::check_relative`]).
pub(crate) fn worktree_file_sides_in(
    repo: &Repo,
    gix: &gix::Repository,
    path: &str,
    side: WorktreeSide,
) -> Result<(FileDiff, DiffSides, gix::worktree::Index)> {
    let index = gix
        .index_or_empty()
        .map_err(|e| read_error("Could not read the index.", e))?;
    let key: &BStr = path.as_bytes().as_bstr();
    if index
        .entry_by_path(key)
        .is_some_and(|e| e.stage() != Stage::Unconflicted)
    {
        let diff = FileDiff {
            path: path.into(),
            old_path: None,
            kind: ChangeKind::Conflicted,
            body: DiffBody::Text(Vec::new()),
            truncated: false,
            crlf: false,
            stamp: "conflicted".into(),
        };
        let sides = DiffSides::new(None, None, Content::Absent, Content::Absent);
        return Ok((diff, sides, index));
    }
    let staged = index
        .entry_by_path_and_stage(key, Stage::Unconflicted)
        .and_then(|e| Entry::new(e.id, e.mode.to_tree_entry_mode()?));
    let absent = || {
        CoreError::new(
            ErrorKind::Internal,
            format!("{path:?} is not a file in the repository."),
        )
    };

    match side {
        WorktreeSide::Staged => {
            let head = head_entry(gix, path)?;
            let kind =
                change_kind(head.map(|e| e.kind), staged.map(|e| e.kind)).ok_or_else(absent)?;
            let stamp = stamp(entry_mark(head), entry_mark(staged));
            let old = object_content(gix, head)?;
            let new = object_content(gix, staged)?;
            let diff = file_diff(path, None, kind, &old, &new, stamp);
            let sides = DiffSides::new(head.map(|e| e.kind), staged.map(|e| e.kind), old, new);
            Ok((diff, sides, index))
        }
        WorktreeSide::Unstaged => {
            let old = object_content(gix, staged)?;
            let (new_kind, new) = match read_worktree(repo.workdir(), path)? {
                Disk::Absent => (None, Content::Absent),
                Disk::Link(target) => (Some(EntryKind::Link), Content::Bytes(target)),
                Disk::Special => (Some(EntryKind::Blob), Content::Special),
                Disk::File(Content::Bytes(data)) => {
                    let index_blob = match &old {
                        Content::Bytes(data) => Some(data.as_slice()),
                        _ => None,
                    };
                    let data = to_git_form(gix, &index, path, data, index_blob)?;
                    // Conversion can make content larger (UTF-16 to UTF-8, say).
                    let content = match data.len() as u64 {
                        size if size > MAX_DIFF_BYTES => Content::TooLarge(size),
                        _ => Content::Bytes(data),
                    };
                    (Some(EntryKind::Blob), content)
                }
                Disk::File(other) => (Some(EntryKind::Blob), other),
                Disk::Folder => match staged {
                    // A submodule's checkout: its commit is shown as in the index.
                    Some(e) if e.kind == EntryKind::Commit => (Some(e.kind), old.clone()),
                    // A tracked file replaced by a folder is deleted, as `git diff` shows it.
                    Some(_) => (None, Content::Absent),
                    None => {
                        return Err(CoreError::new(
                            ErrorKind::Internal,
                            format!("{path:?} is a folder, not a file."),
                        ));
                    }
                },
            };
            let kind = match change_kind(staged.map(|e| e.kind), new_kind) {
                Some(ChangeKind::Added) => ChangeKind::Untracked,
                Some(kind) => kind,
                None => return Err(absent()),
            };
            // Only the working-tree side has no id yet: it is hashed as Git would store it.
            let stamp = stamp(entry_mark(staged), content_mark(gix, &new)?);
            let diff = file_diff(path, None, kind, &old, &new, stamp);
            Ok((
                diff,
                DiffSides::new(staged.map(|e| e.kind), new_kind, old, new),
                index,
            ))
        }
    }
}

/// A file-like tree or index entry: a blob, symbolic link or submodule commit.
#[derive(Clone, Copy)]
struct Entry {
    /// The blob or submodule commit it names.
    id: ObjectId,
    /// File, executable file, symbolic link or submodule.
    kind: EntryKind,
}

impl Entry {
    /// `None` for a folder, whose files are diffed on their own.
    fn new(id: ObjectId, mode: EntryMode) -> Option<Entry> {
        (!mode.is_tree()).then(|| Entry {
            id,
            kind: mode.kind(),
        })
    }
}

/// One side's content, as far as it was read.
#[derive(Clone)]
pub(crate) enum Content {
    /// The file does not exist on this side.
    Absent,
    /// The whole content: a file's bytes (at most `MAX_DIFF_BYTES`), a symbolic link's
    /// target, or a submodule's `Subproject commit` line.
    Bytes(Vec<u8>),
    /// A working-tree entry that is neither a file nor a symbolic link; never opened.
    Special,
    /// Larger than [`MAX_DIFF_BYTES`]; not read.
    TooLarge(u64),
}

/// What the working tree holds at a path, found without following any symbolic link.
pub(crate) enum Disk {
    /// Nothing, or a parent on the way that is not a real folder.
    Absent,
    /// A folder (for a submodule, its checkout).
    Folder,
    /// A symbolic link's target, as bytes.
    Link(Vec<u8>),
    /// A FIFO, socket or device.
    Special,
    /// A regular file: `Bytes` or `TooLarge`.
    File(Content),
}

/// The file-like entry at `path` in `tree`; `None` when there is none or it is a folder.
fn tree_entry(tree: &gix::Tree<'_>, path: &str) -> Result<Option<Entry>> {
    let entry = tree
        .lookup_entry_by_path(path)
        .map_err(|e| read_error(format!("Could not look up {path:?}."), e))?;
    Ok(entry.and_then(|e| Entry::new(e.object_id(), e.mode())))
}

/// The file-like entry at `path` in HEAD's tree; `None` when there is none, or on a branch
/// with no commits yet.
fn head_entry(gix: &gix::Repository, path: &str) -> Result<Option<Entry>> {
    let head = gix
        .head()
        .map_err(|e| read_error("Could not read HEAD.", e))?;
    if head.is_unborn() {
        return Ok(None);
    }
    let tree = gix
        .head_tree()
        .map_err(|e| read_error("Could not read HEAD's files.", e))?;
    tree_entry(&tree, path)
}

/// The path and entry `path` was renamed from between `parent` and `tree`, if any, found
/// as the commit's file list finds it (`read::renames`), so the two always agree: the
/// renames the file list just found between these two trees are used when they are kept.
fn rename_source(
    gix: &gix::Repository,
    parent: &gix::Tree<'_>,
    tree: &gix::Tree<'_>,
    path: &str,
) -> Result<Option<(String, Entry)>> {
    let found = match renames::remembered(gix, tree.id, Some(parent.id)) {
        Some(found) => found,
        None => {
            let options = gix::diff::Options::default().with_rewrites(None);
            let changes = gix
                .diff_tree_to_tree(Some(parent), tree, options)
                .map_err(|e| read_error("Could not look for renamed files.", e))?;
            let found = std::sync::Arc::new(renames::find(gix, &changes)?);
            renames::remember(gix, tree.id, Some(parent.id), found.clone());
            found
        }
    };
    Ok(found
        .iter()
        .find(|r| r.to.as_slice() == path.as_bytes())
        .and_then(|r| Some((lossy(r.from.as_ref()), Entry::new(r.from_id, r.from_mode)?))))
}

/// How a path changed between two entry kinds; `None` when it is on neither side.
fn change_kind(old: Option<EntryKind>, new: Option<EntryKind>) -> Option<ChangeKind> {
    // A mode change between a plain and an executable file is a modification.
    let class = |kind| match kind {
        EntryKind::BlobExecutable => EntryKind::Blob,
        other => other,
    };
    Some(match (old, new) {
        (None, None) => return None,
        (None, Some(_)) => ChangeKind::Added,
        (Some(_), None) => ChangeKind::Deleted,
        (Some(a), Some(b)) if class(a) == class(b) => ChangeKind::Modified,
        (Some(_), Some(_)) => ChangeKind::TypeChanged,
    })
}

/// Reads an entry's content from the object database, checking the size in the object's
/// header before decoding it. A submodule shows as `git diff` shows it.
fn object_content(gix: &gix::Repository, entry: Option<Entry>) -> Result<Content> {
    let Some(entry) = entry else {
        return Ok(Content::Absent);
    };
    if entry.kind == EntryKind::Commit {
        let text = format!("Subproject commit {}\n", entry.id);
        return Ok(Content::Bytes(text.into_bytes()));
    }
    let message = || format!("Could not read object {}.", entry.id);
    let size = gix
        .find_header(entry.id)
        .map_err(|e| read_error(message(), e))?
        .size();
    if size > MAX_DIFF_BYTES {
        return Ok(Content::TooLarge(size));
    }
    let mut blob = gix
        .find_blob(entry.id)
        .map_err(|e| read_error(message(), e))?;
    Ok(Content::Bytes(std::mem::take(&mut blob.data)))
}

/// What a no-follow walk finds at a repo-relative path in the working tree.
pub(crate) enum TreeEntry {
    /// Nothing is there.
    Missing,
    /// A parent on the way is not a real folder (a symbolic link or a file): for Git
    /// the path is not in the working tree.
    Blocked,
    /// Something is there; its metadata, not following a symbolic link.
    Found(std::fs::Metadata),
}

/// Looks at `path` (`/`-separated, already checked) below `workdir` without following a
/// symbolic link anywhere on the way.
pub(crate) fn tree_entry_at(workdir: &Path, path: &str) -> std::io::Result<TreeEntry> {
    let mut full = workdir.to_path_buf();
    let mut names = path.split('/').peekable();
    while let Some(name) = names.next() {
        full.push(name);
        let meta = match std::fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(e) if is_missing(&e) => return Ok(TreeEntry::Missing),
            Err(e) => return Err(e),
        };
        if names.peek().is_none() {
            return Ok(TreeEntry::Found(meta));
        }
        if !meta.file_type().is_dir() {
            return Ok(TreeEntry::Blocked);
        }
    }
    Ok(TreeEntry::Missing)
}

/// Finds what the working tree holds at `path` without following a symbolic link anywhere
/// on the way: a path below a symlinked folder counts as absent, as it does for Git.
pub(crate) fn read_worktree(workdir: &Path, path: &str) -> Result<Disk> {
    let failed =
        |e: &dyn std::fmt::Display| read_error(format!("Could not read {path:?} from disk."), e);
    let meta = match tree_entry_at(workdir, path).map_err(|e| failed(&e))? {
        TreeEntry::Missing | TreeEntry::Blocked => return Ok(Disk::Absent),
        TreeEntry::Found(meta) => meta,
    };
    let full = workdir.join(path);
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        let target = std::fs::read_link(&full).map_err(|e| failed(&e))?;
        let target = gix::path::into_bstr(target).map_err(|e| failed(&e))?;
        Ok(Disk::Link(target.into_owned().into()))
    } else if file_type.is_dir() {
        Ok(Disk::Folder)
    } else if file_type.is_file() {
        read_file(&full, meta.len())
            .map(Disk::File)
            .map_err(|e| failed(&e))
    } else {
        Ok(Disk::Special)
    }
}

/// Whether `e` means the path is not there (a part of it missing or not a folder).
fn is_missing(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Reads a regular file of at most [`MAX_DIFF_BYTES`]; a larger one costs no read. The file
/// is opened without following a symlink and without blocking, and its type is checked
/// again on the open handle, so one swapped since it was checked cannot hang or redirect us.
fn read_file(full: &Path, size: u64) -> std::io::Result<Content> {
    if size > MAX_DIFF_BYTES {
        return Ok(Content::TooLarge(size));
    }
    let file = platform::open_no_follow(full)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(Content::Special);
    }
    if meta.len() > MAX_DIFF_BYTES {
        return Ok(Content::TooLarge(meta.len()));
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_DIFF_BYTES + 1).read_to_end(&mut data)?;
    // The file grew while it was read.
    if data.len() as u64 > MAX_DIFF_BYTES {
        return Ok(Content::TooLarge(data.len() as u64));
    }
    Ok(Content::Bytes(data))
}

/// Whether a configured filter driver (`filter.<name>.clean`, `smudge` or `process`, as
/// Git LFS sets) applies to `path` by its `filter` attribute. The diff of such a file
/// compares the stored form with the raw file (see [`to_git_form`]), so nothing may be
/// built on it line by line. Runs no driver.
pub(crate) fn filter_driver_applies(
    gix: &gix::Repository,
    index: &gix::index::State,
    path: &str,
) -> Result<bool> {
    use gix::worktree::stack::state::attributes::Source;

    let failed = |e: &dyn std::fmt::Display| {
        read_error(format!("Could not read the attributes of {path:?}."), e)
    };
    let options = gix::filter::Pipeline::options(gix).map_err(|e| failed(&e))?;
    let configured = |name: &BStr| {
        options.drivers.iter().any(|d| {
            d.name == name && (d.clean.is_some() || d.smudge.is_some() || d.process.is_some())
        })
    };
    if options.drivers.is_empty() {
        return Ok(false);
    }
    let mut attributes = gix
        .attributes_only(index, Source::WorktreeThenIdMapping)
        .map_err(|e| failed(&e))?;
    let mut outcome = attributes.selected_attribute_matches(["filter"]);
    attributes
        .at_path(path, Some(Mode::FILE))
        .map_err(|e| failed(&e))?
        .matching_attributes(&mut outcome);
    Ok(outcome
        .iter_selected()
        .any(|m| m.assignment.state.as_bstr().is_some_and(configured)))
}

/// Converts working-tree bytes to the form Git stores, as `git add` would, using only the
/// built-in conversions (line endings, `working-tree-encoding`, `ident`). Filter drivers
/// such as Git LFS are never started: their files are compared as they are on disk.
pub(crate) fn to_git_form(
    gix: &gix::Repository,
    index: &gix::index::State,
    path: &str,
    data: Vec<u8>,
    index_blob: Option<&[u8]>,
) -> Result<Vec<u8>> {
    use gix::filter::plumbing::pipeline::{CrlfRoundTripCheck, convert::ToGitOutcome};
    use gix::worktree::stack::state::attributes::Source;

    let failed = |e: &dyn std::fmt::Display| {
        read_error(format!("Could not apply Git's conversions to {path:?}."), e)
    };
    let mut options = gix::filter::Pipeline::options(gix).map_err(|e| failed(&e))?;
    options.drivers.clear();
    // Only reading: a conversion that would not round-trip is no reason to refuse a diff.
    options.crlf_roundtrip_check = CrlfRoundTripCheck::Skip;
    options.encodings_with_roundtrip_check.clear();
    let context = gix.command_context().map_err(|e| failed(&e))?;
    let mut pipeline = gix::filter::plumbing::Pipeline::new(context, gix.object_hash(), options);
    let mut attributes = gix
        .attributes_only(index, Source::WorktreeThenIdMapping)
        .map_err(|e| failed(&e))?;
    let at_path = attributes
        .at_path(path, Some(Mode::FILE))
        .map_err(|e| failed(&e))?;
    let outcome = pipeline
        .convert_to_git(
            data.as_slice(),
            Path::new(path),
            &mut |_, out| {
                at_path.matching_attributes(out);
            },
            // Git converts CRLF in auto mode only when the indexed version has no CR.
            &mut |buf| {
                Ok(index_blob.map(|blob| {
                    buf.clear();
                    buf.extend_from_slice(blob);
                }))
            },
        )
        .map_err(|e| failed(&e))?;
    let converted = match outcome {
        ToGitOutcome::Unchanged(_) => None,
        ToGitOutcome::Buffer(buf) => Some(buf.to_vec()),
        ToGitOutcome::Process(mut read) => {
            let mut buf = Vec::new();
            read.read_to_end(&mut buf).map_err(|e| failed(&e))?;
            Some(buf)
        }
    };
    Ok(converted.unwrap_or(data))
}

/// A diff's stamp from its two sides' marks.
fn stamp(old: String, new: String) -> String {
    format!("{old} {new}")
}

/// A side's part of a stamp: its object id, or `-` when absent.
fn entry_mark(entry: Option<Entry>) -> String {
    entry.map_or_else(|| "-".into(), |e| e.id.to_string())
}

/// A working-tree side's part of a stamp: the blob id of the bytes compared.
fn content_mark(gix: &gix::Repository, content: &Content) -> Result<String> {
    Ok(match content {
        Content::Absent => "-".into(),
        Content::Bytes(data) => blob_id(gix.object_hash(), data)?.to_string(),
        Content::Special => "special".into(),
        Content::TooLarge(size) => format!("large:{size}"),
    })
}

/// The id Git gives a blob holding `data`.
pub(crate) fn blob_id(hash: gix::hash::Kind, data: &[u8]) -> Result<ObjectId> {
    gix::objs::compute_hash(hash, gix::objs::Kind::Blob, data)
        .map_err(|e| read_error("Could not hash file content.", e))
}

/// Builds the diff of two sides, applying the size and binary guards.
fn file_diff(
    path: &str,
    old_path: Option<String>,
    kind: ChangeKind,
    old: &Content,
    new: &Content,
    stamp: String,
) -> FileDiff {
    let mut diff = FileDiff {
        path: path.into(),
        old_path,
        kind,
        body: DiffBody::Binary,
        truncated: false,
        crlf: false,
        stamp,
    };
    diff.body = match (old, new) {
        (Content::TooLarge(a), Content::TooLarge(b)) => DiffBody::TooLarge { bytes: *a.max(b) },
        (Content::TooLarge(bytes), _) | (_, Content::TooLarge(bytes)) => {
            DiffBody::TooLarge { bytes: *bytes }
        }
        (Content::Special, _) | (_, Content::Special) => DiffBody::Binary,
        (old, new) => {
            let (old, new) = (bytes(old), bytes(new));
            if is_binary(old) || is_binary(new) {
                DiffBody::Binary
            } else if too_many_lines(old) || too_many_lines(new) {
                DiffBody::TooLarge {
                    bytes: old.len().max(new.len()) as u64,
                }
            } else {
                let (hunks, truncated) = text_hunks(old, new);
                diff.truncated = truncated;
                diff.crlf = old.find(b"\r\n").is_some() || new.find(b"\r\n").is_some();
                DiffBody::Text(hunks)
            }
        }
    };
    diff
}

/// The bytes of `content`; empty for anything not read whole.
fn bytes(content: &Content) -> &[u8] {
    match content {
        Content::Bytes(data) => data,
        _ => &[],
    }
}

/// More than [`MAX_DIFF_INPUT_LINES`] lines; the scan stops once the answer is known.
fn too_many_lines(data: &[u8]) -> bool {
    // A last line without a newline counts too.
    let unterminated = usize::from(data.last().is_some_and(|&b| b != b'\n'));
    data.find_iter(b"\n").take(MAX_DIFF_INPUT_LINES + 1).count() + unterminated
        > MAX_DIFF_INPUT_LINES
}

/// Git's test: a NUL byte within the first 8,000 bytes.
pub(crate) fn is_binary(data: &[u8]) -> bool {
    data[..data.len().min(BINARY_PROBE_BYTES)].contains(&0)
}

/// Line hunks with [`CONTEXT`] lines of context, merging changes whose context would
/// touch or overlap, as `git diff` does. Stops after [`MAX_DIFF_LINES`] lines and then
/// returns `true`.
fn text_hunks(old: &[u8], new: &[u8]) -> (Vec<Hunk>, bool) {
    let input = InternedInput::new(byte_lines(old), byte_lines(new));
    let diff = diff_with_slider_heuristics(Algorithm::Histogram, &input);
    let changes: Vec<_> = diff.hunks().collect();
    let old_len = input.before.len() as u32;
    let line_at = |side: &[gix::diff::blob::Token], i: u32| input.interner[side[i as usize]];
    let mut out = HunkWriter::default();

    let mut rest = changes.as_slice();
    while let Some(first) = rest.first() {
        let mut count = 1;
        while count < rest.len()
            && rest[count].before.start - rest[count - 1].before.end <= 2 * CONTEXT
        {
            count += 1;
        }
        let (group, next) = rest.split_at(count);
        rest = next;

        let lead = first.before.start.min(CONTEXT);
        let (mut old_no, mut new_no) = (first.before.start - lead, first.after.start - lead);
        out.begin(old_no, new_no);
        for change in group {
            while old_no < change.before.start {
                out.push(
                    LineKind::Context,
                    Some(old_no),
                    Some(new_no),
                    line_at(&input.before, old_no),
                );
                old_no += 1;
                new_no += 1;
            }
            for i in change.before.clone() {
                out.push(LineKind::Del, Some(i), None, line_at(&input.before, i));
            }
            for i in change.after.clone() {
                out.push(LineKind::Add, None, Some(i), line_at(&input.after, i));
            }
            (old_no, new_no) = (change.before.end, change.after.end);
        }
        let end = (old_no + CONTEXT).min(old_len);
        while old_no < end {
            out.push(
                LineKind::Context,
                Some(old_no),
                Some(new_no),
                line_at(&input.before, old_no),
            );
            old_no += 1;
            new_no += 1;
        }
        out.finish();
        if out.full {
            break;
        }
    }
    (out.hunks, out.full)
}

/// Collects hunks, stopping once [`MAX_DIFF_LINES`] lines are written.
#[derive(Default)]
struct HunkWriter {
    /// The hunks finished.
    hunks: Vec<Hunk>,
    /// The hunk being written, if one is begun.
    current: Option<Hunk>,
    /// Lines written across all hunks.
    written: usize,
    /// A line was refused because the limit was reached.
    full: bool,
}

impl HunkWriter {
    /// Starts a hunk whose first line has these 0-based positions.
    fn begin(&mut self, old_index: u32, new_index: u32) {
        self.current = Some(Hunk {
            old_start: old_index,
            old_lines: 0,
            new_start: new_index,
            new_lines: 0,
            lines: Vec::new(),
        });
    }

    /// Adds a line with 0-based positions.
    fn push(&mut self, kind: LineKind, old: Option<u32>, new: Option<u32>, raw: &[u8]) {
        let Some(hunk) = self.current.as_mut() else {
            return;
        };
        if self.written >= MAX_DIFF_LINES {
            self.full = true;
            return;
        }
        self.written += 1;
        hunk.old_lines += u32::from(old.is_some());
        hunk.new_lines += u32::from(new.is_some());
        hunk.lines
            .push(diff_line(kind, old.map(|n| n + 1), new.map(|n| n + 1), raw));
    }

    /// Ends the current hunk. As in a `git diff` header, a side with no lines gives the
    /// line before the hunk (0 at the start of the file) and otherwise its first line.
    fn finish(&mut self) {
        let Some(mut hunk) = self.current.take() else {
            return;
        };
        if hunk.lines.is_empty() {
            return;
        }
        if hunk.old_lines > 0 {
            hunk.old_start += 1;
        }
        if hunk.new_lines > 0 {
            hunk.new_start += 1;
        }
        self.hunks.push(hunk);
    }
}

/// One line from its raw bytes: the line ending (`\n` or `\r\n`) taken off, and its
/// absence noted.
fn diff_line(kind: LineKind, old_no: Option<u32>, new_no: Option<u32>, raw: &[u8]) -> DiffLine {
    let (body, no_newline) = match raw.strip_suffix(b"\n") {
        Some(body) => (body.strip_suffix(b"\r").unwrap_or(body), false),
        None => (raw, true),
    };
    DiffLine {
        kind,
        old_no,
        new_no,
        text: line_text(body),
        no_newline,
    }
}

/// Decodes a line lossily, keeping at most [`MAX_LINE_CHARS`] characters and adding `…`
/// when it was cut. Only a prefix is decoded: a character takes at most 4 bytes, so the
/// prefix holds more than [`MAX_LINE_CHARS`] characters whenever the line is longer.
fn line_text(raw: &[u8]) -> String {
    let prefix = &raw[..raw.len().min((MAX_LINE_CHARS + 1) * 4)];
    let text = String::from_utf8_lossy(prefix);
    match text.char_indices().nth(MAX_LINE_CHARS) {
        Some((cut, _)) => {
            let mut cut_text = text[..cut].to_owned();
            cut_text.push('…');
            cut_text
        }
        None => text.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_text_cuts_by_characters_not_bytes() {
        let long = "€".repeat(MAX_LINE_CHARS + 10);
        let text = line_text(long.as_bytes());
        assert_eq!(text.chars().count(), MAX_LINE_CHARS + 1);
        assert!(text.ends_with('…'));
        let exact = "€".repeat(MAX_LINE_CHARS);
        assert_eq!(line_text(exact.as_bytes()), exact);
    }

    #[test]
    fn line_text_cuts_invalid_utf8_lossily() {
        let raw = vec![0xff; MAX_LINE_CHARS * 8];
        let text = line_text(&raw);
        assert_eq!(text.chars().count(), MAX_LINE_CHARS + 1);
        assert!(text.starts_with('\u{FFFD}'));
    }

    #[test]
    fn identical_content_has_no_hunks() {
        assert_eq!(text_hunks(b"a\nb\n", b"a\nb\n"), (Vec::new(), false));
    }

    /// Held by the tests that read commits: the rename cache keeps one commit for the
    /// whole process, and a test running alongside would replace it.
    static COMMITS: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn commits_alone() -> std::sync::MutexGuard<'static, ()> {
        COMMITS.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// `git args` in `dir` with no user or system config; returns trimmed stdout.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("HOME", dir)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// A repository with a root commit (`a.txt`) and a child that adds `b.txt`; returns
    /// the folder and both ids.
    fn two_commits(root: &tempfile::TempDir) -> (std::path::PathBuf, String, String) {
        let dir = root.path().canonicalize().unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "root"]);
        let parent = git(&dir, &["rev-parse", "HEAD"]);
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        git(&dir, &["add", "b.txt"]);
        git(&dir, &["commit", "-q", "-m", "child"]);
        let child = git(&dir, &["rev-parse", "HEAD"]);
        (dir, parent, child)
    }

    /// Removes commit `id`'s loose object.
    fn lose_object(dir: &Path, id: &str) {
        std::fs::remove_file(dir.join(".git/objects").join(&id[..2]).join(&id[2..])).unwrap();
    }

    /// OD-2: a missing first parent that is not a shallow boundary is damage, in the
    /// file diff as in the file list, with the same sentence.
    #[test]
    fn a_missing_parent_is_refused_by_the_file_list_and_the_file_diff() {
        let _alone = commits_alone();
        let root = tempfile::tempdir().unwrap();
        let (dir, parent, child) = two_commits(&root);
        lose_object(&dir, &parent);
        let repo = Repo::open_isolated(&dir).unwrap();
        let sentence = format!(
            "The parent of commit {child} is missing from the repository: it may be damaged."
        );
        let listed = crate::read::commits::details(&repo, &child).unwrap_err();
        assert_eq!(listed.message, sentence);
        let diffed = commit_file(&repo, &child, "b.txt").unwrap_err();
        assert_eq!(diffed.message, sentence);
    }

    /// A shallow boundary and a root commit still show every file as added, in both.
    #[test]
    fn a_shallow_boundary_and_a_root_commit_show_everything_added() {
        let _alone = commits_alone();
        let root = tempfile::tempdir().unwrap();
        let (dir, parent, child) = two_commits(&root);
        lose_object(&dir, &parent);
        std::fs::write(dir.join(".git/shallow"), format!("{child}\n")).unwrap();
        let repo = Repo::open_isolated(&dir).unwrap();
        let listed = crate::read::commits::details(&repo, &child).unwrap();
        let paths: Vec<(&str, ChangeKind)> = listed
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.kind))
            .collect();
        assert_eq!(
            paths,
            [("a.txt", ChangeKind::Added), ("b.txt", ChangeKind::Added)]
        );
        assert_eq!(
            commit_file(&repo, &child, "a.txt").unwrap().kind,
            ChangeKind::Added
        );

        let root2 = tempfile::tempdir().unwrap();
        let (dir, parent, _) = two_commits(&root2);
        let repo = Repo::open_isolated(&dir).unwrap();
        let listed = crate::read::commits::details(&repo, &parent).unwrap();
        assert_eq!(listed.files.len(), 1);
        assert_eq!(listed.files[0].kind, ChangeKind::Added);
        assert_eq!(
            commit_file(&repo, &parent, "a.txt").unwrap().kind,
            ChangeKind::Added
        );
    }

    /// A commit that renames `a.txt` to `moved.txt` and adds `n1.txt` to `n3.txt`, on a
    /// parent holding `a.txt`; returns the folder, the parent's and the commit's ids.
    fn renaming_commit(root: &tempfile::TempDir) -> (std::path::PathBuf, String, String) {
        let dir = root.path().canonicalize().unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "root"]);
        let parent = git(&dir, &["rev-parse", "HEAD"]);
        git(&dir, &["mv", "a.txt", "moved.txt"]);
        for i in 1..=3 {
            std::fs::write(dir.join(format!("n{i}.txt")), format!("new {i}\n")).unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "child"]);
        let child = git(&dir, &["rev-parse", "HEAD"]);
        (dir, parent, child)
    }

    fn finds() -> u32 {
        renames::FINDS.with(std::cell::Cell::get)
    }

    /// CORE-4: the file list's rename search serves the clicks on the commit's added
    /// files that follow it: one search, not one per click.
    #[test]
    fn details_then_three_added_files_search_renames_once() {
        let _alone = commits_alone();
        let root = tempfile::tempdir().unwrap();
        let (dir, _, child) = renaming_commit(&root);
        let repo = Repo::open_isolated(&dir).unwrap();
        let start = finds();
        let listed = crate::read::commits::details(&repo, &child).unwrap();
        assert!(
            listed
                .files
                .iter()
                .any(|f| f.path == "moved.txt" && f.old_path.as_deref() == Some("a.txt"))
        );
        commit_file(&repo, &child, "n1.txt").unwrap();
        commit_file(&repo, &child, "n2.txt").unwrap();
        let moved = commit_file(&repo, &child, "moved.txt").unwrap();
        assert_eq!(moved.kind, ChangeKind::Renamed);
        assert_eq!(moved.old_path.as_deref(), Some("a.txt"));
        assert_eq!(finds() - start, 1);
    }

    /// CORE-4: a commit read as a root (a shallow boundary) and then given its parent is
    /// not answered from what was found without the parent.
    #[test]
    fn a_boundary_commit_given_its_parent_is_searched_again() {
        let _alone = commits_alone();
        let root = tempfile::tempdir().unwrap();
        let (dir, parent, child) = renaming_commit(&root);
        let object = dir
            .join(".git/objects")
            .join(&parent[..2])
            .join(&parent[2..]);
        let bytes = std::fs::read(&object).unwrap();
        lose_object(&dir, &parent);
        std::fs::write(dir.join(".git/shallow"), format!("{child}\n")).unwrap();
        let repo = Repo::open_isolated(&dir).unwrap();
        let listed = crate::read::commits::details(&repo, &child).unwrap();
        assert!(listed.files.iter().all(|f| f.kind == ChangeKind::Added));

        std::fs::write(&object, bytes).unwrap();
        std::fs::remove_file(dir.join(".git/shallow")).unwrap();
        let moved = commit_file(&repo, &child, "moved.txt").unwrap();
        assert_eq!(moved.kind, ChangeKind::Renamed);
        assert_eq!(moved.old_path.as_deref(), Some("a.txt"));
    }

    /// CORE-4: the renames are kept for the trees they were found between, so a parent
    /// replaced (`git replace`) after the file list was read gets its own answer.
    #[test]
    fn a_replaced_parent_is_searched_again() {
        let _alone = commits_alone();
        let root = tempfile::tempdir().unwrap();
        let (dir, parent, child) = renaming_commit(&root);
        let repo = Repo::open_isolated(&dir).unwrap();
        let listed = crate::read::commits::details(&repo, &child).unwrap();
        assert!(
            listed
                .files
                .iter()
                .any(|f| f.old_path.as_deref() == Some("a.txt"))
        );

        // A stand-in parent that holds the same content as `b.txt`.
        let blob = git(&dir, &["rev-parse", &format!("{parent}:a.txt")]);
        let tree = std::process::Command::new("git")
            .args(["mktree"])
            .current_dir(&dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("HOME", &dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(format!("100644 blob {blob}\tb.txt\n").as_bytes())?;
                child.wait_with_output()
            })
            .unwrap();
        let tree = String::from_utf8(tree.stdout).unwrap().trim().to_string();
        let stand_in = git(&dir, &["commit-tree", &tree, "-m", "stand-in"]);
        git(&dir, &["replace", &parent, &stand_in]);

        let moved = commit_file(&repo, &child, "moved.txt").unwrap();
        assert_eq!(moved.kind, ChangeKind::Renamed);
        assert_eq!(moved.old_path.as_deref(), Some("b.txt"));
    }

    /// CORE-4: a commit whose renames are larger than the cache keeps is answered right,
    /// and not kept.
    #[test]
    fn renames_above_the_bound_are_answered_but_not_kept() {
        let _alone = commits_alone();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        let (from, to) = ("a".repeat(200), "b".repeat(200));
        std::fs::create_dir(dir.join(&from)).unwrap();
        for i in 0..600 {
            std::fs::write(
                dir.join(&from).join(format!("f{i}.txt")),
                format!("file {i}\n"),
            )
            .unwrap();
        }
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "root"]);
        git(&dir, &["mv", &from, &to]);
        git(&dir, &["commit", "-q", "-m", "move"]);
        let child = git(&dir, &["rev-parse", "HEAD"]);
        let repo = Repo::open_isolated(&dir).unwrap();

        let start = finds();
        let listed = crate::read::commits::details(&repo, &child).unwrap();
        assert_eq!(listed.files.len(), 600);
        assert!(listed.files.iter().all(|f| f.kind == ChangeKind::Renamed));
        let path = format!("{to}/f7.txt");
        let moved = commit_file(&repo, &child, &path).unwrap();
        assert_eq!(moved.old_path, Some(format!("{from}/f7.txt")));
        // Not kept: the click searched again.
        assert_eq!(finds() - start, 2);
    }
}

//! One commit's details and the files it changed.

use std::collections::HashMap;

use gix::bstr::{BStr, BString};
use gix::hash::ObjectId;
use gix::object::tree::diff::ChangeDetached;
use gix::objs::tree::{EntryKind, EntryMode};
use serde::Serialize;

use super::{lossy, read_error, renames};
use crate::{CoreError, ErrorKind, Repo, Result};

/// The commit HEAD is at, as 40 hexadecimal digits; `None` when its branch has no commits
/// yet (HEAD names a branch that does not exist). One look at HEAD: it lists nothing and
/// starts no Git process.
pub fn head_oid(repo: &Repo) -> Result<Option<String>> {
    let gix = repo.gix_for_read()?;
    let mut head = gix
        .head()
        .map_err(|e| read_error("Could not read HEAD.", e))?;
    let id = head
        .try_peel_to_id()
        .map_err(|e| read_error("Could not read the commit HEAD is at.", e))?;
    Ok(id.map(|id| id.to_string()))
}

/// The author or committer of a commit.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct Person {
    /// The name as the commit gives it, decoded lossily: repository text.
    pub name: String,
    /// The e-mail as the commit gives it, decoded lossily: repository text.
    pub email: String,
}

/// How a file changed.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Debug)]
pub enum ChangeKind {
    /// A new file.
    Added,
    /// The same file with other content or another executable bit.
    Modified,
    /// A file removed.
    Deleted,
    /// A file moved, `old_path` naming where it was (with or without edits).
    Renamed,
    /// Changed between a file, a symbolic link and a submodule.
    TypeChanged,
    /// In the working tree and not in the index (the status and working-tree file diffs
    /// only; never in a commit's changes).
    Untracked,
    /// Unmerged in the index (the status and working-tree file diffs only; never in a
    /// commit's changes).
    Conflicted,
}

/// One changed file. `path` is repo-relative with `/` separators; a path that is not valid
/// UTF-8 is shown lossily.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct FileChange {
    /// Where the file is (after a rename, the new path).
    pub path: String,
    /// The path before a rename.
    pub old_path: Option<String>,
    /// How it changed.
    pub kind: ChangeKind,
}

/// Everything the commit panel shows about one commit.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub struct CommitDetails {
    /// The full 40-character id.
    pub oid: String,
    /// The full message, decoded lossily.
    pub message: String,
    /// Who wrote the change.
    pub author: Person,
    /// Who made the commit.
    pub committer: Person,
    /// Author time, seconds since the Unix epoch.
    // The bindings refuse `i64` because values past 2^53 would round in JavaScript; seconds
    // stay far below that. `i32` here only selects the TypeScript type `number` (`f64` would
    // add `| null`); the value is still sent as the full `i64`.
    #[specta(type = i32)]
    pub time: i64,
    /// The parents' full ids, in the commit's order (first parent first).
    pub parents: Vec<String>,
    /// Files changed against the first parent (against nothing for a root commit),
    /// sorted by path. Renames are detected as described in `read::renames`: exact renames
    /// always, renames with edits at Git's default 50% similarity within bounded work.
    pub files: Vec<FileChange>,
}

/// Reads commit `oid`, which must be a full 40-character hexadecimal object id.
pub fn details(repo: &Repo, oid: &str) -> Result<CommitDetails> {
    let id = parse_oid(oid)?;
    let gix = repo.gix_for_read()?;
    let (commit, tree, parent_tree) = commit_and_parent(&gix, id, oid)?;
    let bad = |e: gix::Error| read_error(format!("Commit {oid} could not be read."), e);
    let author = commit.author().map_err(bad)?;
    let committer = commit.committer().map_err(bad)?;
    let parents: Vec<ObjectId> = commit.parent_ids().map(|p| p.detach()).collect();
    // Renames are paired by `renames::find`, whose cost is bounded, not by `gix`'s
    // rewrite tracking, which compares every added and deleted file in the commit.
    let options = gix::diff::Options::default().with_rewrites(None);
    let changes = gix
        .diff_tree_to_tree(parent_tree.as_ref(), &tree, options)
        .map_err(|e| read_error(format!("Could not list the files commit {oid} changed."), e))?;
    let found = std::sync::Arc::new(renames::find(&gix, &changes)?);
    // Kept for the diffs of the commit's files, which a click asks for next.
    let parent_id = parent_tree.as_ref().map(|t| t.id);
    renames::remember(&gix, tree.id, parent_id, found.clone());
    // Keyed by the paths' bytes: two paths that are not UTF-8 can read the same.
    let renamed: HashMap<BString, BString> = found
        .iter()
        .map(|r| (r.from.clone(), r.to.clone()))
        .collect();
    let sources: HashMap<&BStr, &BString> = renamed
        .iter()
        .map(|(from, to)| (to.as_ref(), from))
        .collect();
    let mut files: Vec<FileChange> = Vec::new();
    for change in &changes {
        let Some(mut file) = file_change(change) else {
            continue;
        };
        let location = change.location();
        if file.kind == ChangeKind::Deleted && renamed.contains_key(location) {
            continue;
        }
        if file.kind == ChangeKind::Added
            && let Some(from) = sources.get(&location)
        {
            file.kind = ChangeKind::Renamed;
            file.old_path = Some(lossy(from.as_ref()));
        }
        files.push(file);
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    Ok(CommitDetails {
        oid: id.to_string(),
        message: lossy(commit.message_raw_sloppy()),
        author: person(author.name, author.email),
        committer: person(committer.name, committer.email),
        time: author.seconds(),
        parents: parents.iter().map(ToString::to_string).collect(),
        files,
    })
}

/// Commit `id` (`oid` as given, for the sentences), its tree, and its first parent's tree
/// (`None` for a root commit), for the commit's file list and its file diffs alike.
///
/// The boundary commit of a shallow clone names a parent that is not in the object
/// store: it is shown like a root commit. Anywhere else a missing parent is damage, and
/// an error.
pub(crate) fn commit_and_parent<'repo>(
    gix: &'repo gix::Repository,
    id: ObjectId,
    oid: &str,
) -> Result<(
    gix::Commit<'repo>,
    gix::Tree<'repo>,
    Option<gix::Tree<'repo>>,
)> {
    let not_a_commit = || {
        CoreError::new(
            ErrorKind::Internal,
            format!("{oid} is not a commit in this repository."),
        )
    };
    let commit = gix
        .try_find_object(id)
        .map_err(|e| read_error("Could not read the commit.", e))?
        .ok_or_else(not_a_commit)?
        .try_into_commit()
        .map_err(|_| not_a_commit())?;
    let bad = |e: gix::Error| read_error(format!("Commit {oid} could not be read."), e);
    let tree = commit.tree().map_err(bad)?;
    let parent_tree = match commit.parent_ids().next() {
        Some(parent) => match gix
            .try_find_object(parent.detach())
            .map_err(|e| read_error(format!("Commit {oid} could not be read."), e))?
        {
            Some(object) => Some(
                object
                    .try_into_commit()
                    .map_err(|e| read_error(format!("Commit {oid} could not be read."), e))?
                    .tree()
                    .map_err(bad)?,
            ),
            None if gix.is_shallow().unwrap_or(false) => None,
            None => {
                return Err(CoreError::new(
                    ErrorKind::Internal,
                    format!(
                        "The parent of commit {oid} is missing from the repository: it may be \
                         damaged."
                    ),
                ));
            }
        },
        None => None,
    };
    Ok((commit, tree, parent_tree))
}

/// Accepts only a full 40-character lowercase hexadecimal object id.
pub(crate) fn parse_oid(oid: &str) -> Result<ObjectId> {
    let valid = oid.len() == 40 && oid.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let invalid = || {
        CoreError::new(
            ErrorKind::Internal,
            format!("{oid:?} is not a full commit id."),
        )
    };
    if !valid {
        return Err(invalid());
    }
    ObjectId::from_hex(oid.as_bytes()).map_err(|_| invalid())
}

/// A `Person` from a signature's raw name and e-mail, decoded lossily.
fn person(name: &BStr, email: &BStr) -> Person {
    Person {
        name: lossy(name),
        email: lossy(email),
    }
}

/// The file-level view of one tree change; `None` for a directory, whose files are
/// reported on their own.
fn file_change(change: &ChangeDetached) -> Option<FileChange> {
    let path = |location: &BStr| lossy(location);
    match change {
        ChangeDetached::Addition {
            location,
            entry_mode,
            ..
        } => (!entry_mode.is_tree()).then(|| FileChange {
            path: path(location.as_ref()),
            old_path: None,
            kind: ChangeKind::Added,
        }),
        ChangeDetached::Deletion {
            location,
            entry_mode,
            ..
        } => (!entry_mode.is_tree()).then(|| FileChange {
            path: path(location.as_ref()),
            old_path: None,
            kind: ChangeKind::Deleted,
        }),
        ChangeDetached::Modification {
            location,
            previous_entry_mode,
            entry_mode,
            ..
        } => {
            let kind = match (previous_entry_mode.is_tree(), entry_mode.is_tree()) {
                (true, true) => return None,
                // A directory replaced by a file: the directory's files are deleted separately.
                (true, false) => ChangeKind::Added,
                (false, true) => ChangeKind::Deleted,
                (false, false) if same_type(*previous_entry_mode, *entry_mode) => {
                    ChangeKind::Modified
                }
                (false, false) => ChangeKind::TypeChanged,
            };
            Some(FileChange {
                path: path(location.as_ref()),
                old_path: None,
                kind,
            })
        }
        ChangeDetached::Rewrite {
            source_location,
            location,
            entry_mode,
            copy,
            ..
        } => (!entry_mode.is_tree()).then(|| FileChange {
            path: path(location.as_ref()),
            old_path: Some(path(source_location.as_ref())),
            kind: if *copy {
                ChangeKind::Added
            } else {
                ChangeKind::Renamed
            },
        }),
    }
}

/// Whether two entries are the same type for Git: a mode change between a plain and an
/// executable file is a modification, not a type change.
fn same_type(a: EntryMode, b: EntryMode) -> bool {
    let class = |m: EntryMode| match m.kind() {
        EntryKind::Blob | EntryKind::BlobExecutable => EntryKind::Blob,
        other => other,
    };
    class(a) == class(b)
}

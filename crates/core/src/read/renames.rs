//! Pairs the files a commit deleted with the files it added, as renames, at a bounded cost.
//! Both the commit panel's file list and a commit's file diff use this, so they agree.
//!
//! Exact renames (the same content under a new path) are always found. Renames with edits
//! (regular files only: a symbolic link is matched exactly, as Git does) are found at Git's
//! default 50% similarity, with a CR before a LF not counted in text, as Git does, but only
//! when the work stays small: each blob
//! compared must be at most [`MAX_DIFF_BYTES`] by its object header, and a commit whose
//! remaining candidates exceed [`MAX_RENAME_PAIRS`], [`MAX_RENAME_BYTES`] or
//! [`MAX_RENAME_LOOKUPS`] gets no similarity search: its files stay Added and Deleted.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gix::bstr::BString;
use gix::hash::ObjectId;
use gix::object::tree::diff::ChangeDetached;
use gix::objs::tree::{EntryKind, EntryMode};

use super::diff::MAX_DIFF_BYTES;
use super::read_error;
use crate::Result;

/// At most this many added × deleted pairs are compared for similarity in one commit.
pub const MAX_RENAME_PAIRS: usize = 10_000;
/// At most this many bytes of blobs are read for the similarity search in one commit.
pub const MAX_RENAME_BYTES: u64 = 16 * 1024 * 1024;
/// At most this many chunk lookups are made comparing blobs in one commit.
pub const MAX_RENAME_LOOKUPS: u64 = 4_000_000;
/// Git's default `-M` threshold.
const MIN_SIMILARITY_PERCENT: u64 = 50;
/// Content is compared in chunks that end at a newline or after this many bytes, as Git does.
const CHUNK_BYTES: usize = 64;

/// A deleted file that reappears, possibly edited, at `to`.
pub(crate) struct Rename {
    /// The deleted path, as the tree stores it: repository bytes, not decoded.
    pub from: BString,
    /// The deleted file's blob.
    pub from_id: ObjectId,
    /// The deleted file's mode.
    pub from_mode: EntryMode,
    /// The added path, as the tree stores it.
    pub to: BString,
}

/// One side of a possible rename.
struct Candidate<'a> {
    /// Its path in the tree diff.
    path: &'a BString,
    /// Its blob.
    id: ObjectId,
    /// Its mode: a file is paired only with a file, a link only with a link.
    mode: EntryMode,
}

/// The renames last found between two trees, with what they are computed from: the
/// repository (its common directory), the commit's tree and its first parent's tree
/// (`None`: diffed as a root, as a shallow boundary is). Keyed by the trees, not the commit:
/// a parent replaced (`git replace`) or arriving later changes the key.
type Remembered = (PathBuf, ObjectId, Option<ObjectId>, Arc<Vec<Rename>>);

/// One commit's renames, kept so a click on one of its added files does not search again
/// what the commit's file list just found. At most [`MAX_KEPT_RENAME_BYTES`].
static LAST: Mutex<Option<Remembered>> = Mutex::new(None);

/// Renames whose paths and entries take more than this many bytes are not kept: they are
/// found again on each read.
pub(crate) const MAX_KEPT_RENAME_BYTES: usize = 256 * 1024;

/// Keeps `found`, the renames between `parent` (`None`: none) and `tree`, in place of what
/// was kept before; when `found` is larger than [`MAX_KEPT_RENAME_BYTES`], keeps nothing.
pub(crate) fn remember(
    gix: &gix::Repository,
    tree: ObjectId,
    parent: Option<ObjectId>,
    found: Arc<Vec<Rename>>,
) {
    let bytes: usize = found
        .iter()
        .map(|r| std::mem::size_of::<Rename>() + r.from.len() + r.to.len())
        .sum();
    let entry = (bytes <= MAX_KEPT_RENAME_BYTES)
        .then(|| (gix.common_dir().to_path_buf(), tree, parent, found));
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = entry;
}

/// The renames kept for `parent` → `tree` in this repository.
pub(crate) fn remembered(
    gix: &gix::Repository,
    tree: ObjectId,
    parent: Option<ObjectId>,
) -> Option<Arc<Vec<Rename>>> {
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (dir, kept_tree, kept_parent, renames) = last.as_ref()?;
    (*kept_tree == tree && *kept_parent == parent && dir.as_path() == gix.common_dir())
        .then(|| renames.clone())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Tests: how many times this thread ran [`find`].
    pub(crate) static FINDS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Finds renames among `changes`, a tree diff made without rename tracking.
pub(crate) fn find(gix: &gix::Repository, changes: &[ChangeDetached]) -> Result<Vec<Rename>> {
    #[cfg(any(test, feature = "test-support"))]
    FINDS.with(|n| n.set(n.get() + 1));
    let mut deleted = Vec::new();
    let mut added = Vec::new();
    for change in changes {
        match change {
            ChangeDetached::Deletion {
                location,
                entry_mode,
                id,
                ..
            } if renamable(*entry_mode, id) => deleted.push(Candidate {
                path: location,
                id: *id,
                mode: *entry_mode,
            }),
            ChangeDetached::Addition {
                location,
                entry_mode,
                id,
                ..
            } if renamable(*entry_mode, id) => added.push(Candidate {
                path: location,
                id: *id,
                mode: *entry_mode,
            }),
            _ => {}
        }
    }
    let mut pairs = exact_pairs(&deleted, &added);
    let paired_del: Vec<bool> = mark(deleted.len(), pairs.iter().map(|p| p.0));
    let paired_add: Vec<bool> = mark(added.len(), pairs.iter().map(|p| p.1));
    let rest_del: Vec<usize> = (0..deleted.len()).filter(|&i| !paired_del[i]).collect();
    let rest_add: Vec<usize> = (0..added.len()).filter(|&i| !paired_add[i]).collect();
    pairs.extend(similar_pairs(gix, &deleted, &rest_del, &added, &rest_add)?);
    Ok(pairs
        .into_iter()
        .map(|(d, a)| Rename {
            from: deleted[d].path.clone(),
            from_id: deleted[d].id,
            from_mode: deleted[d].mode,
            to: added[a].path.clone(),
        })
        .collect())
}

/// Files and symbolic links take part; folders, submodules and empty files do not.
fn renamable(mode: EntryMode, id: &ObjectId) -> bool {
    !id.is_empty_blob()
        && matches!(
            mode.kind(),
            EntryKind::Blob | EntryKind::BlobExecutable | EntryKind::Link
        )
}

/// A file is renamed to a file and a link to a link; the executable bit does not matter.
fn class(mode: EntryMode) -> EntryKind {
    match mode.kind() {
        EntryKind::BlobExecutable => EntryKind::Blob,
        other => other,
    }
}

/// `len` flags, set for each index in `used`.
fn mark(len: usize, used: impl Iterator<Item = usize>) -> Vec<bool> {
    let mut marks = vec![false; len];
    for i in used {
        marks[i] = true;
    }
    marks
}

/// Pairs each added file with an unpaired deleted file of the same content, in order.
fn exact_pairs(deleted: &[Candidate<'_>], added: &[Candidate<'_>]) -> Vec<(usize, usize)> {
    let mut by_content: HashMap<(ObjectId, EntryKind), Vec<usize>> = HashMap::new();
    for (i, d) in deleted.iter().enumerate().rev() {
        by_content.entry((d.id, class(d.mode))).or_default().push(i);
    }
    added
        .iter()
        .enumerate()
        .filter_map(|(a, add)| {
            let d = by_content.get_mut(&(add.id, class(add.mode)))?.pop()?;
            Some((d, a))
        })
        .collect()
}

/// Pairs remaining files whose content is at least 50% the same, best matches first,
/// within the limits in the module documentation.
fn similar_pairs(
    gix: &gix::Repository,
    deleted: &[Candidate<'_>],
    rest_del: &[usize],
    added: &[Candidate<'_>],
    rest_add: &[usize],
) -> Result<Vec<(usize, usize)>> {
    if rest_del.is_empty()
        || rest_add.is_empty()
        || rest_del.len().saturating_mul(rest_add.len()) > MAX_RENAME_PAIRS
    {
        return Ok(Vec::new());
    }
    let sized = |side: &[Candidate<'_>], rest: &[usize]| -> Result<Vec<(usize, u64)>> {
        let mut out = Vec::new();
        for &i in rest {
            let size = gix
                .find_header(side[i].id)
                .map_err(|e| read_error("Could not read a changed file.", e))?
                .size();
            if size <= MAX_DIFF_BYTES {
                out.push((i, size));
            }
        }
        Ok(out)
    };
    let del_sizes = sized(deleted, rest_del)?;
    let add_sizes = sized(added, rest_add)?;
    // Only pairs whose sizes allow 50% similarity: the smaller is at least half the larger.
    let mut candidates = Vec::new();
    for &(d, d_size) in &del_sizes {
        for &(a, a_size) in &add_sizes {
            // A symbolic link is renamed only when exact, as in Git.
            if class(deleted[d].mode) == EntryKind::Blob
                && class(added[a].mode) == EntryKind::Blob
                && 2 * d_size.min(a_size) >= d_size.max(a_size)
            {
                candidates.push((d, a, d_size.max(a_size)));
            }
        }
    }
    if candidates.is_empty() {
        return Ok(Vec::new());
    }
    let mut del_used = vec![false; deleted.len()];
    let mut add_used = vec![false; added.len()];
    for &(d, a, _) in &candidates {
        del_used[d] = true;
        add_used[a] = true;
    }
    let total: u64 = del_sizes
        .iter()
        .filter(|(d, _)| del_used[*d])
        .chain(add_sizes.iter().filter(|(a, _)| add_used[*a]))
        .map(|(_, size)| size)
        .sum();
    if total > MAX_RENAME_BYTES {
        return Ok(Vec::new());
    }

    let load = |side: &[Candidate<'_>], used: &[bool]| -> Result<Vec<Option<Vec<u8>>>> {
        let mut out = Vec::with_capacity(side.len());
        for (i, c) in side.iter().enumerate() {
            out.push(if used[i] {
                let mut blob = gix
                    .find_blob(c.id)
                    .map_err(|e| read_error("Could not read a changed file.", e))?;
                Some(std::mem::take(&mut blob.data))
            } else {
                None
            });
        }
        Ok(out)
    };
    let del_data = load(deleted, &del_used)?;
    let add_data = load(added, &add_used)?;
    let del_chunks: Vec<_> = del_data.iter().map(|d| d.as_deref().map(chunks)).collect();
    let add_chunks: Vec<_> = add_data.iter().map(|d| d.as_deref().map(chunks)).collect();
    let lookups: u64 = candidates
        .iter()
        .map(|&(d, a, _)| {
            let (dc, ac) = (del_chunks[d].as_ref(), add_chunks[a].as_ref());
            dc.map_or(0, HashMap::len).min(ac.map_or(0, HashMap::len)) as u64
        })
        .sum();
    if lookups > MAX_RENAME_LOOKUPS {
        return Ok(Vec::new());
    }

    let mut scored: Vec<(u64, usize, usize)> = candidates
        .iter()
        .filter_map(|&(d, a, larger)| {
            let common = common_bytes(del_chunks[d].as_ref()?, add_chunks[a].as_ref()?);
            (common * 100 >= MIN_SIMILARITY_PERCENT * larger)
                .then(|| (common * 1000 / larger, d, a))
        })
        .collect();
    // Best score first; ties in path order, so the result does not depend on hashing.
    scored.sort_by(|x, y| y.0.cmp(&x.0).then(x.2.cmp(&y.2)).then(x.1.cmp(&y.1)));
    let mut del_taken = vec![false; deleted.len()];
    let mut add_taken = vec![false; added.len()];
    let mut pairs = Vec::new();
    for (_, d, a) in scored {
        if !del_taken[d] && !add_taken[a] {
            del_taken[d] = true;
            add_taken[a] = true;
            pairs.push((d, a));
        }
    }
    Ok(pairs)
}

/// A chunk of content: its bytes up to its line end, and whether it ends a line.
type Chunk<'a> = (&'a [u8], bool);

/// How many bytes of each distinct chunk `data` holds. In text (no NUL in the first 8000
/// bytes, Git's test, `diff::is_binary`), a CR right before a LF is not counted and not
/// part of the chunk, as Git does, so a file whose line endings changed still matches.
fn chunks(data: &[u8]) -> HashMap<Chunk<'_>, u64> {
    let text = !super::diff::is_binary(data);
    let mut out: HashMap<Chunk<'_>, u64> = HashMap::new();
    let mut rest = data;
    while !rest.is_empty() {
        let (mut len, mut counted) = (0, 0u64);
        while len < rest.len() && counted < CHUNK_BYTES as u64 {
            let byte = rest[len];
            len += 1;
            if text && byte == b'\r' && rest.get(len) == Some(&b'\n') {
                continue;
            }
            counted += 1;
            if byte == b'\n' {
                break;
            }
        }
        let (chunk, tail) = rest.split_at(len);
        let key = match chunk.strip_suffix(b"\n") {
            Some(body) if text => (body.strip_suffix(b"\r").unwrap_or(body), true),
            Some(body) => (body, true),
            None => (chunk, false),
        };
        *out.entry(key).or_default() += counted;
        rest = tail;
    }
    out
}

/// Bytes the two contents have in common, chunk by chunk.
fn common_bytes(a: &HashMap<Chunk<'_>, u64>, b: &HashMap<Chunk<'_>, u64>) -> u64 {
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    small
        .iter()
        .filter_map(|(chunk, n)| large.get(chunk).map(|m| (*n).min(*m)))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_end_at_newlines_or_64_bytes() {
        let data = [b"ab\n".as_slice(), &[b'x'; 70], b"\nab\n"].concat();
        let c = chunks(&data);
        assert_eq!(c[&(b"ab".as_slice(), true)], 6);
        assert_eq!(c[&([b'x'; 64].as_slice(), false)], 64);
        assert_eq!(c[&(b"xxxxxx".as_slice(), true)], 7);
    }

    #[test]
    fn a_cr_before_a_lf_is_not_counted_in_text() {
        let line = [&[b'y'; 63][..], b"\r\n"].concat();
        let c = chunks(&line);
        assert_eq!(c[&([b'y'; 63].as_slice(), true)], 64);
        assert_eq!(c, chunks(&[&[b'y'; 63][..], b"\n"].concat()));
        // Not in binary content.
        let binary = chunks(b"\0a\r\n");
        assert_eq!(binary[&(b"\0a\r".as_slice(), true)], 4);
    }

    #[test]
    fn common_bytes_counts_shared_content_once() {
        let a = chunks(b"one\ntwo\ntwo\n");
        let b = chunks(b"two\nthree\n");
        assert_eq!(common_bytes(&a, &b), 4);
    }
}

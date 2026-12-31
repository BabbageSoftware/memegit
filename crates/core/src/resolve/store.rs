//! What automatic resolution keeps under the git directory, `perseus/auto-resolve/`:
//! for each file it wrote, the file's bytes from before (`<hash of the path>.orig`), and
//! one record (`record.json`) of the paths written, a hash of what was written and what
//! was kept, for the stop of the operation it was written at.
//!
//! The record is untrusted input: one that cannot be read or parsed is an empty one, one
//! of another stop is an empty one, and a path in it is acted on only when it is, byte for
//! byte, a conflicted path the core has just listed (the callers check). The names of the
//! saved files come from a hash of the path, never from the record.
//!
//! The saved bytes are what puts a file's conflict back before it is accepted
//! (`RepoWriter::auto_put_back`). The run that writes the files, and putting a conflict
//! back, take the write turn without filing a step, so neither is on the undo timeline.
//! Accepting a file files a mark resolved step, which stays undoable while the operation
//! is stopped. Marking a file resolved (by Accept or by hand) or taking a side leaves its
//! entry and saved bytes here: undo of that step puts the staging area back (and, for a
//! side taken, the file's bytes), the file is conflicted again, and, while it still holds
//! what was written, it is listed again with its conflict to put back.
//!
//! What removes an entry and its saved bytes: putting the conflict back, and a run that
//! finds the entry of another conflict or changed since. Everything goes with the stop
//! (`tidy`), once the app acts after it: at the start of each run, after a continue,
//! skip or abort, and after any other step that is not one of the staging kinds, once
//! the operation ended (in the app or outside it) or moved to another stop. A write that
//! files no step (a save from the conflict editor, putting a conflict back) does not
//! tidy. Until then a record of another stop reads as empty (`load`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::pure::Kept;
use crate::Repo;

/// The folder, under the git directory.
const DIR: &str = "perseus/auto-resolve";
/// The folder the app used before its rename (memegit, up to 0.2.5), under the git
/// directory: read in place of [`DIR`] while that one is absent ([`dir`]).
const OLD_DIR: &str = "memegit/auto-resolve";
/// The record's file name, in the folder.
const RECORD: &str = "record.json";
/// The largest record read: far above 200 entries of names and kept lists.
const MAX_RECORD_BYTES: u64 = 8 * 1024 * 1024;

/// The files written at one stop.
#[derive(Serialize, Deserialize, Default, Debug)]
pub(crate) struct Record {
    /// [`stop_id`] of the stop the files were written at.
    pub(crate) stop: String,
    /// An entry that does not read is dropped, not the whole record (and is gone from the
    /// next record written).
    #[serde(deserialize_with = "readable_entries")]
    pub(crate) files: Vec<Entry>,
}

/// The entries of a record that read; the others dropped.
fn readable_entries<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Entry>, D::Error> {
    let raw: Vec<serde_json::Value> = Deserialize::deserialize(d)?;
    Ok(raw
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// One file written.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub(crate) struct Entry {
    /// The repository-relative path written; acted on only as the file's header says.
    pub(crate) path: String,
    /// The three stages' blob ids (base, ours, theirs) of the conflict it was written for:
    /// an entry whose ids are not the index's now belongs to another conflict and is never
    /// used; a run or a put back that meets it removes it.
    pub(crate) stages: [Option<String>; 3],
    /// [`hash`] of the bytes written.
    pub(crate) written: String,
    /// What the resolution kept, as the run reported it.
    pub(crate) kept: Vec<Kept>,
    /// The parents to check (the library's sibling advisory); empty when none.
    #[serde(default)]
    pub(crate) check: Vec<String>,
}

impl Record {
    /// The entry for `path`, compared byte for byte, if there is one.
    pub(crate) fn entry(&self, path: &str) -> Option<&Entry> {
        self.files.iter().find(|e| e.path == path)
    }
}

/// The folder, under this repository's git directory: [`DIR`]; while nothing is there, the
/// folder the app kept before its rename ([`OLD_DIR`]) when it is a folder (each of its two
/// names, not a link), so a stop resolved automatically by memegit 0.2.2 can still be
/// accepted or put back. Its record is read as untrusted as the new one's ([`load`]), and
/// everything that stop keeps stays in that folder until it goes with the stop.
fn dir(repo: &Repo) -> PathBuf {
    let git = repo.git_dir();
    let new = git.join(DIR);
    if std::fs::symlink_metadata(&new).is_err() {
        let real_folder = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
        let old = git.join(OLD_DIR);
        if old.parent().is_some_and(real_folder) && real_folder(&old) {
            return old;
        }
    }
    new
}

/// The saved bytes of `path`.
fn original_path(repo: &Repo, path: &str) -> PathBuf {
    dir(repo).join(format!("{}.orig", hash(path.as_bytes())))
}

/// A hash of `bytes` (Git's blob id of them), as hex.
pub(crate) fn hash(bytes: &[u8]) -> String {
    gix::objs::compute_hash(gix::hash::Kind::Sha1, gix::object::Kind::Blob, bytes)
        .map(|id| id.to_string())
        // Hashing bytes in memory does not fail; should it, nothing matches it.
        .unwrap_or_default()
}

/// What tells this stop of the operation in progress from any other: the operation,
/// HEAD, Git's record of how far it is, and the commit being merged.
pub(crate) fn stop_id(repo: &Repo) -> String {
    let git = repo.git_dir();
    let mut bytes = Vec::new();
    let op = crate::read::status::in_progress(git);
    bytes.extend_from_slice(format!("{op:?}\n").as_bytes());
    let parts = crate::write::conflict_ops::stop_identity(repo)
        .into_iter()
        .chain([std::fs::read(git.join("MERGE_HEAD")).ok()]);
    for part in parts {
        match part {
            Some(p) => {
                bytes.extend_from_slice(hash(&p).as_bytes());
                bytes.push(b'\n');
            }
            None => bytes.extend_from_slice(b"-\n"),
        }
    }
    hash(&bytes)
}

/// The record of this stop: empty when there is none, it cannot be read or parsed, or it
/// is of another stop.
pub(crate) fn load(repo: &Repo) -> Record {
    let file = dir(repo).join(RECORD);
    let read = || -> Option<Record> {
        let opened = crate::platform::open_no_follow(&file).ok()?;
        let meta = opened.metadata().ok()?;
        if !meta.is_file() || meta.len() > MAX_RECORD_BYTES {
            return None;
        }
        serde_json::from_reader(std::io::Read::take(opened, MAX_RECORD_BYTES)).ok()
    };
    match read() {
        Some(record) if record.stop == stop_id(repo) => record,
        _ => Record::default(),
    }
}

/// Whether a folder of automatic resolution is there at all (one cheap look).
pub(crate) fn exists(repo: &Repo) -> bool {
    dir(repo).exists()
}

/// Writes `record` (as a new file renamed over the old one).
pub(crate) fn persist(repo: &Repo, record: &Record) -> std::io::Result<()> {
    let dir = dir(repo);
    std::fs::create_dir_all(&dir)?;
    let bytes = serde_json::to_vec(record).map_err(std::io::Error::other)?;
    write_new(&dir.join(RECORD), &bytes)
}

/// Saves `bytes` as what `path` held before it was written.
pub(crate) fn save_original(repo: &Repo, path: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir(repo))?;
    write_new(&original_path(repo, path), bytes)
}

/// What `path` held before it was written, if it was saved.
pub(crate) fn original(repo: &Repo, path: &str) -> Option<Vec<u8>> {
    let opened = crate::platform::open_no_follow(&original_path(repo, path)).ok()?;
    if !opened.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut &opened, &mut bytes).ok()?;
    Some(bytes)
}

/// Removes the saved bytes of `path`.
pub(crate) fn drop_original(repo: &Repo, path: &str) {
    let _ = std::fs::remove_file(original_path(repo, path));
}

/// Drops `path` from the record and its saved bytes; the folder goes with the last one.
pub(crate) fn forget(repo: &Repo, path: &str) {
    if !exists(repo) {
        return;
    }
    let mut record = load(repo);
    record.files.retain(|e| e.path != path);
    let _ = std::fs::remove_file(original_path(repo, path));
    if record.files.is_empty() {
        remove_all(repo);
    } else {
        let _ = persist(repo, &record);
    }
}

/// Removes the folder and everything in it.
pub(crate) fn remove_all(repo: &Repo) {
    let _ = std::fs::remove_dir_all(dir(repo));
}

/// Removes what no longer belongs to the operation in progress: everything, when no
/// operation is in progress or the record is of another stop (or cannot be read).
pub(crate) fn tidy(repo: &Repo) {
    if !exists(repo) {
        return;
    }
    if crate::read::status::in_progress(repo.git_dir()).is_none() || load(repo).files.is_empty() {
        remove_all(repo);
    }
}

/// Writes `bytes` to a new, randomly named file beside `target` (created only if nothing
/// has that name, a symbolic link included), syncs it to the disk, then renames it over
/// `target`: the saved bytes and the record are on the disk before the working file is
/// replaced.
fn write_new(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = target.parent().unwrap_or(Path::new("."));
    let (temp, mut file) = crate::write::conflict_ops::create_temp(dir)?;
    let result = std::io::Write::write_all(&mut file, bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&temp, target));
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

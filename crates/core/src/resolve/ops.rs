//! Automatic resolution on the repository: the run that writes the files it can resolve
//! ([`RepoWriter::auto_resolve`]), the read of the files resolved and not yet accepted
//! ([`auto_resolved`]), and putting a file's conflict back ([`RepoWriter::auto_put_back`]).
//! Accepting a file is [`RepoWriter::conflict_mark_resolved`], which also drops its record
//! and saved bytes.
//!
//! The writes hold one write turn each, like the other conflict operations; paths come
//! from the index, and a path from the interface is acted on only when it is, byte for
//! byte, a conflicted path just listed. Files are written with the same safe write as a
//! save from the conflict editor (a new file renamed over the old, only while the file
//! still holds what was read at the start of its turn).

use std::time::{Duration, Instant};

use gix::index::entry::{Mode, Stage};
use serde::Serialize;

use super::pure::{self, Kept, LeftReason, MAX_SIDE_BYTES, Verdict};
use super::store::{self, Entry};
use crate::read::diff::{MAX_DIFF_BYTES, TreeEntry, tree_entry_at};
use crate::write::conflict_ops::{save_file, stages_now};
use crate::write::history_ops::refused;
use crate::write::{RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result};

/// At most this many files are tried in one run; the rest stay for the person.
pub const MAX_FILES: usize = 200;
/// A run stops trying files after this long; the rest stay for the person.
pub const TIME_LIMIT: Duration = Duration::from_secs(5);

/// What one run did.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct AutoResolveRun {
    /// Every conflicted file the run looked at, in the index's order.
    pub files: Vec<AutoFile>,
    /// How many of them it resolved.
    pub resolved: u32,
}

/// What a run did with one conflicted file.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct AutoFile {
    pub path: String,
    pub outcome: AutoOutcome,
}

#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum AutoOutcome {
    /// Written; still conflicted in the index until accepted.
    Resolved { kept: Vec<Kept> },
    /// Tried and left exactly as Git wrote it.
    Left { reason: LeftReason },
    /// Not tried.
    NotTried { why: NotTried },
}

/// Why a conflicted file was not tried.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotTried {
    /// Not changed or added on both sides (deleted on one side, say).
    NotBothChanged,
    /// A version is not a regular file (a symbolic link, a submodule), or the working
    /// tree holds no regular file there inside the repository.
    NotAFile,
    /// Resolved automatically earlier at this stop.
    AlreadyResolved,
    /// The file changed while it was being resolved; it is left as it is.
    Changed,
    /// The run's limit of [`MAX_FILES`] files was reached.
    OverLimit,
    /// Its bytes from before could not be kept, so it was not written.
    NotKept,
}

/// A file resolved automatically and not yet accepted.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct AutoResolved {
    pub path: String,
    pub kept: Vec<Kept>,
}

/// What putting a conflict back did.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum PutBack {
    /// The file holds its bytes from before the resolution again.
    Done,
    /// The file changed since it was resolved; nothing was changed. Asked again with
    /// `even_if_changed`, it is put back anyway.
    Changed,
}

impl RepoWriter {
    /// Resolves what it can of the conflicted files of the stopped operation: `paths`
    /// (each acted on only when it is, byte for byte, a conflicted path listed now), or
    /// every conflicted file when `None`.
    ///
    /// A file is tried when the index holds it as changed or added on both sides, every
    /// version is a regular file, the working tree holds a regular file there reached
    /// through no symbolic link, and it was not resolved automatically earlier at this
    /// stop; the three versions are read from the index's stages in-process and merged by
    /// [`pure::resolve_within`] on the blocking pool. A resolved file is written only
    /// while it still holds what was read at the start (its bytes are saved first, under
    /// the git directory); it stays conflicted in the index until accepted. At most
    /// [`MAX_FILES`] files and [`TIME_LIMIT`]; the library's parse cache is emptied at the
    /// end. One line in the operation log, with counts.
    ///
    /// Refused when no merge, rebase, cherry-pick or revert is in progress.
    pub async fn auto_resolve(&self, paths: Option<Vec<String>>) -> Result<AutoResolveRun> {
        let turn = self.turn().await?;
        let repo = turn.repo().clone();
        let (max_files, time_limit) = limits(&repo);
        let run = blocking(&turn, move || run(&repo, paths, max_files, time_limit)).await?;
        let words = format!(
            "Resolved {} of {} conflicted files automatically; none is accepted yet.",
            run.resolved,
            run.files.len()
        );
        turn.log_line(&words, Some(0), "", false).await;
        Ok(run)
    }

    /// Puts the conflict of `path` back: the file gets its bytes from before it was
    /// resolved automatically, and its record goes. When the file changed since it was
    /// resolved and `even_if_changed` is false, nothing is changed and the answer is
    /// [`PutBack::Changed`].
    ///
    /// Refused when `path` is not, byte for byte, a conflicted path resolved
    /// automatically at this stop.
    pub async fn auto_put_back(&self, path: &str, even_if_changed: bool) -> Result<PutBack> {
        let turn = self.turn().await?;
        let repo = turn.repo().clone();
        let path = path.to_owned();
        blocking(&turn, move || put_back(&repo, &path, even_if_changed)).await
    }
}

/// The files resolved automatically and not yet accepted: recorded at this stop, still
/// conflicted in the index, and still holding the bytes written. A read: nothing is
/// written or removed. Cheap when nothing was resolved (one look for the folder).
pub fn auto_resolved(repo: &Repo) -> Result<Vec<AutoResolved>> {
    if !store::exists(repo) || crate::read::status::in_progress(repo.git_dir()).is_none() {
        return Ok(Vec::new());
    }
    let record = store::load(repo);
    if record.files.is_empty() {
        return Ok(Vec::new());
    }
    let conflicted = conflicted_paths(repo)?;
    Ok(record
        .files
        .into_iter()
        .filter(|e| conflicted.contains(&e.path))
        .filter(|e| working_bytes(repo, &e.path).is_some_and(|b| store::hash(&b) == e.written))
        .map(|e| AutoResolved {
            path: e.path,
            kept: e.kept,
        })
        .collect())
}

/// The conflicted paths of the index now, each once, in the index's order (paths that
/// are not UTF-8 left out: the interface cannot name them back).
fn conflicted_paths(repo: &Repo) -> Result<Vec<String>> {
    let gix = repo.gix_for_read()?;
    if !gix.index_path().exists() {
        return Ok(Vec::new());
    }
    let index = gix.open_index().map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read the index.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
    })?;
    let mut paths: Vec<String> = Vec::new();
    for entry in index.entries() {
        if entry.stage() == Stage::Unconflicted {
            continue;
        }
        let Ok(path) = std::str::from_utf8(entry.path(&index)) else {
            continue;
        };
        if paths.last().map(String::as_str) != Some(path) {
            paths.push(path.to_owned());
        }
    }
    Ok(paths)
}

/// The working tree's regular file at `path`, read without following a symbolic link;
/// `None` when there is none (or it is larger than the reading limit).
fn working_bytes(repo: &Repo, path: &str) -> Option<Vec<u8>> {
    if !matches!(tree_entry_at(repo.workdir(), path), Ok(TreeEntry::Found(m)) if m.is_file()) {
        return None;
    }
    let full = repo.resolve_inside(path).ok()?;
    let opened = crate::platform::open_no_follow(&full).ok()?;
    let meta = opened.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_DIFF_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(
        &mut std::io::Read::take(&opened, MAX_DIFF_BYTES),
        &mut bytes,
    )
    .ok()?;
    Some(bytes)
}

/// The run, in one write turn, on the blocking pool.
fn run(
    repo: &Repo,
    paths: Option<Vec<String>>,
    max_files: usize,
    time_limit: Duration,
) -> Result<AutoResolveRun> {
    // A folder left by an operation that ended elsewhere (a terminal) goes first.
    store::tidy(repo);
    if crate::read::status::in_progress(repo.git_dir()).is_none() {
        return Err(refused(
            "Conflicts are resolved automatically only while a merge, rebase, cherry-pick or \
             revert is stopped.",
        ));
    }
    let conflicted = conflicted_paths(repo)?;
    let wanted: Vec<String> = match paths {
        None => conflicted,
        Some(asked) => conflicted
            .into_iter()
            .filter(|c| asked.iter().any(|a| a == c))
            .collect(),
    };
    let mut record = store::load(repo);
    record.stop = store::stop_id(repo);
    let deadline = Instant::now() + time_limit;
    let expired = move || Instant::now() >= deadline;
    let gix = repo.gix_for_read()?;
    let mut files = Vec::new();
    let mut tried = 0;
    let mut called = false;
    for path in wanted {
        let outcome = if record.entry(&path).is_some() {
            AutoOutcome::NotTried {
                why: NotTried::AlreadyResolved,
            }
        } else if tried >= max_files {
            AutoOutcome::NotTried {
                why: NotTried::OverLimit,
            }
        } else if expired() {
            AutoOutcome::Left {
                reason: LeftReason::OutOfTime,
            }
        } else {
            match candidate(repo, &gix, &path) {
                Err(why) => AutoOutcome::NotTried { why },
                Ok(Candidate::TooLarge) => {
                    tried += 1;
                    AutoOutcome::Left {
                        reason: LeftReason::TooLarge,
                    }
                }
                Ok(Candidate::Versions { start, sides }) => {
                    tried += 1;
                    called = true;
                    let [b, o, t] = &sides;
                    match pure::resolve_within(b, o, t, &path, &expired) {
                        Verdict::Left { reason } => AutoOutcome::Left { reason },
                        Verdict::Resolved { text, kept, .. } => {
                            write(repo, &mut record, &path, &start, &text, kept)
                        }
                    }
                }
            }
        };
        files.push(AutoFile { path, outcome });
    }
    if called {
        pure::clear_cache();
    }
    if record.files.is_empty() {
        store::remove_all(repo);
    }
    let resolved = files
        .iter()
        .filter(|f| matches!(f.outcome, AutoOutcome::Resolved { .. }))
        .count() as u32;
    Ok(AutoResolveRun { files, resolved })
}

/// A conflicted file that may be tried.
enum Candidate {
    /// A version is larger than [`MAX_SIDE_BYTES`] (seen in its header; not read).
    TooLarge,
    /// The working file's bytes now, and the base, ours and theirs versions (base empty
    /// for a file added on both sides).
    Versions { start: Vec<u8>, sides: [Vec<u8>; 3] },
}

/// Whether `path` is tried, per the design's "Which files", and its versions.
fn candidate(
    repo: &Repo,
    gix: &gix::Repository,
    path: &str,
) -> std::result::Result<Candidate, NotTried> {
    let [base, ours, theirs] = stages_now(repo, path).map_err(|_| NotTried::NotAFile)?;
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return Err(NotTried::NotBothChanged);
    };
    let regular = |mode: Mode| mode == Mode::FILE || mode == Mode::FILE_EXECUTABLE;
    if !regular(ours.mode) || !regular(theirs.mode) || base.is_some_and(|b| !regular(b.mode)) {
        return Err(NotTried::NotAFile);
    }
    let start = working_bytes(repo, path).ok_or(NotTried::NotAFile)?;
    let ids = [base.map(|b| b.id), Some(ours.id), Some(theirs.id)];
    for id in ids.iter().flatten() {
        let size = gix.find_header(*id).map_err(|_| NotTried::NotAFile)?.size();
        if size > MAX_SIDE_BYTES as u64 {
            return Ok(Candidate::TooLarge);
        }
    }
    let read = |id: Option<gix::ObjectId>| -> std::result::Result<Vec<u8>, NotTried> {
        match id {
            None => Ok(Vec::new()),
            Some(id) => gix
                .find_blob(id)
                .map(|mut blob| std::mem::take(&mut blob.data))
                .map_err(|_| NotTried::NotAFile),
        }
    };
    let sides = [read(ids[0])?, read(ids[1])?, read(ids[2])?];
    Ok(Candidate::Versions { start, sides })
}

/// Writes the resolution `text` over `path`, which held `start` when the run read it:
/// its bytes are saved and recorded first; on any failure the record and the saved bytes
/// of it go again and the file is as it was.
fn write(
    repo: &Repo,
    record: &mut store::Record,
    path: &str,
    start: &[u8],
    text: &str,
    kept: Vec<Kept>,
) -> AutoOutcome {
    let not_tried = |why| AutoOutcome::NotTried { why };
    record.files.push(Entry {
        path: path.to_owned(),
        written: store::hash(text.as_bytes()),
        kept: kept.clone(),
    });
    let undo = |record: &mut store::Record| {
        record.files.retain(|e| e.path != path);
        store::drop_original(repo, path);
        if record.files.is_empty() {
            store::remove_all(repo);
        } else {
            let _ = store::persist(repo, record);
        }
    };
    if store::save_original(repo, path, start).is_err() || store::persist(repo, record).is_err() {
        undo(record);
        return not_tried(NotTried::NotKept);
    }
    match save_file(repo, path, text.as_bytes(), Some(start), true) {
        Ok(()) => AutoOutcome::Resolved { kept },
        Err(e) => {
            undo(record);
            not_tried(if e.kind == ErrorKind::FileChanged {
                NotTried::Changed
            } else {
                NotTried::NotAFile
            })
        }
    }
}

/// [`RepoWriter::auto_put_back`], in its write turn.
fn put_back(repo: &Repo, path: &str, even_if_changed: bool) -> Result<PutBack> {
    repo.check_relative(path)?;
    let nothing = || {
        refused(format!(
            "{path:?} was not resolved automatically, so there is no conflict to put back."
        ))
    };
    let record = store::load(repo);
    let Some(entry) = record.entry(path) else {
        return Err(nothing());
    };
    if stages_now(repo, path)?.iter().all(Option::is_none) {
        return Err(nothing());
    }
    let Some(saved) = store::original(repo, path) else {
        return Err(CoreError::new(
            ErrorKind::Io,
            format!(
                "{path:?} cannot be put back: its content from before it was resolved \
                 automatically was not found."
            ),
        ));
    };
    let now = working_bytes(repo, path);
    let unchanged = now
        .as_deref()
        .is_some_and(|b| store::hash(b) == entry.written);
    if !unchanged && !even_if_changed {
        return Ok(PutBack::Changed);
    }
    save_file(repo, path, &saved, now.as_deref(), true)?;
    store::forget(repo, path);
    Ok(PutBack::Done)
}

/// Drops what automatic resolution kept for `path` (accepted, or resolved by hand), in the
/// write turn that resolved it.
pub(crate) fn forget(repo: &Repo, path: &str) {
    store::forget(repo, path);
}

/// Removes what automatic resolution kept once it no longer belongs to the operation in
/// progress (it ended, or moved to another stop), in the write turn that ended it.
pub(crate) fn tidy(repo: &Repo) {
    store::tidy(repo);
}

/// Runs `work` on the blocking pool while `_turn` is held.
async fn blocking<T: Send + 'static>(
    _turn: &WriteTurn<'_>,
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Resolving conflicts automatically stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
        })?
}

/// The run's limits: [`MAX_FILES`] and [`TIME_LIMIT`], or a test's.
fn limits(repo: &Repo) -> (usize, Duration) {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(limits) = hooks::limits(repo.git_dir()) {
        return limits;
    }
    let _ = repo;
    (MAX_FILES, TIME_LIMIT)
}

/// Test-only: other limits for the runs of one repository.
#[cfg(any(test, feature = "test-support"))]
pub mod hooks {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Duration;

    static LIMITS: Mutex<Vec<(PathBuf, usize, Duration)>> = Mutex::new(Vec::new());

    /// From now on, runs in the repository whose git directory is `git_dir` try at most
    /// `files` files and stop after `time`.
    pub fn set_limits(git_dir: &Path, files: usize, time: Duration) {
        LIMITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((git_dir.to_path_buf(), files, time));
    }

    pub(super) fn limits(git_dir: &Path) -> Option<(usize, Duration)> {
        LIMITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .rev()
            .find(|(dir, ..)| dir == git_dir)
            .map(|(_, files, time)| (*files, *time))
    }
}

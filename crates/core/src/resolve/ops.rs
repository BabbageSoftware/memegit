//! Automatic resolution on the repository: the run that writes the files it can resolve
//! ([`RepoWriter::auto_resolve`]), the read of the files resolved and not yet accepted
//! ([`auto_resolved`]), accepting them after checking they are still what was written
//! ([`RepoWriter::auto_accept`]), and putting a file's conflict back
//! ([`RepoWriter::auto_put_back`]).
//!
//! The writes hold one write turn each, like the other conflict operations; paths come
//! from the index, and a path from the interface is acted on only when it is, byte for
//! byte, a conflicted path just listed. Files are written with the same safe write as a
//! save from the conflict editor (a new file renamed over the old, only while the file
//! still holds the bytes read from it earlier in the same turn: one turn covers a whole
//! run, which reads each file when it reaches it; a put back reads the file just before
//! its write, and checks nothing when it goes ahead, with `even_if_changed`, over a file
//! it could not read).
//!
//! What is never written: a file Git converts when it writes it to the working tree
//! (line endings, an encoding, a filter: the merged text is in the stored form), a file
//! Git does not merge as text, a generated file, and a file whose working bytes are not
//! exactly what Git's own merge of the three versions leaves (changed after the conflict).
//! Git is asked each of these (`git check-attr`, `git cat-file --filters`,
//! `git merge-file`), unlogged, in the run's turn.

use std::time::{Duration, Instant};

use gix::index::entry::{Mode, Stage};
use serde::Serialize;

use super::pure::{self, Kept, LeftReason, MAX_SIDE_BYTES, Verdict};
use super::store::{self, Entry};
use crate::read::diff::{MAX_DIFF_BYTES, TreeEntry, tree_entry_at};
use crate::write::conflict_ops::{StageEntry, mark_resolved_in, save_file_as, stages_now};
use crate::write::history_ops::refused;
use crate::write::runner::{GitCmd, Prompts};
use crate::write::{RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result};

/// At most this many files are tried in one run; the rest stay for the person.
pub const MAX_FILES: usize = 200;
/// A run starts no new file after this long; the rest stay for the person. The limit is
/// soft: a file already being merged when it passes runs to its end (the library cannot
/// be stopped part way), and is then left as out of time.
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
    /// The conflicted file's repository-relative path, as the index lists it (repository text).
    pub path: String,
    /// What the run did with it.
    pub outcome: AutoOutcome,
}

/// What a run did with one conflicted file: written, left, not tried, or failed.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum AutoOutcome {
    /// Written; still conflicted in the index until accepted. `check`: the parents where
    /// both sides changed members side by side (the person checks they fit together).
    Resolved {
        /// What was kept, and from which side.
        kept: Vec<Kept>,
        /// The parents to check (see the variant's comment); empty when none.
        check: Vec<String>,
    },
    /// Not written: the run leaves the working file as it is, which is what Git wrote at the
    /// stop unless it was changed since (`ChangedAfterConflict` is that change, found).
    /// `reason` says why: the first rule that failed, or why the file was not merged, among
    /// them its name, kind, size, text, attributes or working bytes, or a reason that leaves
    /// every later file too (a conflicted `.gitattributes`, a Git older than 2.43, the run's
    /// time limit).
    Left {
        /// The first rule that failed, or why the file was not merged (see the variant).
        reason: LeftReason,
    },
    /// Not written, and left as it is: not tried at all (`NotBothChanged`, `NotAFile`,
    /// `AlreadyResolved`, `OverLimit`, a cancel the run saw before or during the file's Git
    /// commands), or merged and then not written (`Changed`, `ReadOnly`, a cancel seen just
    /// before the write).
    NotTried {
        /// Why it was not tried, or not written once merged.
        why: NotTried,
    },
    /// Something failed (the index, the disk, a Git command): left as it was. `message`
    /// says what, in the app's words.
    Failed {
        /// What failed, in the app's words.
        message: String,
    },
}

/// Why a conflicted file was not tried, or, once merged, not written.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum NotTried {
    /// Not changed or added on both sides (deleted on one side, say).
    NotBothChanged,
    /// A version is not a regular file (a symbolic link, a submodule), or the working
    /// tree holds no regular file there inside the repository.
    NotAFile,
    /// Resolved automatically earlier at this stop, and still as written.
    AlreadyResolved,
    /// The file changed while it was being resolved; it is left as it is.
    Changed,
    /// The run's limit of [`MAX_FILES`] files was reached.
    OverLimit,
    /// The working file is read-only.
    ReadOnly,
    /// The run was cancelled before this file was resolved.
    Cancelled,
}

/// A file resolved automatically and not yet accepted.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct AutoResolved {
    /// The file's repository-relative path, as the index lists it.
    pub path: String,
    /// What the resolution kept, as the run reported it.
    pub kept: Vec<Kept>,
    /// The parents to check (see [`AutoOutcome::Resolved`]); a file with any is not
    /// accepted with the others, only on its own.
    pub check: Vec<String>,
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

/// What accepting did, each path in its true group.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug, Default)]
pub struct AutoAccept {
    /// Marked resolved.
    pub accepted: Vec<String>,
    /// Not accepted: changed since it was resolved automatically, recorded for another
    /// conflict, or not resolved automatically at all ([`ACCEPT_REFUSED`]).
    pub changed: Vec<String>,
    /// Not accepted: no longer in conflict ([`NOT_CONFLICTED`]).
    pub not_conflicted: Vec<String>,
    /// Not accepted: something failed, said in the app's words.
    pub failed: Vec<AcceptFailed>,
}

/// A path whose accept failed, and why.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct AcceptFailed {
    /// The path whose accept failed.
    pub path: String,
    /// Why, in the app's words.
    pub message: String,
}

/// The words of an accept refused because the file changed since it was resolved.
pub const ACCEPT_REFUSED: &str =
    "The file changed since it was resolved automatically. Open it and check it.";
/// The words of an accept refused because the file is no longer in conflict.
pub const NOT_CONFLICTED: &str = "The file is no longer in conflict.";

impl RepoWriter {
    /// Resolves what it can of the conflicted files of the stopped operation: `paths`
    /// (each acted on only when it is, byte for byte, a conflicted path listed now), or
    /// every conflicted file when `None`.
    ///
    /// A file is tried when the index holds it as changed or added on both sides, every
    /// version is a regular file, the working tree holds a regular file there reached
    /// through no symbolic link, it was not resolved automatically earlier at this stop,
    /// Git merges it as text and writes it unconverted, and its working bytes are what
    /// Git's own merge left. The three versions are read from the index's stages
    /// in-process and merged by [`pure::resolve_within`]. A resolved file is written only
    /// while it still holds what was read at the start (its bytes are saved first, under
    /// the git directory, and synced); it stays conflicted in the index until accepted.
    /// At most [`MAX_FILES`] files and [`TIME_LIMIT`]; the library's parse cache is
    /// emptied at the end, on every way out. One line in the operation log, with counts.
    ///
    /// When the turn's token is cancelled, the file the run is on when it sees the cancel
    /// and every file after it are answered `NotTried::Cancelled` and not written; the
    /// files resolved before stay written and recorded, and the run still answers.
    ///
    /// Refused when no merge, rebase, cherry-pick or revert is in progress.
    pub async fn auto_resolve(&self, paths: Option<Vec<String>>) -> Result<AutoResolveRun> {
        let turn = self.turn().await?;
        let (max_files, time_limit) = limits(turn.repo());
        let run = {
            let _clear = ClearCache;
            run(&turn, paths, max_files, time_limit).await?
        };
        let cancelled = run.files.iter().any(|f| f.outcome == CANCELLED);
        let words = format!(
            "Resolved {} of {} conflicted files automatically{}; none is accepted yet.",
            run.resolved,
            run.files.len(),
            if cancelled {
                " before the run was cancelled"
            } else {
                ""
            }
        );
        turn.log_line(&words, Some(0), "", false).await;
        Ok(run)
    }

    /// Accepts the files resolved automatically among `paths`: each is marked resolved
    /// (the step [`RepoWriter::conflict_mark_resolved`] files) only when, inside its turn,
    /// it is still conflicted, the record of it belongs to this conflict (the index's
    /// three stages are the ones it was written for), and the working file holds exactly
    /// the bytes written. The others are not accepted, each in its true group (changed
    /// since, no longer in conflict, or failed), and nothing is staged for them; a path
    /// that is not a file resolved automatically counts as changed. A failure for one path
    /// stops nothing: the others are still tried. An accepted file's record and saved bytes
    /// stay until the stop ends: undoing its step lists it again, to accept or put back.
    pub async fn auto_accept(&self, paths: Vec<String>) -> Result<AutoAccept> {
        let mut answer = AutoAccept::default();
        for path in paths {
            let spec = crate::steps::spec::StepSpec {
                kind: crate::steps::StepKind::MarkResolved,
                args: crate::steps::spec::StepArgs::Path(path.clone()),
            };
            let checked = self
                .step(spec, async |turn| {
                    let state = written_state(turn.repo(), &path)?;
                    if state == Written::Same {
                        mark_resolved_in(turn, &path).await?;
                    }
                    Ok(state)
                })
                .await;
            match checked {
                Ok(Written::Same) => answer.accepted.push(path),
                Ok(Written::Changed) => answer.changed.push(path),
                Ok(Written::NotConflicted) => answer.not_conflicted.push(path),
                Err(e) => answer.failed.push(AcceptFailed {
                    path,
                    message: e.message,
                }),
            }
        }
        Ok(answer)
    }

    /// Puts the conflict of `path` back: the file gets its bytes from before it was
    /// resolved automatically, and its record goes. When the file changed since it was
    /// resolved and `even_if_changed` is false, nothing is changed and the answer is
    /// [`PutBack::Changed`].
    ///
    /// Refused when `path` is not, byte for byte, a conflicted path resolved
    /// automatically for this conflict.
    pub async fn auto_put_back(&self, path: &str, even_if_changed: bool) -> Result<PutBack> {
        let turn = self.turn().await?;
        let repo = turn.repo().clone();
        let path = path.to_owned();
        blocking(&turn, move || put_back(&repo, &path, even_if_changed)).await
    }
}

/// Empties the library's parse cache when dropped: on every way out of a run.
struct ClearCache;

impl Drop for ClearCache {
    fn drop(&mut self) {
        pure::clear_cache();
    }
}

/// The files resolved automatically and not yet accepted: recorded for this conflict
/// (the index's stages are the ones written for), still conflicted, and still holding
/// the bytes written. A read: nothing is written or removed. Cheap when nothing was
/// resolved (one look for the folder).
pub fn auto_resolved(repo: &Repo) -> Result<Vec<AutoResolved>> {
    if !store::exists(repo) || crate::read::status::in_progress(repo.git_dir()).is_none() {
        return Ok(Vec::new());
    }
    let record = store::load(repo);
    if record.files.is_empty() {
        return Ok(Vec::new());
    }
    let conflicted = conflicted_paths(repo)?;
    let mut list = Vec::new();
    for e in record.files {
        // One entry that cannot be checked does not fail the read of the others.
        if !conflicted.contains(&e.path) || !current(repo, &e).unwrap_or(false) {
            continue;
        }
        list.push(AutoResolved {
            path: e.path,
            kept: e.kept,
            check: e.check,
        });
    }
    Ok(list)
}

/// Whether the record entry `e` is of the conflict the index holds now and the working
/// file still holds what was written.
fn current(repo: &Repo, e: &Entry) -> Result<bool> {
    let stages = stages_now(repo, &e.path)?;
    Ok(ids(&stages) == e.stages
        && working_bytes(repo, &e.path).is_some_and(|b| store::hash(&b) == e.written))
}

/// The blob ids of three stages, as the record keeps them.
fn ids(stages: &[Option<StageEntry>; 3]) -> [Option<String>; 3] {
    stages
        .each_ref()
        .map(|s| s.as_ref().map(|s| s.id.to_string()))
}

/// What a path resolved automatically holds now, for [`RepoWriter::auto_accept`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Written {
    /// Still conflicted, recorded for this conflict, and exactly the bytes written.
    Same,
    /// Changed since, recorded for another conflict, or not recorded at all.
    Changed,
    /// No longer in conflict.
    NotConflicted,
}

/// [`RepoWriter::auto_accept`]'s check of one path, in its turn.
fn written_state(repo: &Repo, path: &str) -> Result<Written> {
    repo.check_relative(path)?;
    if stages_now(repo, path)?.iter().all(Option::is_none) {
        return Ok(Written::NotConflicted);
    }
    let record = store::load(repo);
    let Some(entry) = record.entry(path) else {
        return Ok(Written::Changed);
    };
    Ok(if current(repo, entry)? {
        Written::Same
    } else {
        Written::Changed
    })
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
        access: None,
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

/// The run, in its write turn.
async fn run(
    turn: &WriteTurn<'_>,
    paths: Option<Vec<String>>,
    max_files: usize,
    time_limit: Duration,
) -> Result<AutoResolveRun> {
    let repo = turn.repo();
    // A folder left by an operation that ended elsewhere (a terminal) goes first.
    store::tidy(repo);
    if crate::read::status::in_progress(repo.git_dir()).is_none() {
        return Err(refused(
            "Conflicts are resolved automatically only while a merge, rebase, cherry-pick or \
             revert is stopped.",
        ));
    }
    let conflicted = conflicted_paths(repo)?;
    // While a `.gitattributes` is conflicted, what decides how each file is converted and
    // merged cannot be trusted: no file is tried.
    let attributes_conflicted = conflicted
        .iter()
        .any(|p| p.rsplit('/').next() == Some(".gitattributes"));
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
    let mut files = Vec::new();
    let mut tried = 0;
    // Found once (the first `merge-file` call), then every file after is left the same way.
    let mut git_too_old = false;
    // Found once (the turn's token fired, seen here or by a file's Git command or before
    // its write), then no file after is tried.
    let mut cancelled = false;
    for path in wanted {
        cancelled |= turn.cancel().is_cancelled();
        let outcome = if cancelled {
            CANCELLED
        } else if attributes_conflicted {
            AutoOutcome::Left {
                reason: LeftReason::AttributesConflicted,
            }
        } else if git_too_old {
            AutoOutcome::Left {
                reason: LeftReason::GitTooOld,
            }
        } else if tried >= max_files {
            AutoOutcome::NotTried {
                why: NotTried::OverLimit,
            }
        } else if Instant::now() >= deadline {
            AutoOutcome::Left {
                reason: LeftReason::OutOfTime,
            }
        } else {
            match try_file(turn, &mut record, &path, deadline).await {
                Tried::No(outcome) => {
                    cancelled = outcome == CANCELLED;
                    outcome
                }
                Tried::Yes(outcome) => {
                    tried += 1;
                    git_too_old = matches!(
                        outcome,
                        AutoOutcome::Left {
                            reason: LeftReason::GitTooOld
                        }
                    );
                    outcome
                }
            }
        };
        #[cfg(any(test, feature = "test-support"))]
        hooks::cancel_if(turn, &path, hooks::CancelAt::AfterFile);
        files.push(AutoFile { path, outcome });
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

/// The outcome of a file the run reached after it was cancelled.
const CANCELLED: AutoOutcome = AutoOutcome::NotTried {
    why: NotTried::Cancelled,
};

/// Whether a file counted against the run's limit of files.
enum Tried {
    /// Not looked at past the first checks, or reached by the run's cancel.
    No(AutoOutcome),
    /// Looked at: its versions were read.
    Yes(AutoOutcome),
}

/// One conflicted file of a run.
async fn try_file(
    turn: &WriteTurn<'_>,
    record: &mut store::Record,
    path: &str,
    deadline: Instant,
) -> Tried {
    let repo = turn.repo();
    let failed = |e: CoreError| AutoOutcome::Failed { message: e.message };
    // A Git command the turn's token cancelled: the file is not tried and does not count.
    let git_failed = |e: CoreError| {
        if e.kind == ErrorKind::Cancelled {
            Tried::No(CANCELLED)
        } else {
            Tried::Yes(failed(e))
        }
    };
    let left = |reason| AutoOutcome::Left { reason };
    let stages = match stages_now(repo, path) {
        Ok(stages) => stages,
        Err(e) => return Tried::No(failed(e)),
    };
    // A record of this file: of this conflict and still as written, it is done; of
    // another conflict (or changed since), it goes and the file is tried again.
    if let Some(entry) = record.entry(path) {
        let same = ids(&stages) == entry.stages
            && working_bytes(repo, path).is_some_and(|b| store::hash(&b) == entry.written);
        if same {
            return Tried::No(AutoOutcome::NotTried {
                why: NotTried::AlreadyResolved,
            });
        }
        record.files.retain(|e| e.path != path);
        store::drop_original(repo, path);
        if let Err(e) = store::persist(repo, record) {
            return Tried::No(failed(io_failure(path, e)));
        }
    }
    // What the name alone decides (a generated file, a kind not tried), before Git is
    // asked anything.
    if let Err(reason) = pure::kind_tried(path) {
        return Tried::No(left(reason));
    }
    let (start, sides, ids) = match candidate(repo, path, &stages) {
        Err(Skip::NotTried(why)) => return Tried::No(AutoOutcome::NotTried { why }),
        Err(Skip::Failed(e)) => return Tried::No(failed(e)),
        Ok(Candidate::TooLarge) => return Tried::Yes(left(LeftReason::TooLarge)),
        Ok(Candidate::Versions { start, sides, ids }) => (start, sides, ids),
    };
    #[cfg(any(test, feature = "test-support"))]
    hooks::cancel_if(turn, path, hooks::CancelAt::BeforeGit);
    // Git's word on the file: its attributes, its conversion, its merge.
    let attributes = match attributes(turn, path).await {
        Ok(a) => a,
        Err(e) => return git_failed(e),
    };
    if let Some(reason) = attributes.leaves() {
        return Tried::Yes(left(reason));
    }
    for (id, bytes) in [(ids[1], &sides[1]), (ids[2], &sides[2])] {
        match converted(turn, path, id, bytes).await {
            Ok(false) => {}
            Ok(true) => return Tried::Yes(left(LeftReason::Converted)),
            Err(e) => return git_failed(e),
        }
    }
    match git_left(turn, ids, attributes.marker_size).await {
        Ok(Some(merged)) if same_conflict(&merged, &start, attributes.marker_size) => {}
        Ok(Some(_)) => return Tried::Yes(left(LeftReason::ChangedAfterConflict)),
        Ok(None) => return Tried::Yes(left(LeftReason::GitTooOld)),
        Err(e) => return git_failed(e),
    }
    let owned = path.to_owned();
    let cancel = turn.cancel().clone();
    let merged = tokio::task::spawn_blocking(move || {
        let [b, o, t] = &sides;
        pure::resolve_within(b, o, t, &owned, &|| {
            Instant::now() >= deadline || cancel.is_cancelled()
        })
    })
    .await;
    // A cancel that stopped the merge: the file is not tried.
    if turn.cancel().is_cancelled()
        && matches!(
            merged,
            Ok(Verdict::Left {
                reason: LeftReason::OutOfTime
            })
        )
    {
        return Tried::No(CANCELLED);
    }
    let outcome = match merged {
        Err(e) => failed(CoreError {
            kind: ErrorKind::Internal,
            message: format!("Resolving {path:?} automatically stopped unexpectedly."),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        }),
        Ok(Verdict::Left { reason }) => left(reason),
        Ok(Verdict::Resolved { text, kept, check }) => {
            if !same_frame(&start, &text) {
                left(LeftReason::LineEndings)
            } else {
                let entry = Entry {
                    path: path.to_owned(),
                    stages: self::ids(&stages),
                    written: store::hash(text.as_bytes()),
                    kept,
                    check,
                };
                #[cfg(any(test, feature = "test-support"))]
                hooks::cancel_if(turn, path, hooks::CancelAt::BeforeWrite);
                // A cancel that came while the file was merged: it is not written.
                if turn.cancel().is_cancelled() {
                    return Tried::No(CANCELLED);
                }
                write(repo, record, entry, &start, &text)
            }
        }
    };
    Tried::Yes(outcome)
}

/// Whether `text` starts with a byte-order mark exactly when the working file's
/// conflicted form `start` does, and ends with a line break exactly when it does.
pub(crate) fn same_frame(start: &[u8], text: &str) -> bool {
    const BOM: &[u8] = "\u{feff}".as_bytes();
    start.starts_with(BOM) == text.as_bytes().starts_with(BOM)
        && start.ends_with(b"\n") == text.ends_with('\n')
}

/// Why a conflicted file is not looked at further.
enum Skip {
    /// Not tried, for this reason.
    NotTried(NotTried),
    /// Opening the repository or reading a version failed.
    Failed(CoreError),
}

/// A conflicted file that may be tried.
enum Candidate {
    /// A version is larger than [`MAX_SIDE_BYTES`] (seen in its header; not read).
    TooLarge,
    /// The working file's bytes now, the base, ours and theirs versions (base empty for a
    /// file added on both sides), and their blob ids.
    Versions {
        /// The working file's bytes as the run read them; the write replaces the file only
        /// while it still holds them.
        start: Vec<u8>,
        /// The base, ours and theirs versions; base empty for a file added on both sides.
        sides: [Vec<u8>; 3],
        /// The three versions' blob ids; no base id for a file added on both sides.
        ids: [Option<gix::ObjectId>; 3],
    },
}

/// Whether `path` is tried, and its versions: ours and theirs present, every version a
/// regular or executable file, a regular working file reached through no symbolic link and
/// within the reading limit, and no version over `MAX_SIDE_BYTES` (else `TooLarge`).
fn candidate(
    repo: &Repo,
    path: &str,
    stages: &[Option<StageEntry>; 3],
) -> std::result::Result<Candidate, Skip> {
    let [base, ours, theirs] = stages;
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return Err(Skip::NotTried(NotTried::NotBothChanged));
    };
    let regular = |mode: Mode| mode == Mode::FILE || mode == Mode::FILE_EXECUTABLE;
    if !regular(ours.mode)
        || !regular(theirs.mode)
        || base.as_ref().is_some_and(|b| !regular(b.mode))
    {
        return Err(Skip::NotTried(NotTried::NotAFile));
    }
    let start = working_bytes(repo, path).ok_or(Skip::NotTried(NotTried::NotAFile))?;
    let ids = [base.as_ref().map(|b| b.id), Some(ours.id), Some(theirs.id)];
    // Opened here, not held across the run's awaits (a repository handle is not `Sync`).
    let gix = repo.gix_for_read().map_err(Skip::Failed)?;
    let object_failed = |e: String| {
        Skip::Failed(CoreError {
            kind: ErrorKind::Io,
            message: format!("Could not read the versions of {path:?} from the repository."),
            detail: Some(e),
            log_entry: None,
            access: None,
        })
    };
    for id in ids.iter().flatten() {
        let size = gix
            .find_header(*id)
            .map_err(|e| object_failed(e.to_string()))?
            .size();
        if size > MAX_SIDE_BYTES as u64 {
            return Ok(Candidate::TooLarge);
        }
    }
    let read = |id: Option<gix::ObjectId>| -> std::result::Result<Vec<u8>, Skip> {
        match id {
            None => Ok(Vec::new()),
            Some(id) => gix
                .find_blob(id)
                .map(|mut blob| std::mem::take(&mut blob.data))
                .map_err(|e| object_failed(e.to_string())),
        }
    };
    let sides = [read(ids[0])?, read(ids[1])?, read(ids[2])?];
    Ok(Candidate::Versions { start, sides, ids })
}

/// What Git's attributes say of a path, as far as the run cares.
#[derive(Debug, Default)]
struct Attributes {
    /// Git does not merge it as text: `merge` unset or naming a driver, `-text`, `-diff`,
    /// `binary`.
    not_text_merge: bool,
    /// `linguist-generated`.
    generated: bool,
    /// A `filter` or a `working-tree-encoding`: what is written differs from what is
    /// stored, or what is staged from what is written.
    converted: bool,
    /// `conflict-marker-size`, else 7.
    marker_size: usize,
}

impl Attributes {
    /// The reason the attributes leave the file, if they do: not merged as text first, then
    /// generated, then converted.
    fn leaves(&self) -> Option<LeftReason> {
        if self.not_text_merge {
            Some(LeftReason::NotTextMerge)
        } else if self.generated {
            Some(LeftReason::Generated)
        } else if self.converted {
            Some(LeftReason::Converted)
        } else {
            None
        }
    }
}

/// `git args`, in the turn: unlogged, no prompt, `ok_codes` as given; the exit code and
/// standard output.
async fn git(
    turn: &WriteTurn<'_>,
    args: Vec<String>,
    stdin: Option<Vec<u8>>,
    ok_codes: Vec<i32>,
) -> Result<(i32, Vec<u8>)> {
    let mut cmd = GitCmd::new(args);
    cmd.unlogged = true;
    cmd.prompts = Prompts::Refuse;
    cmd.stdin = stdin;
    cmd.ok_codes = ok_codes;
    let out = turn.run(cmd).await?;
    Ok((out.code, out.stdout))
}

/// Git's attributes of `path` (`git check-attr -z`).
async fn attributes(turn: &WriteTurn<'_>, path: &str) -> Result<Attributes> {
    let names = [
        "merge",
        "text",
        "diff",
        "binary",
        "linguist-generated",
        "filter",
        "working-tree-encoding",
        "conflict-marker-size",
    ];
    let mut args = vec!["check-attr".to_owned(), "-z".to_owned()];
    args.extend(names.iter().map(|n| (*n).to_owned()));
    args.extend(["--".to_owned(), path.to_owned()]);
    let (_, out) = git(turn, args, None, vec![0]).await?;
    Ok(parse_attributes(&out))
}

/// [`attributes`]' reading of `check-attr -z`'s output (`path NUL attribute NUL value NUL`).
fn parse_attributes(out: &[u8]) -> Attributes {
    let mut a = Attributes {
        marker_size: 7,
        ..Attributes::default()
    };
    let fields: Vec<&[u8]> = out.split(|&b| b == 0).collect();
    for triple in fields.chunks(3) {
        let [_, name, value] = triple else {
            continue;
        };
        let value = String::from_utf8_lossy(value);
        let set = value != "unspecified" && value != "unset";
        match *name {
            b"merge" => a.not_text_merge |= !matches!(&*value, "unspecified" | "set" | "text"),
            b"text" | b"diff" => a.not_text_merge |= value == "unset",
            b"binary" => a.not_text_merge |= set && value != "false",
            b"linguist-generated" => a.generated |= set && value != "false",
            b"filter" | b"working-tree-encoding" => a.converted |= set,
            b"conflict-marker-size" => {
                if let Ok(n) = value.parse::<usize>()
                    && n > 0
                {
                    a.marker_size = n;
                }
            }
            _ => {}
        }
    }
    a
}

/// Whether Git converts blob `id` of `path` when it writes it to the working tree: the
/// bytes `git cat-file --filters` gives differ from the stored `bytes`.
async fn converted(
    turn: &WriteTurn<'_>,
    path: &str,
    id: Option<gix::ObjectId>,
    bytes: &[u8],
) -> Result<bool> {
    let Some(id) = id else {
        return Ok(false);
    };
    let args = vec![
        "cat-file".to_owned(),
        "--filters".to_owned(),
        format!("--path={path}"),
        id.to_string(),
    ];
    let (_, out) = git(turn, args, None, vec![0]).await?;
    Ok(out != bytes)
}

/// Git's own three-way merge of the stages (`git merge-file`, with the path's marker size,
/// the repository's conflict style, which `merge-file` reads, and the histogram diff the
/// `ort` merges use): what Git left in the working file at the stop, labels aside. `None`
/// when this Git does not know those options (its usage exit, 129: older than 2.43).
async fn git_left(
    turn: &WriteTurn<'_>,
    ids: [Option<gix::ObjectId>; 3],
    marker_size: usize,
) -> Result<Option<Vec<u8>>> {
    let base = match ids[0] {
        Some(id) => id.to_string(),
        // Added on both sides: merged against an empty file, as Git does.
        None => {
            let args = ["hash-object", "-w", "--stdin"].map(str::to_owned).to_vec();
            let (_, out) = git(turn, args, Some(Vec::new()), vec![0]).await?;
            String::from_utf8_lossy(&out).trim().to_owned()
        }
    };
    let id = |i: usize| ids[i].map(|id| id.to_string()).unwrap_or_default();
    let mut args = vec![
        "merge-file".to_owned(),
        "-p".to_owned(),
        "-q".to_owned(),
        "--object-id".to_owned(),
        "--diff-algorithm=histogram".to_owned(),
        format!("--marker-size={marker_size}"),
    ];
    #[cfg(any(test, feature = "test-support"))]
    if hooks::old_git(turn.repo().git_dir()) {
        // An option no Git knows: the same usage exit an older Git gives `--object-id`.
        args.push("--perseus-test-unknown-option".to_owned());
    }
    args.extend([id(1), base, id(2)]);
    // The exit code is the number of conflicts (up to 127); 129 is the usage exit of a Git
    // that does not know an option; anything else is an error.
    let (code, out) = git(turn, args, None, (0..=127).chain([129]).collect()).await?;
    Ok((code != 129).then_some(out))
}

/// Whether `a` and `b` are the same conflicted file once each conflict marker line is
/// cut to its marker characters (the labels after them differ: Git names HEAD and the
/// commits, `merge-file` the blob ids).
fn same_conflict(a: &[u8], b: &[u8], marker_size: usize) -> bool {
    let cut = |text: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(text.len());
        for line in text.split_inclusive(|&c| c == b'\n') {
            out.extend_from_slice(&marker_cut(line, marker_size));
        }
        out
    };
    cut(a) == cut(b)
}

/// One line, a conflict marker line (`<<<<<<<`, `|||||||`, `=======`, `>>>>>>>` of
/// `marker_size` characters, alone or followed by a space and a label) cut to its marker
/// characters and line ending; any other line as it is.
fn marker_cut(line: &[u8], marker_size: usize) -> Vec<u8> {
    let Some(&first) = line.first() else {
        return line.to_vec();
    };
    if !matches!(first, b'<' | b'|' | b'=' | b'>') {
        return line.to_vec();
    }
    let run = line.iter().take_while(|&&c| c == first).count();
    if run != marker_size {
        return line.to_vec();
    }
    let ending: &[u8] = if line.ends_with(b"\r\n") {
        b"\r\n"
    } else if line.ends_with(b"\n") {
        b"\n"
    } else {
        b""
    };
    let rest = &line[run..line.len() - ending.len()];
    if !rest.is_empty() && rest[0] != b' ' {
        return line.to_vec();
    }
    [&line[..run], ending].concat()
}

/// An I/O failure of the run's own files, in the app's words.
fn io_failure(path: &str, e: std::io::Error) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: format!(
            "Could not keep the content of {path:?} from before it was resolved automatically, \
             so it was not written."
        ),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    }
}

/// Writes the resolution `text` over `entry.path`, which held `start` when the run read
/// it: its bytes are saved and recorded first (synced to the disk); on any failure the
/// record and the saved bytes of it go again and the file is as it was.
fn write(
    repo: &Repo,
    record: &mut store::Record,
    entry: Entry,
    start: &[u8],
    text: &str,
) -> AutoOutcome {
    let path = entry.path.clone();
    let (kept, check) = (entry.kept.clone(), entry.check.clone());
    record.files.push(entry);
    let undo = |record: &mut store::Record| {
        record.files.retain(|e| e.path != path);
        store::drop_original(repo, &path);
        if record.files.is_empty() {
            store::remove_all(repo);
        } else {
            let _ = store::persist(repo, record);
        }
    };
    if let Err(e) =
        store::save_original(repo, &path, start).and_then(|()| store::persist(repo, record))
    {
        undo(record);
        return AutoOutcome::Failed {
            message: io_failure(&path, e).message,
        };
    }
    // As a person's save: a read-only file is refused, not replaced.
    match save_file_as(repo, &path, text.as_bytes(), Some(start), true, true) {
        Ok(()) => AutoOutcome::Resolved { kept, check },
        Err(e) => {
            undo(record);
            if e.kind == ErrorKind::FileChanged {
                AutoOutcome::NotTried {
                    why: NotTried::Changed,
                }
            } else if read_only(repo, &path) {
                AutoOutcome::NotTried {
                    why: NotTried::ReadOnly,
                }
            } else {
                AutoOutcome::Failed { message: e.message }
            }
        }
    }
}

/// Whether the working file at `path` is read-only.
fn read_only(repo: &Repo, path: &str) -> bool {
    repo.resolve_inside(path)
        .ok()
        .and_then(|full| std::fs::symlink_metadata(full).ok())
        .is_some_and(|m| m.permissions().readonly())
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
    let stages = stages_now(repo, path)?;
    if stages.iter().all(Option::is_none) {
        return Err(nothing());
    }
    // A record of another conflict is never used: it goes.
    if ids(&stages) != entry.stages {
        store::forget(repo, path);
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
    save_file_as(repo, path, &saved, now.as_deref(), true, false)?;
    store::forget(repo, path);
    Ok(PutBack::Done)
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
            access: None,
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

/// Test-only: for the runs of one repository, other limits, a Git older than 2.43, or a
/// cancel at a set point.
#[cfg(any(test, feature = "test-support"))]
pub mod hooks {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Duration;

    /// Other limits for the runs of a repository, by git directory, as `set_limits` added them.
    static LIMITS: Mutex<Vec<(PathBuf, usize, Duration)>> = Mutex::new(Vec::new());

    /// From now on, runs in the repository whose git directory is `git_dir` try at most
    /// `files` files and stop after `time`.
    pub fn set_limits(git_dir: &Path, files: usize, time: Duration) {
        LIMITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((git_dir.to_path_buf(), files, time));
    }

    /// The git directories whose runs see Git as older than 2.43.
    static OLD_GIT: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    /// From now on, runs in the repository whose git directory is `git_dir` call
    /// `merge-file` as a Git older than 2.43 answers it (its usage exit).
    pub fn set_old_git(git_dir: &Path) {
        OLD_GIT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(git_dir.to_path_buf());
    }

    /// Whether runs in `git_dir` see Git as older than 2.43 (`set_old_git`).
    pub(super) fn old_git(git_dir: &Path) -> bool {
        OLD_GIT
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|dir| dir == git_dir)
    }

    /// Where in a run a test's cancel fires (see `set_cancel`).
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub enum CancelAt {
        /// Before the file's first Git command.
        BeforeGit,
        /// After the file was merged, before its working file is written.
        BeforeWrite,
        /// After the run has taken the file's outcome, before the next file.
        AfterFile,
    }

    /// The cancels asked for, by git directory, path and point, as `set_cancel` added them.
    static CANCEL: Mutex<Vec<(PathBuf, String, CancelAt)>> = Mutex::new(Vec::new());

    /// From now on, runs in the repository whose git directory is `git_dir` cancel their
    /// write turn's token when they reach `at` for the file `path`.
    pub fn set_cancel(git_dir: &Path, path: &str, at: CancelAt) {
        CANCEL.lock().unwrap_or_else(|e| e.into_inner()).push((
            git_dir.to_path_buf(),
            path.to_owned(),
            at,
        ));
    }

    /// Cancels the token of `turn` when a test asked for it at `at` for `path`.
    pub(super) fn cancel_if(turn: &crate::write::WriteTurn<'_>, path: &str, at: CancelAt) {
        let git_dir = turn.repo().git_dir();
        let asked = CANCEL
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|(dir, p, a)| dir == git_dir && p == path && *a == at);
        if asked {
            turn.cancel().cancel();
        }
    }

    /// The limits the last `set_limits` call gave runs in `git_dir`, if any.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_line_is_cut_to_its_characters_and_nothing_else_is() {
        assert_eq!(marker_cut(b"<<<<<<< HEAD\n", 7), b"<<<<<<<\n");
        assert_eq!(marker_cut(b"||||||| 851c4a3\r\n", 7), b"|||||||\r\n");
        assert_eq!(marker_cut(b"=======\n", 7), b"=======\n");
        assert_eq!(marker_cut(b">>>>>>> other", 7), b">>>>>>>");
        // Not a marker of this size, or text after it with no space.
        assert_eq!(marker_cut(b"<<<<<<<< HEAD\n", 7), b"<<<<<<<< HEAD\n");
        assert_eq!(marker_cut(b"=======x\n", 7), b"=======x\n");
        assert_eq!(marker_cut(b"<<<< a\n", 4), b"<<<<\n");
        assert!(same_conflict(
            b"a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> other\n",
            b"a\n<<<<<<< 1234\nb\n=======\nc\n>>>>>>> 5678\n",
            7
        ));
        assert!(!same_conflict(
            b"a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> other\n",
            b"a\nb\n",
            7
        ));
    }

    #[test]
    fn check_attr_output_is_read() {
        let out = |pairs: &[(&str, &str)]| {
            let mut v = Vec::new();
            for (name, value) in pairs {
                for part in ["a.ts", name, value] {
                    v.extend_from_slice(part.as_bytes());
                    v.push(0);
                }
            }
            v
        };
        let plain = parse_attributes(&out(&[("merge", "unspecified"), ("text", "set")]));
        assert_eq!(plain.leaves(), None);
        assert_eq!(plain.marker_size, 7);
        for pair in [
            ("merge", "unset"),
            ("merge", "npm-merge-driver"),
            ("merge", "union"),
            ("merge", "binary"),
            ("text", "unset"),
            ("diff", "unset"),
            ("binary", "set"),
        ] {
            assert_eq!(
                parse_attributes(&out(&[pair])).leaves(),
                Some(LeftReason::NotTextMerge),
                "{pair:?}"
            );
        }
        assert_eq!(
            parse_attributes(&out(&[("linguist-generated", "set")])).leaves(),
            Some(LeftReason::Generated)
        );
        assert_eq!(
            parse_attributes(&out(&[("linguist-generated", "false")])).leaves(),
            None
        );
        for pair in [("filter", "lfs"), ("working-tree-encoding", "UTF-16LE")] {
            assert_eq!(
                parse_attributes(&out(&[pair])).leaves(),
                Some(LeftReason::Converted)
            );
        }
        assert_eq!(
            parse_attributes(&out(&[("conflict-marker-size", "12")])).marker_size,
            12
        );
    }

    #[test]
    fn the_result_keeps_the_working_files_byte_order_mark_and_final_newline() {
        assert!(same_frame(b"a\n<<<<<<< x\n", "a\nb\n"));
        assert!(!same_frame(b"a\n", "a"));
        assert!(!same_frame(b"a", "a\n"));
        assert!(same_frame("\u{feff}a\n".as_bytes(), "\u{feff}b\n"));
        assert!(!same_frame("\u{feff}a\n".as_bytes(), "b\n"));
        assert!(!same_frame(b"a\n", "\u{feff}b\n"));
    }
}

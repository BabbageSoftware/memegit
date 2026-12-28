//! What a step records before and after its write: always HEAD and the operation in
//! progress; per kind, references ([`refs`]) and an index copy and raw file content
//! ([`files`]). And the folder where undo keeps its index copies.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use gix::ObjectId;

use crate::read::status::{OpKind, in_progress};
use crate::steps::spec::StepSpec;
use crate::steps::{
    CannotUndo, CoverRequest, MAX_COPY_BYTES, MAX_COPY_FILES, OLD_UNDO_DIR, StepKind, UNDO_DIR,
    files, refs,
};
use crate::{CoreError, ErrorKind, Repo, Result};

/// Where HEAD was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum HeadRecord {
    /// On branch `name` (its short name), at commit `id`.
    Branch {
        /// The branch's short name.
        name: String,
        /// The commit the branch points at when recorded.
        id: ObjectId,
    },
    /// On branch `name`, which has no commits yet.
    Unborn(String),
    /// Not on a branch, at commit `id`.
    Detached(ObjectId),
}

impl HeadRecord {
    /// Where HEAD is now.
    pub(crate) fn read(repo: &Repo) -> Result<HeadRecord> {
        head_of(&repo.gix_for_read()?)
    }

    /// The branch HEAD is on (with commits or not); `HEAD` when detached.
    pub(crate) fn branch_or_head(&self) -> &str {
        match self {
            HeadRecord::Branch { name, .. } | HeadRecord::Unborn(name) => name,
            HeadRecord::Detached(_) => "HEAD",
        }
    }

    /// Whether `other` is the same place: the same branch (wherever it points), or the
    /// same detached commit.
    pub(crate) fn same_place(&self, other: &HeadRecord) -> bool {
        match (self, other) {
            (HeadRecord::Detached(a), HeadRecord::Detached(b)) => a == b,
            (HeadRecord::Detached(_), _) | (_, HeadRecord::Detached(_)) => false,
            (a, b) => a.branch_or_head() == b.branch_or_head(),
        }
    }

    /// `on main`, or `at a1b2c3d (detached)`.
    pub(crate) fn describe(&self) -> String {
        match self {
            HeadRecord::Branch { name, .. } | HeadRecord::Unborn(name) => format!("on {name}"),
            HeadRecord::Detached(id) => format!("at {} (detached)", id.to_hex_with_len(7)),
        }
    }
}

/// Where HEAD is in `gix`, read in-process; an error when HEAD cannot be read or points
/// at nothing.
fn head_of(gix: &gix::Repository) -> Result<HeadRecord> {
    let failed = |e: String| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read HEAD.".into(),
        detail: Some(e),
        log_entry: None,
        access: None,
    };
    let head = gix.head().map_err(|e| failed(e.to_string()))?;
    let name = head.referent_name().map(|name| name.shorten().to_string());
    Ok(match (name, head.id()) {
        (Some(name), _) if head.is_unborn() => HeadRecord::Unborn(name),
        (Some(name), Some(id)) => HeadRecord::Branch {
            name,
            id: id.detach(),
        },
        (None, Some(id)) => HeadRecord::Detached(id.detach()),
        _ => return Err(failed("HEAD points at nothing.".into())),
    })
}

/// What a step recorded at one moment.
///
/// Kept in memory with its step and dropped with it; only its index copies are files in
/// the undo folder, deleted when the record is dropped. Saved file content is blobs in
/// Git's object store, which the app never removes.
#[derive(Debug)]
pub(crate) struct Record {
    /// Where HEAD was.
    pub head: HeadRecord,
    /// The operation in progress, as the files Git keeps in the git directory show it.
    pub in_progress: Option<OpKind>,
    /// The references and settings the kind can change.
    pub refs: refs::RefsRecord,
    /// The index copy and the file content the kind can change.
    pub files: files::FilesRecord,
}

impl Record {
    /// A record with nothing but HEAD and the operation in progress.
    pub(crate) fn generic(head: HeadRecord, in_progress: Option<OpKind>) -> Record {
        Record {
            head,
            in_progress,
            refs: refs::RefsRecord::default(),
            files: files::FilesRecord::default(),
        }
    }
}

/// A recorder's answer: what it recorded; `cannot` when the step will not be undoable
/// (too large, uncommitted changes); `holds_gc` when the step depends on objects that
/// an automatic gc could remove.
pub(crate) struct Recorded<R> {
    /// What was recorded.
    pub record: R,
    /// Why the step will not be undoable, if it will not.
    pub cannot: Option<CannotUndo>,
    /// The step needs objects that no reference may keep, so the app's Git commands keep
    /// automatic gc off while it can be undone.
    pub holds_gc: bool,
}

/// The folder where this writer keeps its index copies, `<git dir>/perseus/undo/<pid>-<random>/`,
/// and the most content (bytes and files) one step may copy. Every writer has a folder of its own, so two
/// writers on one repository (two instances of the app, or a tab reopened while a command
/// of the old one still runs) never read or remove each other's copies.
///
/// A step's copies are removed when it leaves the timeline, is filed as not undoable or
/// is dropped by the person (`remove_step`), and when its record is dropped
/// (`files::IndexCopy`); the whole folder when the writer ends, that is when its tab
/// closes (`remove_own`); the folders of ended processes when a writer starts (`sweep`).
pub(crate) struct UndoStore {
    /// `<git dir>/perseus/undo/`, shared by every writer of the repository.
    root: PathBuf,
    /// This writer's own folder in `root`.
    dir: PathBuf,
    /// The most content one step copies, in bytes: `MAX_COPY_BYTES` outside tests.
    limit: AtomicU64,
    /// The most files one step copies: `MAX_COPY_FILES` outside tests.
    file_limit: AtomicU32,
    /// The writes confirmations asked [`RepoWriter::undo_cover`] about and were told they
    /// can undo, oldest first; each is used by the one write it covers.
    ///
    /// [`RepoWriter::undo_cover`]: crate::write::RepoWriter::undo_cover
    promised: Mutex<Vec<CoverRequest>>,
    /// Tests: the after-record panics.
    #[cfg(test)]
    panic_after: std::sync::atomic::AtomicBool,
}

/// A name for a writer's own folder: this process's id, then 12 random hex digits.
fn own_folder_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 6];
    let random = match crate::platform::random_bytes(&mut bytes) {
        Ok(()) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
        // No random source: the time and a counter still differ between writers.
        Err(_) => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            format!(
                "{:x}{:x}",
                nanos & 0xffff_ffff_ffff,
                COUNTER.fetch_add(1, Ordering::Relaxed)
            )
        }
    };
    format!("{}-{random}", std::process::id())
}

impl UndoStore {
    /// A store for the repository at `git_dir`, with a folder name of its own; the folder
    /// is made by the first step whose kind records (`UndoStore::ensure`).
    pub(crate) fn new(git_dir: &Path) -> UndoStore {
        let root = git_dir.join(UNDO_DIR);
        UndoStore {
            dir: root.join(own_folder_name()),
            root,
            limit: AtomicU64::new(MAX_COPY_BYTES),
            file_limit: AtomicU32::new(MAX_COPY_FILES),
            promised: Mutex::new(Vec::new()),
            #[cfg(test)]
            panic_after: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// Tests: makes every later after-record panic.
    #[cfg(test)]
    pub(crate) fn panic_after_for_tests(&self) {
        self.panic_after.store(true, Ordering::Relaxed);
    }

    #[cfg(any(test, feature = "test-support"))]
    /// This writer's own folder.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The most content one step copies, in bytes.
    pub(crate) fn limit(&self) -> u64 {
        self.limit.load(Ordering::Relaxed)
    }

    /// Tests: sets the most content one step copies.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_limit(&self, bytes: u64) {
        self.limit.store(bytes, Ordering::Relaxed);
    }

    /// The most files one step copies.
    pub(crate) fn file_limit(&self) -> u32 {
        self.file_limit.load(Ordering::Relaxed)
    }

    /// Tests: sets the most files one step copies.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_file_limit(&self, files: u32) {
        self.file_limit.store(files, Ordering::Relaxed);
    }

    /// Where step `step` keeps its index copy of `phase` (`before`, `after`):
    /// `<dir>/<step>-<phase>.index`.
    pub(crate) fn copy_path(&self, step: u32, phase: &str) -> PathBuf {
        self.dir.join(format!("{step}-{phase}.index"))
    }

    /// Creates this writer's folder if it does not exist.
    pub(crate) fn ensure(&self) -> Result<()> {
        std::fs::create_dir_all(&self.dir).map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: format!("Could not create {}.", self.dir.display()),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })
    }

    /// Removes what writers that have ended left behind: each folder named for a process
    /// that no longer exists, and the files earlier builds kept directly in the shared
    /// folder. Never a folder of a live process (this one's included), nor one whose name
    /// is not `<pid>-…`. The same, by the same rule, in the folder the app used before its
    /// rename ([`OLD_UNDO_DIR`]: what an ended memegit 0.2.2 left there, which no later run
    /// of it removes once the app runs under its new name), when that folder is not a link;
    /// the folder of a memegit still running is kept. Errors are ignored.
    pub(crate) fn sweep(&self) {
        Self::sweep_root(&self.root);
        if let Some(old) = self
            .root
            .parent()
            .and_then(Path::parent)
            .map(|git_dir| git_dir.join(OLD_UNDO_DIR))
        {
            let real_folder = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
            if old.parent().is_some_and(real_folder) && real_folder(&old) {
                Self::sweep_root(&old);
            }
        }
    }

    /// [`sweep`](Self::sweep) of one shared folder, `root`.
    fn sweep_root(root: &Path) {
        let Ok(entries) = std::fs::read_dir(root) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let _ = match entry.file_type() {
                Ok(t) if t.is_dir() => {
                    let name = entry.file_name();
                    let pid = name
                        .to_str()
                        .and_then(|name| name.split_once('-'))
                        .and_then(|(pid, _)| pid.parse::<u32>().ok());
                    match pid {
                        Some(pid) if !crate::platform::process_alive(pid) => {
                            std::fs::remove_dir_all(&path)
                        }
                        _ => Ok(()),
                    }
                }
                // A file or a link: never followed, only the entry itself is removed.
                Ok(_) => std::fs::remove_file(&path),
                Err(_) => Ok(()),
            };
        }
    }

    /// Removes this writer's folder and every copy in it; errors are ignored.
    pub(crate) fn remove_own(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    /// Removes the copies of step `step`; errors are ignored.
    pub(crate) fn remove_step(&self, step: u32) {
        let prefix = format!("{step}-");
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Remembers a confirmation's answer for `request`: a yes is kept as a promise, in
    /// place of any earlier answer to the same question; a no forgets that earlier one.
    /// Writes that run while the confirmation is open leave the promise alone.
    pub(crate) fn promise(&self, request: CoverRequest, undoable: bool) {
        let mut promised = self.promised.lock().unwrap_or_else(|e| e.into_inner());
        promised.retain(|kept| *kept != request);
        if undoable {
            promised.push(request);
            if promised.len() > MAX_PROMISES {
                promised.remove(0);
            }
        }
    }

    /// Whether a confirmation promised undo for this write; the promises it uses are
    /// forgotten, so each holds for one write.
    pub(crate) fn redeem(&self, spec: &StepSpec) -> bool {
        let mut promised = self.promised.lock().unwrap_or_else(|e| e.into_inner());
        let before = promised.len();
        promised.retain(|kept| !files::promise_covers(kept, spec));
        promised.len() != before
    }
}

/// The most promises kept at once: one per confirmation that can be open, and a few
/// left by confirmations that were cancelled.
const MAX_PROMISES: usize = 8;

/// Whether a kind records references and files (not those with nothing to undo, nor a
/// continue, skip or abort, which join the open step).
pub(crate) fn records_run(kind: StepKind) -> bool {
    !matches!(
        kind,
        StepKind::Fetch
            | StepKind::Push
            | StepKind::DeleteRemoteBranch
            | StepKind::Undo
            | StepKind::Continue
            | StepKind::Skip
            | StepKind::Abort
            | StepKind::FlowSetup
            | StepKind::PullRequestMerge
    )
}

/// The kinds whose write is refused when what undo needs cannot be kept: their
/// confirmation may have promised undo.
pub(crate) fn refuses_without_record(kind: StepKind) -> bool {
    matches!(
        kind,
        StepKind::Discard
            | StepKind::ResetHard
            | StepKind::BranchDelete
            | StepKind::StashDrop
            | StepKind::RemoteRemove
    )
}

/// Whether the repository uses a sparse checkout or a split index, where no step can be
/// undone.
pub(crate) fn unsupported(repo: &Repo) -> Result<bool> {
    let gix = repo.gix_for_read()?;
    Ok(unsupported_in(&gix))
}

/// `unsupported`, read through the handle `gix`: `core.sparseCheckout` or
/// `core.splitIndex` set true, or a `sharedindex.*` file in the git directory or the common
/// directory.
pub(crate) fn unsupported_in(gix: &gix::Repository) -> bool {
    let config = gix.config_snapshot();
    if config.boolean("core.sparseCheckout") == Some(true)
        || config.boolean("core.splitIndex") == Some(true)
    {
        return true;
    }
    let shared_index = |dir: &Path| {
        std::fs::read_dir(dir).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with("sharedindex."))
        })
    };
    shared_index(gix.git_dir())
        || (gix.common_dir() != gix.git_dir() && shared_index(gix.common_dir()))
}

/// What a step recorded before its write.
pub(crate) struct Before {
    /// What was recorded. HEAD and the operation only when recording failed, the kind
    /// records nothing, or the repository does not support undo; HEAD is a placeholder when
    /// this record did not read it (`Before::failed`).
    pub record: Record,
    /// The kind's recorders said the step will not be undoable.
    pub cannot: Option<CannotUndo>,
    /// See `Recorded::holds_gc`.
    pub holds_gc: bool,
    /// Sparse checkout or split index.
    pub unsupported: bool,
    /// Why recording failed, if it did.
    pub failed: Option<CoreError>,
    /// A hard reset's read of the changed tracked paths, for its check in the same turn
    /// (see [`files::record_before`]).
    pub tracked: Option<std::collections::BTreeSet<String>>,
}

impl Before {
    /// A before-record that could not be made (`e`: why), with the operation in progress.
    pub(crate) fn failed(e: CoreError, in_progress: Option<OpKind>) -> Before {
        Before {
            record: Record::generic(unknown_head(), in_progress),
            cannot: None,
            holds_gc: false,
            unsupported: false,
            failed: Some(e),
            tracked: None,
        }
    }
}

/// Records HEAD, the operation in progress and, for kinds that record, what the kind's
/// recorders keep; `promised`: a confirmation promised undo for this write. Never fails:
/// a failure is in [`Before::failed`].
pub(crate) fn before(
    spec: &StepSpec,
    number: u32,
    repo: &Repo,
    store: &UndoStore,
    promised: bool,
) -> Before {
    let in_progress = in_progress(repo.git_dir());
    // One handle for HEAD and every recorder: all read the same moment, in this turn.
    let read = repo.gix_for_read().and_then(|gix| {
        let found = (head_of(&gix)?, unsupported_in(&gix));
        Ok((gix, found))
    });
    let (gix, (head, unsupported)) = match read {
        Ok(found) => found,
        Err(e) => return Before::failed(e, in_progress),
    };
    if !records_run(spec.kind) || unsupported {
        return Before {
            record: Record::generic(head, in_progress),
            cannot: None,
            holds_gc: false,
            unsupported,
            failed: None,
            tracked: None,
        };
    }
    // A discard or hard reset while an operation is stopped cannot be undone, and its
    // confirmation said so: nothing is copied for it.
    let copies =
        !(in_progress.is_some() && matches!(spec.kind, StepKind::Discard | StepKind::ResetHard));
    let kept = refs::record(spec, &head, repo, &gix).and_then(|refs| {
        store.ensure()?;
        let files = if copies {
            files::record_before(spec, number, repo, &gix, store, promised)?
        } else {
            (
                Recorded {
                    record: files::FilesRecord::default(),
                    cannot: None,
                    holds_gc: false,
                },
                None,
            )
        };
        Ok((refs, files))
    });
    match kept {
        Ok((refs, (files, tracked))) => Before {
            cannot: refs.cannot.or(files.cannot),
            holds_gc: refs.holds_gc || files.holds_gc,
            record: Record {
                head,
                in_progress,
                refs: refs.record,
                files: files.record,
            },
            unsupported,
            failed: None,
            tracked,
        },
        Err(e) => Before {
            record: Record::generic(head, in_progress),
            cannot: None,
            holds_gc: false,
            unsupported,
            failed: Some(e),
            tracked: None,
        },
    }
}

/// Records HEAD and the operation in progress after a write and, when `records` (the
/// before-record ran and succeeded), what the recorders keep for `spec`, step `number`;
/// `before` is what they kept before. The second value is true when recording failed.
pub(crate) fn after(
    spec: &StepSpec,
    number: u32,
    records: bool,
    before: &Record,
    repo: &Repo,
    store: &UndoStore,
) -> (Record, bool) {
    #[cfg(test)]
    assert!(
        !store.panic_after.load(Ordering::Relaxed),
        "the after-record panics (tests)"
    );
    let in_progress = in_progress(repo.git_dir());
    // One handle, opened after the write, for HEAD and every recorder.
    let read = repo
        .gix_for_read()
        .and_then(|gix| Ok((head_of(&gix)?, gix)));
    let (head, gix) = match read {
        Ok(found) => found,
        Err(_) => return (Record::generic(before.head.clone(), in_progress), true),
    };
    if !records {
        return (Record::generic(head, in_progress), false);
    }
    let kept = refs::record(spec, &head, repo, &gix).and_then(|refs| {
        let files = files::record_after(spec, number, &before.files, repo, &gix, store)?;
        Ok((refs.record, files))
    });
    match kept {
        Ok((refs, files)) => (
            Record {
                head,
                in_progress,
                refs,
                files,
            },
            false,
        ),
        Err(_) => (Record::generic(head, in_progress), true),
    }
}

/// Stands for a HEAD that could not be read; the step then cannot be undone.
fn unknown_head() -> HeadRecord {
    HeadRecord::Detached(ObjectId::null(gix::hash::Kind::Sha1))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::steps::spec::StepArgs;

    /// `git args` in `dir` with no user or system config.
    fn git(dir: &Path, args: &[&str]) {
        let ok = crate::test_env::git(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    /// A stage's and a commit's before and after records open two repository
    /// handles in all, one per record.
    #[test]
    fn stage_and_commit_records_open_one_handle_each() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "a\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "base"]);
        let repo = Repo::open_isolated(&dir).unwrap();
        let store = UndoStore::new(repo.git_dir());
        let opened = || crate::repo::HANDLES_OPENED.with(|n| n.get());

        std::fs::write(dir.join("a.txt"), "b\n").unwrap();
        let stage = StepSpec {
            kind: StepKind::Stage,
            args: StepArgs::Paths(vec!["a.txt".into()]),
        };
        let start = opened();
        let kept = before(&stage, 1, &repo, &store, false);
        assert!(kept.failed.is_none());
        git(&dir, &["add", "a.txt"]);
        let between = opened();
        let (_, failed) = after(&stage, 1, true, &kept.record, &repo, &store);
        assert!(!failed);
        assert_eq!((between - start, opened() - between), (1, 1), "stage");

        let commit = StepSpec {
            kind: StepKind::Commit,
            args: StepArgs::Message("b".into()),
        };
        let start = opened();
        let kept = before(&commit, 2, &repo, &store, false);
        assert!(kept.failed.is_none());
        git(&dir, &["commit", "-q", "-m", "b"]);
        let between = opened();
        let (record, failed) = after(&commit, 2, true, &kept.record, &repo, &store);
        assert!(!failed);
        assert_ne!(
            record.refs.refs, kept.record.refs.refs,
            "the commit moved main"
        );
        assert_eq!((between - start, opened() - between), (1, 1), "commit");
    }
}

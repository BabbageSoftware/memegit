//! Working tree status: what is staged, what is not, what conflicts, and which
//! operation is half done.
//!
//! Two implementations give the same answer: [`status_with_gix`] works in-process;
//! [`status_with_git`] runs `git status --porcelain=v2 -z`. [`status`], the one GitPerseus
//! uses, reads in-process unless the repository configures a filter driver: reading the
//! working tree in-process would then run the driver's program inside GitPerseus, so real
//! `git status` reads it instead, with the environment `git` children get (the login
//! shell's, where tools such as `git-lfs` are found) and Git's own trust rules.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use gix::bstr::{BStr, BString, ByteSlice};
use gix::status::index_worktree::Item as WorktreeItem;
use gix::status::plumbing::index_as_worktree::{Change, EntryStatus};
use serde::Serialize;

use super::commits::{ChangeKind, FileChange};
use super::{lossy, read_error};
use crate::platform::GitLocation;
use crate::repo::NO_PROMPT_ENV;
use crate::write::EnvSource;
use crate::{CoreError, ErrorKind, Repo, Result};

/// An operation that stopped part way and waits for the person to continue or abort it.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpKind {
    /// `MERGE_HEAD` is there.
    Merge,
    /// `rebase-merge` is there, or `rebase-apply` without `applying` (with `applying` it is
    /// `git am`, which is none of these).
    Rebase,
    /// `CHERRY_PICK_HEAD` is there, or a stopped sequence of picks.
    CherryPick,
    /// `REVERT_HEAD` is there, or a stopped sequence of reverts.
    Revert,
}

/// The working tree compared with the index, and the index compared with HEAD.
/// Every list is sorted by path.
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug, Default)]
pub struct Status {
    /// Changes in the index that HEAD does not have.
    pub staged: Vec<FileChange>,
    /// Changes in the working tree that the index does not have, untracked files included.
    /// An untracked folder is one entry whose path ends in `/`, as Git shows it.
    pub unstaged: Vec<FileChange>,
    /// Paths with unresolved conflicts, each once. They appear in no other list.
    pub conflicted: Vec<String>,
    /// The operation half done, from its marker files in the git directory.
    pub in_progress: Option<OpKind>,
    /// While a rebase is stopped, the commit it stopped at and how many it replays, as
    /// Git's own files say; `None` otherwise. Optional to the interface's type only, so a
    /// status built by hand may leave it out.
    #[specta(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rebase_step: Option<RebaseStep>,
}

/// How far a stopped rebase has come: it stopped at commit `number` of `total`. For an
/// interactive rebase the app started, these count the dialog's lines from the oldest,
/// each line once (a joined or dropped one too).
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub struct RebaseStep {
    /// The commit it stopped at, 1-based (Git's `msgnum` or `next`).
    pub number: u32,
    /// How many it replays (Git's `end` or `last`); never below `number`.
    pub total: u32,
    /// Whether skipping the commit it stopped at also drops the commits joined into it
    /// (an interactive rebase the app started only).
    pub drops_joined: bool,
    /// Whether Git made the commit it stopped at but a hook or signing refused its new
    /// message (a Reword or a Squash target of an interactive rebase the app started):
    /// Continue tries the message again; Skip keeps the commit with its old message.
    pub message_refused: bool,
    /// Whether HEAD moved since the stop (a commit made by hand at it, say; an
    /// interactive rebase the app started only): Skip then leaves out the commit the
    /// rebase stopped at, not the one made since. Optional to the interface's type only,
    /// and sent only when true.
    #[specta(optional)]
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub head_moved: bool,
}

/// How long `git status` may run before it is stopped and the read fails.
const GIT_STATUS_TIMEOUT: Duration = Duration::from_secs(10);

/// How [`status`] runs `git status` for a repository it must not read in-process: the
/// Git GitPerseus runs, and the environment `git` children start from (waited for only
/// when `git status` runs).
#[derive(Clone)]
pub struct GitStatus {
    /// The Git GitPerseus runs.
    pub git: GitLocation,
    /// The environment for `git` children: waited for only when `git status` runs.
    pub env: EnvSource,
}

/// Which implementation [`status`] uses for a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusRoute {
    /// [`status_with_gix`]: the repository configures no filter driver.
    InProcess,
    /// `git status`: the repository configures a filter driver (`filter.<name>.clean`,
    /// `smudge` or `process`), whose program must not run inside GitPerseus.
    Git,
}

/// The status of `repo`: in-process (the faster of the two implementations on the
/// 50,000-file fixture: see `benches/status.rs`), unless the repository configures a
/// filter driver, when `git status` reads it, as `git` describes.
///
/// One handle on the repository, its configuration read once, decides the route and
/// reads in-process.
pub fn status(repo: &Repo, git: &GitStatus) -> Result<Status> {
    let gix = repo.gix_for_read().map_err(redacted)?;
    match route_of(&gix) {
        StatusRoute::InProcess => status_on(repo, &gix),
        StatusRoute::Git => {
            drop(gix);
            run_git_status(repo, &git.git, Some(&git.env.get_blocking()))
        }
    }
    .map_err(redacted)
}

/// `err` with its detail redacted: it can hold Git's output or a configured filter's
/// command, which may name a URL with credentials.
fn redacted(mut err: CoreError) -> CoreError {
    err.detail = err.detail.map(|d| crate::oplog::redact_anywhere(&d));
    err
}

/// Which implementation [`status`] uses for `repo`: [`StatusRoute::Git`] when any
/// configuration it reads (in any scope, trusted or not) names a filter driver's program.
pub fn status_route(repo: &Repo) -> Result<StatusRoute> {
    Ok(route_of(&repo.gix_for_read()?))
}

/// The status of `repo` read in-process on one handle, which also decides the route;
/// `None` when the repository configures a filter driver ([`StatusRoute::Git`]), so the
/// caller takes its own Git route.
pub(crate) fn in_process_status(repo: &Repo) -> Result<Option<Status>> {
    let gix = repo.gix_for_read()?;
    match route_of(&gix) {
        StatusRoute::InProcess => status_on(repo, &gix).map(Some),
        StatusRoute::Git => Ok(None),
    }
}

/// [`status_route`] on an open handle.
fn route_of(gix: &gix::Repository) -> StatusRoute {
    let config = gix.config_snapshot();
    let driver = config
        .plumbing()
        .sections_by_name("filter")
        .into_iter()
        .flatten()
        .any(|section| {
            section.header().subsection_name().is_some()
                && ["clean", "smudge", "process"]
                    .iter()
                    .any(|key| section.value(key).is_some())
        });
    if driver {
        StatusRoute::Git
    } else {
        StatusRoute::InProcess
    }
}

/// The status of `repo` from `git status --porcelain=v2 -z`, run with the environment
/// GitPerseus was started with.
///
/// The child never writes the index (`GIT_OPTIONAL_LOCKS=0`), so it neither waits for nor
/// blocks a write in progress, and it is stopped after ten seconds (tried once more before
/// the read fails).
pub fn status_with_git(repo: &Repo, git: &GitLocation) -> Result<Status> {
    run_git_status(repo, git, None)
}

/// Tests: [`status_with_git`] with the child's environment replaced by `env`, as the
/// runner's route ([`status`]) runs it: so a test's Git sees only the environment the test
/// built, never the developer's. Not in a build of the app.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn status_with_git_env(
    repo: &Repo,
    git: &GitLocation,
    env: &HashMap<String, String>,
) -> Result<Status> {
    run_git_status(repo, git, Some(env))
}

/// [`status_with_git`], with the child's environment replaced by `env` when given. A run
/// stopped at [`GIT_STATUS_TIMEOUT`] is tried once more before the read fails: a machine
/// that stalls for a moment (a slow start of `git`, a busy disk) should not fail the read,
/// while one where `git status` truly hangs still fails, after twice the time.
fn run_git_status(
    repo: &Repo,
    git: &GitLocation,
    env: Option<&HashMap<String, String>>,
) -> Result<Status> {
    retried_once(|| run_git_status_once(repo, git, env, GIT_STATUS_TIMEOUT))
}

/// `run`'s answer, run again once when it ran past its time ([`is_timeout`]).
fn retried_once(mut run: impl FnMut() -> Result<Status>) -> Result<Status> {
    match run() {
        Err(e) if is_timeout(&e) => run(),
        answer => answer,
    }
}

/// The sentence a `git status` stopped at `timeout` fails with.
fn timeout_message(timeout: Duration) -> String {
    format!(
        "git status did not finish within {} seconds.",
        timeout.as_secs()
    )
}

/// Whether `err` is a `git status` stopped at [`GIT_STATUS_TIMEOUT`].
fn is_timeout(err: &CoreError) -> bool {
    err.kind == ErrorKind::GitFailed && err.message == timeout_message(GIT_STATUS_TIMEOUT)
}

/// One run of `git status` for [`run_git_status`], stopped after `timeout`.
fn run_git_status_once(
    repo: &Repo,
    git: &GitLocation,
    env: Option<&HashMap<String, String>>,
    timeout: Duration,
) -> Result<Status> {
    let mut command = Command::new(&git.path);
    if let Some(env) = env {
        command.env_clear().envs(env.iter());
    }
    for var in crate::write::runner::REDIRECT_VARS
        .iter()
        .chain(crate::write::runner::GIT_CHILD_VARS.iter())
    {
        command.env_remove(var);
    }
    // Its own group, so a timeout or the app's exit ends a hung filter driver with it.
    crate::platform::lead_own_group_std(&mut command);
    let mut child = command
        .args([
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=normal",
            "--renames",
        ])
        .current_dir(repo.workdir())
        .envs(NO_PROMPT_ENV)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| read_error("Could not run git status.", e))?;
    let group = crate::platform::ChildGroup::adopt_std(&child);
    let stdout = child.stdout.take().map(drain);
    let stderr = child.stderr.take().map(drain);
    let output = match waited(stdout.as_ref(), timeout) {
        Ok(bytes) => bytes,
        Err(e) => {
            group.end_std(&mut child, crate::platform::CHILD_TERM_GRACE);
            return Err(e);
        }
    };
    let exit = group
        .wait_std(&mut child)
        .map_err(|e| read_error("Could not run git status.", e))?;
    if !exit.success() {
        let detail = stderr
            .and_then(|rx| rx.recv_timeout(Duration::from_secs(1)).ok())
            // Shown to the person: a filter driver's output can name a URL with
            // credentials, so redacted before anything else is done with it.
            .map(|bytes| crate::oplog::redact_anywhere(&String::from_utf8_lossy(&bytes)));
        return Err(CoreError {
            kind: ErrorKind::GitFailed,
            message: "git status failed.".into(),
            detail,
            log_entry: None,
            access: None,
        });
    }
    let mut status = parse_porcelain_v2(&output)?;
    status.in_progress = in_progress(repo.git_dir());
    status.rebase_step = rebase_step(repo);
    if status.in_progress.is_none() {
        crate::write::rebase_interactive::forget_leftover(repo.git_dir());
    }
    sort(&mut status);
    Ok(status)
}

/// What `git status` printed, from [`drain`]'s channel `rx`, waiting up to `timeout`. A
/// child that does not finish in time and output that could not be read (no pipe, or the
/// read failed and the channel closed) are told apart.
fn waited(rx: Option<&mpsc::Receiver<Vec<u8>>>, timeout: Duration) -> Result<Vec<u8>> {
    let unread = || {
        CoreError::new(
            ErrorKind::GitFailed,
            "Could not read the output of git status.",
        )
    };
    match rx.map(|rx| rx.recv_timeout(timeout)) {
        Some(Ok(bytes)) => Ok(bytes),
        Some(Err(mpsc::RecvTimeoutError::Timeout)) => Err(CoreError::new(
            ErrorKind::GitFailed,
            timeout_message(timeout),
        )),
        Some(Err(mpsc::RecvTimeoutError::Disconnected)) | None => Err(unread()),
    }
}

/// Reads `pipe` to its end on its own thread; the bytes arrive on the returned channel.
/// Reading both pipes this way keeps a chatty child from blocking on a full pipe.
fn drain(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if pipe.read_to_end(&mut bytes).is_ok() {
            let _ = tx.send(bytes);
        }
    });
    rx
}

/// Parses `git status --porcelain=v2 -z` output. Records end in NUL; a path is the last
/// field of its record and may hold any byte but NUL, so it is never split on spaces.
fn parse_porcelain_v2(out: &[u8]) -> Result<Status> {
    let malformed = |record: &[u8]| CoreError {
        kind: ErrorKind::GitFailed,
        message: "git status printed something GitPerseus does not understand.".into(),
        detail: Some(String::from_utf8_lossy(record).into_owned()),
        log_entry: None,
        access: None,
    };
    let mut status = Status::default();
    let mut records = out.split(|b| *b == 0).filter(|r| !r.is_empty());
    while let Some(record) = records.next() {
        match record[0] {
            // `1 XY sub mH mI mW hH hI path`
            b'1' => {
                let (xy, path) = fields(record, 8).ok_or_else(|| malformed(record))?;
                push_xy(&mut status, xy, path, None);
            }
            // `2 XY sub mH mI mW hH hI Xscore path`, then the original path as its own record.
            b'2' => {
                let (xy, path) = fields(record, 9).ok_or_else(|| malformed(record))?;
                let old = records.next().ok_or_else(|| malformed(record))?;
                push_xy(&mut status, xy, path, Some(old));
            }
            // `u XY sub m1 m2 m3 mW h1 h2 h3 path`
            b'u' => {
                let (_, path) = fields(record, 10).ok_or_else(|| malformed(record))?;
                status.conflicted.push(lossy(path.as_bstr()));
            }
            // `? path`
            b'?' => {
                let path = record.get(2..).ok_or_else(|| malformed(record))?;
                status
                    .unstaged
                    .push(change(path, None, ChangeKind::Untracked));
            }
            // `!` ignored (not requested) and `#` headers.
            _ => {}
        }
    }
    Ok(status)
}

/// Splits a record into its `XY` field and the path that follows `before_path` fields.
fn fields(record: &[u8], before_path: usize) -> Option<(&[u8], &[u8])> {
    let mut parts = record.splitn(before_path + 1, |b| *b == b' ');
    let _kind = parts.next()?;
    let xy = parts.next()?;
    let path = parts.nth(before_path - 2)?;
    (xy.len() == 2 && !path.is_empty()).then_some((xy, path))
}

/// Adds the index (`X`) and working tree (`Y`) halves of one porcelain entry.
fn push_xy(status: &mut Status, xy: &[u8], path: &[u8], old: Option<&[u8]>) {
    if let Some(kind) = porcelain_kind(xy[0]) {
        let old = (kind == ChangeKind::Renamed).then_some(old).flatten();
        status.staged.push(change(path, old, kind));
    }
    if let Some(kind) = porcelain_kind(xy[1]) {
        status.unstaged.push(change(path, None, kind));
    }
}

/// The change one porcelain status letter stands for; `None` for `.` (no change) and any
/// letter not listed.
fn porcelain_kind(code: u8) -> Option<ChangeKind> {
    Some(match code {
        b'M' => ChangeKind::Modified,
        b'T' => ChangeKind::TypeChanged,
        // A copy (`C`) is only reported with `-C`; it is a new file all the same.
        b'A' | b'C' => ChangeKind::Added,
        b'D' => ChangeKind::Deleted,
        b'R' => ChangeKind::Renamed,
        _ => return None,
    })
}

/// A `FileChange` from raw porcelain paths, decoded lossily.
fn change(path: &[u8], old: Option<&[u8]>, kind: ChangeKind) -> FileChange {
    FileChange {
        path: lossy(path.as_bstr()),
        old_path: old.map(|p| lossy(p.as_bstr())),
        kind,
    }
}

/// The status of `repo` computed in-process with `gix`, configured to match
/// [`status_with_git`]: untracked folders collapsed, ignored files left out, renames
/// detected between HEAD and the index. Never writes the index.
///
/// Reading every folder is what costs most in a large tree, so the search for untracked
/// files is split into several directory walks that run at once, each limited by
/// pathspec to its share of the tree, while tracked files are checked on other threads.
pub fn status_with_gix(repo: &Repo) -> Result<Status> {
    status_on(repo, &repo.gix_for_read()?)
}

/// [`status_with_gix`] on an open handle.
fn status_on(repo: &Repo, gix: &gix::Repository) -> Result<Status> {
    let index = gix.index_or_empty().map_err(|e| failed(&e))?;
    let precompose = gix
        .filesystem_options()
        .map_err(|e| failed(&e))?
        .precompose_unicode;
    let groups = walk_groups(repo.workdir(), &index, precompose)?;
    let (tracked, untracked) = std::thread::scope(|scope| {
        let walks: Vec<_> = groups
            .iter()
            .map(|patterns| {
                // A handle per walk thread, sharing this read's object store.
                let walker = gix.clone();
                let index = &index;
                scope.spawn(move || untracked_in(&walker, index, patterns))
            })
            .collect();
        let tracked = tracked_changes(gix, index.clone());
        let untracked: Result<Vec<Vec<FileChange>>> = walks
            .into_iter()
            .map(|walk| {
                walk.join().unwrap_or_else(|_| {
                    Err(CoreError::new(
                        ErrorKind::Internal,
                        "A directory walk stopped unexpectedly.",
                    ))
                })
            })
            .collect();
        (tracked, untracked)
    });
    let mut status = tracked?;
    status.unstaged.extend(untracked?.into_iter().flatten());
    status.in_progress = in_progress(repo.git_dir());
    status.rebase_step = rebase_step(repo);
    if status.in_progress.is_none() {
        crate::write::rebase_interactive::forget_leftover(repo.git_dir());
    }
    sort(&mut status);
    Ok(status)
}

/// Threads that compare tracked files with the index (mostly `lstat`).
const STAT_THREADS: usize = 8;
/// Directory walks that look for untracked files at the same time.
const WALKERS: usize = 6;
/// The most pathspecs the walks get in all; past it, fewer walks share the work.
const MAX_PATTERNS: usize = 256;

/// The error of an in-process status read that failed.
fn failed(e: &dyn std::fmt::Display) -> CoreError {
    read_error("Could not read the status.", e)
}

/// Staged changes, unstaged changes to tracked files, and conflicts.
fn tracked_changes(gix: &gix::Repository, index: gix::worktree::Index) -> Result<Status> {
    let items = gix
        .status(gix::progress::Discard)
        .map_err(|e| failed(&e))?
        .index(gix::worktree::IndexPersistedOrInMemory::Persisted(index))
        .untracked_files(gix::status::UntrackedFiles::None)
        .index_worktree_rewrites(None)
        .index_worktree_options_mut(|o| o.thread_limit = Some(STAT_THREADS))
        .into_iter(None)
        .map_err(|e| failed(&e))?;
    let mut status = Status::default();
    for item in items {
        match item.map_err(|e| failed(&e))? {
            gix::status::Item::TreeIndex(change) => {
                use gix::diff::index::Change as Diff;
                let staged = match &change {
                    Diff::Addition { location, .. } => file(location, None, ChangeKind::Added),
                    Diff::Deletion { location, .. } => file(location, None, ChangeKind::Deleted),
                    Diff::Modification {
                        location,
                        previous_entry_mode,
                        entry_mode,
                        ..
                    } => {
                        let kind = if kind_of(*previous_entry_mode) == kind_of(*entry_mode) {
                            ChangeKind::Modified
                        } else {
                            ChangeKind::TypeChanged
                        };
                        file(location, None, kind)
                    }
                    Diff::Rewrite {
                        source_location,
                        location,
                        copy,
                        ..
                    } => match copy {
                        true => file(location, None, ChangeKind::Added),
                        false => file(location, Some(source_location), ChangeKind::Renamed),
                    },
                };
                status.staged.push(staged);
            }
            gix::status::Item::IndexWorktree(WorktreeItem::Modification {
                rela_path,
                status: entry,
                ..
            }) => {
                let kind = match entry {
                    EntryStatus::Conflict { .. } => {
                        status.conflicted.push(lossy(rela_path.as_ref()));
                        continue;
                    }
                    EntryStatus::Change(Change::Removed) => ChangeKind::Deleted,
                    EntryStatus::Change(Change::Type { .. }) => ChangeKind::TypeChanged,
                    EntryStatus::Change(_) => ChangeKind::Modified,
                    // `git add -N`: Git lists it as added in the working tree (`.A`).
                    EntryStatus::IntentToAdd => ChangeKind::Added,
                    EntryStatus::NeedsUpdate(_) => continue,
                };
                status.unstaged.push(file(rela_path.as_ref(), None, kind));
            }
            // Untracked files come from the walks; rename tracking in the tree is off.
            gix::status::Item::IndexWorktree(_) => {}
        }
    }
    // A conflicted path's stages also differ from HEAD; Git lists it only as a conflict.
    status.conflicted.sort();
    status.conflicted.dedup();
    let conflicted = &status.conflicted;
    status
        .staged
        .retain(|c| conflicted.binary_search(&c.path).is_err());
    Ok(status)
}

/// Untracked files and folders matched by `patterns`.
fn untracked_in(
    gix: &gix::Repository,
    index: &gix::index::State,
    patterns: &[BString],
) -> Result<Vec<FileChange>> {
    let options = gix
        .dirwalk_options()
        .map_err(|e| failed(&e))?
        .emit_untracked(gix::dir::walk::EmissionMode::CollapseDirectory);
    let mut found = gix::dir::walk::delegate::Collect::default();
    gix.dirwalk(
        index,
        patterns,
        &AtomicBool::new(false),
        options,
        &mut found,
    )
    .map_err(|e| failed(&e))?;
    Ok(found
        .unorded_entries
        .into_iter()
        .filter(|(entry, _)| entry.status == gix::dir::entry::Status::Untracked)
        .filter_map(|(entry, _)| {
            let mut path = lossy(entry.rela_path.as_ref());
            if matches!(
                entry.disk_kind,
                Some(gix::dir::entry::Kind::Directory | gix::dir::entry::Kind::Repository)
            ) {
                // Git (normal untracked mode) does not list a folder that replaced a
                // tracked file of the same name; it lists only that file's deletion.
                if index.entry_by_path(entry.rela_path.as_ref()).is_some() {
                    return None;
                }
                path.push('/');
            }
            Some(FileChange {
                path,
                old_path: None,
                kind: ChangeKind::Untracked,
            })
        })
        .collect())
}

/// Splits the working tree into at most `WALKERS` groups of folders of similar size (by
/// tracked files), plus one group for the loose files of the folders that were split,
/// each group a list of literal pathspecs; an empty list walks the whole tree. Folders are split, largest first, until none
/// holds more than twice its share.
fn walk_groups(
    workdir: &Path,
    index: &gix::index::State,
    precompose: bool,
) -> Result<Vec<Vec<BString>>> {
    let mut dirs: Vec<(BString, usize)> = Vec::new();
    let mut files: Vec<BString> = Vec::new();
    let root = std::fs::read_dir(workdir).map_err(|e| failed(&e))?;
    list(
        root,
        BStr::new(""),
        index,
        precompose,
        &mut dirs,
        &mut files,
    );
    // Every pathspec is matched against every entry a walk visits, so the lists stay
    // short: a top folder with more entries than that is walked whole, by one walk.
    if dirs.len() + files.len() > MAX_PATTERNS {
        return Ok(vec![Vec::new()]);
    }
    // A folder is split only when it alone would hold up the other walks, and only if
    // its entries fit in the lists.
    let too_large = (2 * index.entries().len() / WALKERS).max(1);
    while let Some(largest) = (0..dirs.len()).max_by_key(|&i| dirs[i].1) {
        if dirs[largest].1 <= too_large {
            break;
        }
        let Ok(entries) = gix::path::from_bstr(dirs[largest].0.as_bstr())
            .map_err(|_| ())
            .and_then(|rel| std::fs::read_dir(workdir.join(rel)).map_err(|_| ()))
        else {
            break;
        };
        let (mut inner_dirs, mut inner_files) = (Vec::new(), Vec::new());
        let dir = dirs[largest].0.clone();
        list(
            entries,
            dir.as_bstr(),
            index,
            precompose,
            &mut inner_dirs,
            &mut inner_files,
        );
        if dirs.len() + files.len() + inner_dirs.len() + inner_files.len() > MAX_PATTERNS {
            break;
        }
        dirs.swap_remove(largest);
        dirs.append(&mut inner_dirs);
        files.append(&mut inner_files);
    }
    dirs.sort_by_key(|d| std::cmp::Reverse(d.1));
    let mut groups: Vec<(usize, Vec<BString>)> = vec![(0, Vec::new()); WALKERS.min(dirs.len())];
    for (dir, weight) in dirs {
        let lightest = groups
            .iter_mut()
            .min_by_key(|g| g.0)
            .expect("one group per folder at least");
        lightest.0 += weight.max(1);
        lightest.1.push(literal(dir.as_bstr()));
    }
    let mut out: Vec<Vec<BString>> = groups.into_iter().map(|(_, patterns)| patterns).collect();
    if !files.is_empty() {
        out.push(files.iter().map(|f| literal(f.as_bstr())).collect());
    }
    Ok(out)
}

/// Sorts the entries of the folder `parent` into folders (with how many tracked files each
/// holds) and everything else. `.git` is left to the walk, which never enters it.
fn list(
    entries: std::fs::ReadDir,
    parent: &BStr,
    index: &gix::index::State,
    precompose: bool,
    dirs: &mut Vec<(BString, usize)>,
    files: &mut Vec<BString>,
) {
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.eq_ignore_ascii_case(".git") {
            continue;
        }
        // Name folders as the walk will, which precomposes Unicode when Git does.
        let name = match precompose {
            true => gix::utils::str::precompose_os_string(name.into()),
            false => name.into(),
        };
        let Ok(name) = gix::path::os_str_into_bstr(&name) else {
            continue;
        };
        let mut path = BString::from(parent);
        if !path.is_empty() {
            path.push(b'/');
        }
        path.extend_from_slice(name);
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            let mut prefix = path.clone();
            prefix.push(b'/');
            let tracked = index
                .prefixed_entries_range(prefix.as_bstr())
                .map_or(0, |r| r.len());
            dirs.push((path, tracked));
        } else {
            files.push(path);
        }
    }
}

/// A pathspec that matches `path` (and, for a folder, everything in it) with no wildcards.
fn literal(path: &BStr) -> BString {
    let mut spec = BString::from(":(literal)");
    spec.extend_from_slice(path);
    spec
}

/// File (executable or not), symbolic link or submodule: a change between these is a type
/// change, a change of the executable bit is not.
fn kind_of(mode: gix::index::entry::Mode) -> gix::index::entry::Mode {
    use gix::index::entry::Mode;
    mode & (Mode::SYMLINK | Mode::COMMIT | Mode::DIR)
}

/// A `FileChange` from raw repository paths, decoded lossily.
fn file(path: &BStr, old: Option<&BStr>, kind: ChangeKind) -> FileChange {
    FileChange {
        path: lossy(path),
        old_path: old.map(lossy),
        kind,
    }
}

/// Which operation, if any, has left its marker in the git directory.
pub(crate) fn in_progress(git_dir: &Path) -> Option<OpKind> {
    let has = |name: &str| git_dir.join(name).exists();
    // `rebase-apply` without `applying` is a rebase; with it, `git am`, which is none of these.
    if has("rebase-merge") || has("rebase-apply") && !has("rebase-apply/applying") {
        Some(OpKind::Rebase)
    } else if has("MERGE_HEAD") {
        Some(OpKind::Merge)
    } else if has("CHERRY_PICK_HEAD") {
        Some(OpKind::CherryPick)
    } else if has("REVERT_HEAD") {
        Some(OpKind::Revert)
    } else {
        sequencer_in_progress(git_dir)
    }
}

/// How far the rebase in progress has come, from Git's own counters: `msgnum` and `end`
/// in `rebase-merge` (an interactive or merge-based rebase), `next` and `last` in
/// `rebase-apply`. `None` when there is no rebase or the counters cannot be read.
pub(crate) fn rebase_step(repo: &Repo) -> Option<RebaseStep> {
    let git_dir = repo.git_dir();
    let read = |dir: &str, name: &str| -> Option<u32> {
        std::fs::read_to_string(git_dir.join(dir).join(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    let (number, total) = if git_dir.join("rebase-merge").is_dir() {
        (
            read("rebase-merge", "msgnum")?,
            read("rebase-merge", "end")?,
        )
    } else if git_dir.join("rebase-apply").is_dir()
        && !git_dir.join("rebase-apply/applying").exists()
    {
        (read("rebase-apply", "next")?, read("rebase-apply", "last")?)
    } else {
        return None;
    };
    if number < 1 || number > total {
        return None;
    }
    use crate::write::rebase_interactive::{Stop, joined_after, stop_and_head_moved};
    // Read once: with the app's record there, it opens the repository and resolves HEAD.
    let (stop, head_moved) = stop_and_head_moved(repo);
    Some(RebaseStep {
        number,
        total,
        drops_joined: joined_after(repo, stop),
        message_refused: stop == Stop::MessageRefused,
        head_moved,
    })
}

/// A cherry-pick or revert of several commits that stopped between two of them (its
/// current commit was committed by hand, say) has no `CHERRY_PICK_HEAD` or `REVERT_HEAD`,
/// only Git's `sequencer/todo`. Git reads the first command there, as here: `pick` (or
/// `p`) or `revert`, followed by a space or tab.
fn sequencer_in_progress(git_dir: &Path) -> Option<OpKind> {
    let todo = std::fs::read(git_dir.join("sequencer/todo")).ok()?;
    let start = todo
        .iter()
        .position(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))?;
    let line = &todo[start..];
    let command =
        |name: &[u8]| line.starts_with(name) && matches!(line.get(name.len()), Some(b' ' | b'\t'));
    if command(b"pick") || command(b"p") {
        Some(OpKind::CherryPick)
    } else if command(b"revert") {
        Some(OpKind::Revert)
    } else {
        None
    }
}

/// Puts every list in path order, and each conflicted path once, as `Status` promises.
fn sort(status: &mut Status) {
    status.staged.sort_by(|a, b| a.path.cmp(&b.path));
    status.unstaged.sort_by(|a, b| a.path.cmp(&b.path));
    status.conflicted.sort();
    status.conflicted.dedup();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_records_are_parsed_by_bytes() {
        let out = b"1 .M N... 100644 100644 100644 aa aa -dash with space\0\
2 R. N... 100644 100644 100644 aa aa R100 new\nname\0old \"q\"\0\
u UU N... 100644 100644 100644 100644 aa bb cc both\0\
? dir/\0! ignored\0";
        let s = parse_porcelain_v2(out).unwrap();
        assert_eq!(s.unstaged[0].path, "-dash with space");
        assert_eq!(s.unstaged[0].kind, ChangeKind::Modified);
        assert_eq!(s.staged[0].path, "new\nname");
        assert_eq!(s.staged[0].old_path.as_deref(), Some("old \"q\""));
        assert_eq!(s.conflicted, ["both"]);
        assert_eq!(s.unstaged[1].path, "dir/");
        assert_eq!(s.unstaged.len(), 2);
    }

    #[test]
    fn a_read_failure_and_a_timeout_get_different_sentences() {
        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        drop(tx);
        let failed = waited(Some(&rx), Duration::from_secs(10)).unwrap_err();
        assert_eq!(failed.message, "Could not read the output of git status.");
        assert_eq!(
            waited(None, Duration::from_secs(10)).unwrap_err().message,
            "Could not read the output of git status."
        );
        let (_tx, rx) = mpsc::channel::<Vec<u8>>();
        let late = waited(Some(&rx), Duration::from_millis(10)).unwrap_err();
        assert_eq!(late.message, "git status did not finish within 0 seconds.");
        let (tx, rx) = mpsc::channel();
        tx.send(b"out".to_vec()).unwrap();
        assert_eq!(waited(Some(&rx), Duration::from_secs(1)).unwrap(), b"out");
    }

    /// A run stopped at the time limit is tried once more, and only once; any other
    /// failure, or a success, is the answer at once.
    #[test]
    fn a_timed_out_status_is_tried_once_more() {
        let late = || {
            Err(CoreError::new(
                ErrorKind::GitFailed,
                timeout_message(GIT_STATUS_TIMEOUT),
            ))
        };
        let ok = || Ok(Status::default());
        let mut runs = 0;
        let answer = retried_once(|| {
            runs += 1;
            if runs == 1 { late() } else { ok() }
        });
        assert!(answer.is_ok());
        assert_eq!(runs, 2);
        let mut runs = 0;
        let answer = retried_once(|| {
            runs += 1;
            late()
        });
        assert_eq!(
            answer.unwrap_err().message,
            "git status did not finish within 10 seconds."
        );
        assert_eq!(runs, 2);
        let mut runs = 0;
        let answer = retried_once(|| {
            runs += 1;
            Err(CoreError::new(ErrorKind::GitFailed, "git status failed."))
        });
        assert_eq!(answer.unwrap_err().message, "git status failed.");
        assert_eq!(runs, 1);
        let mut runs = 0;
        assert!(
            retried_once(|| {
                runs += 1;
                ok()
            })
            .is_ok()
        );
        assert_eq!(runs, 1);
    }

    /// A status read opens one handle (and reads the configuration once), not one for
    /// the route and another for the read.
    #[test]
    fn a_status_read_opens_one_handle() {
        let dir = tempfile::tempdir().unwrap();
        let ok = crate::test_env::git(dir.path())
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::write(dir.path().join("a.txt"), "a\n").unwrap();
        let repo = Repo::open_isolated(dir.path()).unwrap();
        let git = GitStatus {
            git: crate::platform::locate_git().unwrap(),
            env: EnvSource::fixed(crate::test_env::git_env(dir.path())),
        };
        let opened = || crate::repo::HANDLES_OPENED.with(|n| n.get());
        let before = opened();
        let read = status(&repo, &git).unwrap();
        assert_eq!(read.unstaged.len(), 1);
        assert_eq!(opened() - before, 1);
    }

    #[test]
    fn a_truncated_record_is_an_error() {
        assert!(parse_porcelain_v2(b"1 .M N...\0").is_err());
    }
}

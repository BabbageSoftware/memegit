//! Staging, unstaging and discarding: what goes into the next commit, down to single
//! lines, and throwing working-tree changes away.
//!
//! Paths are always literal (`GIT_LITERAL_PATHSPECS=1`): a file named `*.txt`, `:(top)x`
//! or `--force` is that one file. Where the command can read them, paths go through
//! standard input, NUL-separated, so any number fit.
//!
//! Every path from the interface is checked to lie inside the repository
//! (`Repo::check_relative`) before Git runs. `discard` plans inside its write turn and
//! deletes nothing when any one path fails its checks; line staging proves its patch, and
//! checks the index afterwards, putting the entry back when it is not what was proven.

use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use std::path::Path;

use gix::bstr::ByteSlice;
use gix::hash::ObjectId;
use gix::index::entry::Stage;
use gix::objs::tree::EntryKind;

use crate::read::commits::ChangeKind;
use crate::read::diff::{self, FileDiff, TreeEntry, WorktreeSide};
use crate::write::patch::{self, LineSelection};
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result, platform};

/// What a discard that names a submodule answers, with nothing discarded: GitPerseus never
/// changes the files inside a submodule, and Git cannot discard the entry otherwise.
pub const SUBMODULE_NOT_DISCARDED: &str = "GitPerseus does not change files inside a \
    submodule. Open the submodule as its own repository to discard changes there. Nothing \
    was discarded.";

/// Makes every pathspec Git reads a literal path.
const LITERAL: (&str, &str) = ("GIT_LITERAL_PATHSPECS", "1");

/// `git clean` cannot read paths from standard input: its arguments are sent in groups
/// of at most this many bytes, far below the system's limit.
const MAX_ARG_BYTES: usize = 128 * 1024;

impl RepoWriter {
    /// Stages `paths` as they are in the working tree: changes, new files, and deletions.
    /// A folder entry (a path ending in `/`) stages the files inside it that are not ignored.
    pub async fn stage(&self, paths: &[String]) -> Result<()> {
        self.check_all(paths)?;
        if paths.is_empty() {
            return Ok(());
        }
        let spec = StepSpec {
            kind: StepKind::Stage,
            args: StepArgs::Paths(paths.to_vec()),
        };
        self.step(spec, async |turn| {
            turn.run(from_stdin(&["add", "--all"], paths)).await?;
            Ok(())
        })
        .await
    }

    /// Returns `paths` in the index to their state in HEAD; with no commits yet, removes
    /// them from the index. The working tree is not touched.
    pub async fn unstage(&self, paths: &[String]) -> Result<()> {
        self.check_all(paths)?;
        if paths.is_empty() {
            return Ok(());
        }
        let spec = StepSpec {
            kind: StepKind::Unstage,
            args: StepArgs::Paths(paths.to_vec()),
        };
        // One turn: HEAD cannot change between the choice and the command.
        self.step(spec, async |turn| {
            // `restore` needs HEAD; `reset` also works on an unborn branch, but refreshes the
            // whole index afterwards, which costs tens of milliseconds in a large repository.
            // HEAD as the step's record read it moments ago in this turn.
            let unborn = match crate::steps::scope::current().and_then(|s| s.unborn()) {
                Some(unborn) => unborn,
                None => matches!(
                    crate::write::history_ops::check_handle(turn.repo())
                        .and_then(|gix| crate::repo::head_state(&gix))?,
                    HeadState::Unborn(_)
                ),
            };
            let args: &[&str] = if unborn {
                &["reset", "--quiet"]
            } else {
                &["restore", "--staged"]
            };
            turn.run(from_stdin(args, paths)).await?;
            Ok(())
        })
        .await
    }

    /// Stages the chosen lines of `path`'s unstaged diff. `stamp` is the [`FileDiff::stamp`]
    /// of the diff the lines were chosen from: when the file has changed since, nothing is
    /// staged.
    pub async fn stage_lines(
        &self,
        path: &str,
        stamp: &str,
        selection: &[LineSelection],
    ) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::StageLines,
            args: StepArgs::Path(path.into()),
        };
        self.step(spec, async |turn| {
            apply_lines(turn, path, stamp, selection, false).await
        })
        .await
    }

    /// Unstages the chosen lines of `path`'s staged diff; `stamp` as for
    /// [`RepoWriter::stage_lines`].
    pub async fn unstage_lines(
        &self,
        path: &str,
        stamp: &str,
        selection: &[LineSelection],
    ) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::UnstageLines,
            args: StepArgs::Path(path.into()),
        };
        self.step(spec, async |turn| {
            apply_lines(turn, path, stamp, selection, true).await
        })
        .await
    }

    /// Throws away working-tree changes. A tracked file returns to its content in the
    /// index (staged changes stay staged). An untracked file, symbolic link or folder entry
    /// (ending in `/`) named in `paths` is deleted: a named file even when it is ignored, but
    /// inside a named folder only files that are not ignored. A symbolic link is removed,
    /// never followed.
    ///
    /// Every path is checked first; if any is outside the repository, reached through a
    /// symbolic link or a file, neither tracked nor present, a tracked file that is now a
    /// folder, or a separate repository, nothing is discarded and the error names it. A
    /// checked-out submodule, or a path inside a submodule, named in `paths` is refused the
    /// same way, with [`SUBMODULE_NOT_DISCARDED`]: GitPerseus never changes the files inside
    /// one.
    pub async fn discard(&self, paths: &[String]) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let spec = StepSpec {
            kind: StepKind::Discard,
            args: StepArgs::Paths(paths.to_vec()),
        };
        // One turn from the plan to the last command, so the plan stays true.
        self.step(spec, async |turn| {
            let repo = turn.repo().clone();
            let owned = paths.to_vec();
            let plan = blocking(move || plan_discard(&repo, &owned)).await?;
            if !plan.tracked.is_empty() {
                turn.run(from_stdin(&["restore", "--worktree"], &plan.tracked))
                    .await?;
            }
            // A named file goes even when ignored (`-x`); a named folder keeps its ignored files.
            for group in arg_groups(&plan.files) {
                turn.run(literal(clean_args(&["-x"], group))).await?;
            }
            for group in arg_groups(&plan.folders) {
                turn.run(literal(clean_args(&["-d"], group))).await?;
            }
            Ok(())
        })
        .await
    }

    /// Validates every path before any Git command runs.
    fn check_all(&self, paths: &[String]) -> Result<()> {
        for path in paths {
            self.repo().check_relative(folder_name(path).0)?;
        }
        Ok(())
    }
}

/// Reads the diff, proves the patch and applies it within `turn`, then checks the index
/// holds exactly the expected bytes, putting the entry back if not.
async fn apply_lines(
    turn: &WriteTurn<'_>,
    path: &str,
    stamp: &str,
    selection: &[LineSelection],
    reverse: bool,
) -> Result<()> {
    let repo = turn.repo().clone();
    let (path, stamp, selection) = (path.to_owned(), stamp.to_owned(), selection.to_vec());
    let patch = blocking(move || line_patch(&repo, &path, &stamp, &selection, reverse)).await?;

    // Every line of a deleted file staged, or of an added file unstaged: the entry goes,
    // as the whole-file stage or unstage would do; a patch would leave an empty file.
    let cmd = if patch.removes {
        GitCmd::new(["update-index", "--force-remove", "--", patch.path.as_str()])
    } else {
        let mut args = vec![
            "apply",
            "--cached",
            "--whitespace=nowarn",
            "--no-ignore-whitespace",
        ];
        if reverse {
            args.push("--reverse");
        }
        let mut cmd = GitCmd::new(args.into_iter().chain(["-"]));
        cmd.stdin = Some(patch.text.into_bytes());
        cmd
    };
    // Git's own reason, if it refuses: the patch itself was proven exact.
    turn.run(cmd).await?;

    keep_or_put_back(turn, &patch.path, patch.before, patch.expected).await
}

/// Keeps the index entry for `path` if its blob is `expected` (no entry, for `None`);
/// otherwise puts `before` back
/// (removes the entry when there was none) and fails. Never expected to put anything
/// back: this is the guard that keeps a wrong index from staying. The command that puts
/// the entry back is recorded in the operation log like every other.
async fn keep_or_put_back(
    turn: &WriteTurn<'_>,
    path: &str,
    before: Option<IndexEntry>,
    expected: Option<ObjectId>,
) -> Result<()> {
    let repo = turn.repo().clone();
    let owned = path.to_owned();
    let now = blocking(move || index_entry(&repo, &owned)).await?;
    if now.map(|e| e.id) == expected {
        return Ok(());
    }
    // Never stopped: a cancel after `apply --cached` must not leave the wrong entry staged.
    let never = CancelToken::new();
    let restore = async {
        match before {
            // `--cacheinfo` cannot mark an entry intent-to-add: removed, then marked again.
            Some(e) if e.intent_to_add => {
                let remove = GitCmd::new(["update-index", "--force-remove", "--", path]);
                turn.run_cancellable(remove, &never).await?;
                let mark = literal(GitCmd::new([
                    "add",
                    "--force",
                    "--intent-to-add",
                    "--",
                    path,
                ]));
                turn.run_cancellable(mark, &never).await
            }
            Some(e) => {
                let put = GitCmd::new([
                    "update-index".to_owned(),
                    "--cacheinfo".to_owned(),
                    format!("{:06o},{},{path}", e.mode, e.id),
                ]);
                turn.run_cancellable(put, &never).await
            }
            None => {
                let remove = GitCmd::new(["update-index", "--force-remove", "--", path]);
                turn.run_cancellable(remove, &never).await
            }
        }
    };
    let (message, detail) = match restore.await {
        Ok(_) => (
            format!(
                "Nothing was staged: Git's result for {path:?} differed from the expected \
                 content, so its index entry was put back. Stage the whole file instead."
            ),
            None,
        ),
        Err(e) => (
            format!(
                "Staging went wrong: Git's result for {path:?} differed from the expected \
                 content, and its index entry could not be restored. Check what is staged \
                 for {path:?} before committing."
            ),
            Some(format!("Putting the entry back failed: {e}")),
        ),
    };
    Err(CoreError {
        kind: ErrorKind::Internal,
        message,
        detail,
        log_entry: None,
        access: None,
    })
}

/// A proven patch for one file's lines.
struct LinePatch {
    /// The file's path, checked to lie inside the repository. It reaches Git named in the
    /// patch's headers (on standard input); after `--` for `update-index --force-remove`
    /// and `add --intent-to-add`; and inside the `--cacheinfo` value (`MODE,ID,PATH`) when
    /// the entry is put back.
    path: String,
    /// The patch `git apply --cached` reads on standard input, proven to give `expected`.
    text: String,
    /// The index entry before the patch, to put back if the result is wrong.
    before: Option<IndexEntry>,
    /// The blob id the index entry must have afterwards; `None` when the entry goes.
    expected: Option<ObjectId>,
    /// True when the selection is the whole of a deleted file (staging) or of an added
    /// file (unstaging): the entry is removed instead of a patch applied.
    removes: bool,
}

/// Reads `path`'s diff now, checks it is the one the lines were chosen from, builds the
/// patch for `selection`, and proves it gives exactly the expected bytes.
fn line_patch(
    repo: &Repo,
    path: &str,
    stamp: &str,
    selection: &[LineSelection],
    reverse: bool,
) -> Result<LinePatch> {
    let side = if reverse {
        WorktreeSide::Staged
    } else {
        WorktreeSide::Unstaged
    };
    // One handle for every read before `git apply`; the index entry below is still read
    // fresh from disk on it.
    repo.check_relative(path)?;
    let gix = repo.gix_for_read()?;
    let (diff, sides, index) = diff::worktree_file_sides_in(repo, &gix, path, side)?;
    let changed = || {
        CoreError::new(
            ErrorKind::Internal,
            "The file changed. Refresh and select again.",
        )
    };
    if diff.stamp != stamp {
        return Err(changed());
    }
    let refuse = |message: String| Err(CoreError::new(ErrorKind::Internal, message));
    let plain = |kind: Option<EntryKind>| {
        matches!(
            kind,
            None | Some(EntryKind::Blob | EntryKind::BlobExecutable)
        )
    };
    if !plain(sides.old_kind) || !plain(sides.new_kind) {
        return refuse(format!(
            "{path:?} is a symbolic link or submodule; stage the whole file instead."
        ));
    }
    if diff::filter_driver_applies(&gix, &index, path)? {
        return refuse(format!(
            "{path:?} is managed by a filter (such as Git LFS); {} the whole file instead.",
            if reverse { "unstage" } else { "stage" }
        ));
    }
    if reverse && diff.kind == ChangeKind::Deleted {
        return refuse(format!(
            "{path:?} is staged for deletion; unstage the whole file instead."
        ));
    }
    let mode = new_file_mode(repo, &gix, &diff)?;
    let text = patch::build_with_mode(&diff, selection, reverse, mode)?;
    let expected = patch::prove(&diff, selection, reverse, &text, &sides.old, &sides.new)?;

    // The index entry the patch applies to must be the one the diff was read from.
    let hash = gix.object_hash();
    let (index_kind, index_bytes) = if reverse {
        (sides.new_kind, &sides.new)
    } else {
        (sides.old_kind, &sides.old)
    };
    let before = index_entry_on(&gix, path)?;
    let read_id = match index_kind {
        Some(_) => Some(diff::blob_id(hash, index_bytes)?),
        None => None,
    };
    if before.map(|e| e.id) != read_id {
        return Err(changed());
    }
    let whole_file = if reverse {
        ChangeKind::Added
    } else {
        ChangeKind::Deleted
    };
    let removes = diff.kind == whole_file && patch::selects_every_change(&diff, selection);
    Ok(LinePatch {
        path: path.to_owned(),
        text,
        before,
        expected: if removes {
            None
        } else {
            Some(diff::blob_id(hash, &expected)?)
        },
        removes,
    })
}

/// One unconflicted index entry.
#[derive(Clone, Copy)]
struct IndexEntry {
    /// The entry's mode bits (`100644`, `100755`, …), as `--cacheinfo` writes them back.
    mode: u32,
    /// The blob the entry stages.
    id: ObjectId,
    /// Marked `git add --intent-to-add`: tracked, with nothing staged yet.
    intent_to_add: bool,
}

/// `path`'s entry in the index as it is on disk now (not a cached copy); `None` when the
/// index or the entry does not exist.
fn index_entry(repo: &Repo, path: &str) -> Result<Option<IndexEntry>> {
    index_entry_on(&repo.gix_for_read()?, path)
}

/// [`index_entry`] on the open handle `gix`: the index file is read again
/// (`open_index` never answers from the handle's copy).
fn index_entry_on(gix: &gix::Repository, path: &str) -> Result<Option<IndexEntry>> {
    if !gix.index_path().exists() {
        return Ok(None);
    }
    let index = gix.open_index().map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read the index.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })?;
    Ok(index
        .entry_by_path_and_stage(path.as_bytes().as_bstr(), Stage::Unconflicted)
        .map(|e| IndexEntry {
            mode: e.mode.bits(),
            id: e.id,
            intent_to_add: e.flags.contains(gix::index::entry::Flags::INTENT_TO_ADD),
        }))
}

/// The mode `git add` would give the untracked file `diff` describes.
fn new_file_mode(repo: &Repo, gix: &gix::Repository, diff: &FileDiff) -> Result<&'static str> {
    if diff.kind != ChangeKind::Untracked {
        return Ok("100644");
    }
    let trust_executable_bit = gix
        .config_snapshot()
        .boolean("core.fileMode")
        .unwrap_or(true);
    let file = repo.resolve_inside(&diff.path)?;
    Ok(if trust_executable_bit && platform::is_executable(&file) {
        "100755"
    } else {
        "100644"
    })
}

/// What `discard` will do, every path already checked.
#[derive(Debug)]
struct DiscardPlan {
    /// Tracked files (and submodules) returned to their index content by `git restore
    /// --worktree`.
    tracked: Vec<String>,
    /// Untracked files and symbolic links.
    files: Vec<String>,
    /// Untracked folder entries, each ending in `/`.
    folders: Vec<String>,
}

/// Sorts `paths` into what `discard` does with each, checking every one first: refused
/// as a whole, with nothing discarded, when one is outside the repository, unreadable, a
/// tracked file now a folder, a submodule now a file, inside something that is no longer
/// a folder, a separate repository, or neither tracked nor present.
fn plan_discard(repo: &Repo, paths: &[String]) -> Result<DiscardPlan> {
    let gix = repo.gix_for_read()?;
    let index = if gix.index_path().exists() {
        Some(gix.open_index().map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: "Could not read the index.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?)
    } else {
        None
    };
    let mut plan = DiscardPlan {
        tracked: Vec::new(),
        files: Vec::new(),
        folders: Vec::new(),
    };
    let refuse = |message: String| Err(CoreError::new(ErrorKind::Internal, message));
    for path in paths {
        let (name, is_folder) = folder_name(path);
        repo.check_relative(name)?;
        let mode = index
            .as_ref()
            .and_then(|i| i.entry_by_path(name.as_bytes().as_bstr()))
            .map(|e| e.mode);
        let tracked = mode.is_some();
        // A submodule (a commit entry) is a real folder. Discarding its changes would mean
        // changing the files inside it, which GitPerseus never does (a restore that recursed
        // into it would put back its files and empty its index), so nothing is discarded.
        let submodule = mode == Some(gix::index::entry::Mode::COMMIT);
        // A path inside a submodule (the interface lists only the submodule's entry): Git's
        // clean would not go in and the discard would only seem to have happened.
        let inside_submodule = index.as_ref().is_some_and(|index| {
            name.match_indices('/').any(|(at, _)| {
                index
                    .entry_by_path(name.as_bytes()[..at].as_bstr())
                    .is_some_and(|e| e.mode == gix::index::entry::Mode::COMMIT)
            })
        });
        if inside_submodule {
            return refuse(SUBMODULE_NOT_DISCARDED.into());
        }
        let disk = on_disk(repo.workdir(), name);
        match (tracked && !is_folder, disk) {
            (true, OnDisk::Folder) if submodule => return refuse(SUBMODULE_NOT_DISCARDED.into()),
            // Git's restore would put an empty folder in its place.
            (true, OnDisk::Other) if submodule => {
                return refuse(format!(
                    "{path:?} is a submodule but is now a file or a symbolic link; GitPerseus \
                     does not replace it. Nothing was discarded."
                ));
            }
            (_, OnDisk::Unreadable) => {
                return refuse(format!(
                    "GitPerseus could not look at {path:?} (no permission, or the disk could \
                     not be read). Nothing was discarded."
                ));
            }
            // Restoring would first delete what is there, or write through it.
            (true, OnDisk::Folder) => {
                return refuse(format!(
                    "{path:?} is tracked as a file but is now a folder; GitPerseus does not \
                     delete its contents. Nothing was discarded."
                ));
            }
            (_, OnDisk::Blocked) => {
                return refuse(format!(
                    "{path:?} is inside something that is no longer a folder (a file or a \
                     symbolic link); GitPerseus does not replace it. Nothing was discarded."
                ));
            }
            (true, OnDisk::Missing | OnDisk::Other) => plan.tracked.push(name.to_owned()),
            (false, OnDisk::Folder) if is_folder => {
                if repo
                    .workdir()
                    .join(name)
                    .join(".git")
                    .symlink_metadata()
                    .is_ok()
                {
                    return refuse(format!(
                        "{path:?} is a separate Git repository; GitPerseus does not delete \
                         it. Nothing was discarded."
                    ));
                }
                plan.folders.push(format!("{name}/"));
            }
            (false, OnDisk::Other) if !is_folder => plan.files.push(name.to_owned()),
            _ => {
                return refuse(format!(
                    "{path:?} is neither a tracked file nor in the working tree; nothing \
                     was discarded."
                ));
            }
        }
    }
    Ok(plan)
}

/// What the working tree holds at a path, found without following any symbolic link.
enum OnDisk {
    /// Nothing at the path, or a folder on the way is missing; no file or symbolic link
    /// stands in the way.
    Missing,
    /// A folder on the way is a file or a symbolic link (Git never looks beyond one).
    Blocked,
    /// A real folder, not a symbolic link to one.
    Folder,
    /// A file, symbolic link or other entry.
    Other,
    /// The entry, or a folder on the way, could not be looked at (no permission, a read
    /// error): never taken as missing.
    Unreadable,
}

/// The shared no-follow walk ([`diff::tree_entry_at`]).
fn on_disk(workdir: &Path, rel: &str) -> OnDisk {
    match diff::tree_entry_at(workdir, rel) {
        Ok(TreeEntry::Found(meta)) if meta.file_type().is_dir() => OnDisk::Folder,
        Ok(TreeEntry::Found(_)) => OnDisk::Other,
        Ok(TreeEntry::Blocked) => OnDisk::Blocked,
        Ok(TreeEntry::Missing) => OnDisk::Missing,
        Err(_) => OnDisk::Unreadable,
    }
}

/// `path` without one trailing `/`, and whether it had one (an untracked folder entry).
fn folder_name(path: &str) -> (&str, bool) {
    match path.strip_suffix('/') {
        Some(name) => (name, true),
        None => (path, false),
    }
}

/// `git <args> --pathspec-from-file=- --pathspec-file-nul --` with `paths` on standard
/// input, NUL-separated, read literally.
fn from_stdin(args: &[&str], paths: &[String]) -> GitCmd {
    let mut cmd = literal(GitCmd::new(args.iter().copied().chain([
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
        "--",
    ])));
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    cmd.stdin = Some(input);
    cmd
}

/// `cmd` with every pathspec read as a literal path (`LITERAL`).
fn literal(mut cmd: GitCmd) -> GitCmd {
    cmd.extra_env.push((LITERAL.0.into(), LITERAL.1.into()));
    cmd
}

/// `git clean -f -q <extra> -- <paths>`.
fn clean_args(extra: &[&str], paths: &[String]) -> GitCmd {
    GitCmd::new(
        ["clean", "-f", "-q"]
            .into_iter()
            .chain(extra.iter().copied())
            .chain(["--"])
            .map(str::to_owned)
            .chain(paths.iter().cloned()),
    )
}

/// `paths` in consecutive groups of at most [`MAX_ARG_BYTES`] bytes each.
fn arg_groups(paths: &[String]) -> Vec<&[String]> {
    let mut groups = Vec::new();
    let (mut start, mut bytes) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        if i > start && bytes + path.len() + 1 > MAX_ARG_BYTES {
            groups.push(&paths[start..i]);
            (start, bytes) = (i, 0);
        }
        bytes += path.len() + 1;
    }
    if start < paths.len() {
        groups.push(&paths[start..]);
    }
    groups
}

/// Runs file-system work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "A repository read stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use crate::oplog::OpLog;
    use crate::write::{EnvSource, GitRunner};

    /// `git args` in `dir` with no user or system config; returns trimmed stdout.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = crate::test_env::git(dir).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    #[tokio::test]
    async fn a_wrong_index_entry_is_put_back_and_logged() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join("f.txt"), "before\n").unwrap();
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        let repo = Repo::open_isolated(&dir).unwrap();
        let before = index_entry(&repo, "f.txt").unwrap();
        let oplog = Arc::new(OpLog::new(|_| {}));
        let env = crate::test_env::git_env(&dir);
        let git_at = platform::locate_git().unwrap();
        let runner = GitRunner::new(git_at, EnvSource::fixed(env), oplog.clone(), None, None);
        let writer = RepoWriter::new(repo.clone(), Arc::new(runner), 1);
        let elsewhere = diff::blob_id(gix::hash::Kind::Sha1, b"expected\n").unwrap();

        // As if Git had written other content than proven.
        std::fs::write(dir.join("f.txt"), "wrong\n").unwrap();
        git(&dir, &["add", "f.txt", "new.txt"]);
        let turn = writer.turn().await.unwrap();
        let err = keep_or_put_back(&turn, "f.txt", before, Some(elsewhere))
            .await
            .unwrap_err();
        assert!(err.message.contains("Nothing was staged"), "{err:?}");
        assert!(err.message.contains("was put back"), "{err:?}");
        assert!(err.detail.is_none(), "{err:?}");
        let err = keep_or_put_back(&turn, "new.txt", None, Some(elsewhere))
            .await
            .unwrap_err();
        assert!(err.message.contains("put back"), "{err:?}");
        drop(turn);

        assert_eq!(git(&dir, &["show", ":f.txt"]), "before");
        assert!(index_entry(&repo, "new.txt").unwrap().is_none());
        let log: Vec<String> = oplog.list().into_iter().map(|e| e.command).collect();
        assert!(
            log.iter()
                .any(|c| c.starts_with("git update-index --cacheinfo")),
            "{log:?}"
        );
        assert!(log.iter().any(|c| c.contains("--force-remove")), "{log:?}");

        // The right content is kept.
        git(&dir, &["add", "f.txt"]);
        let turn = writer.turn().await.unwrap();
        let now = index_entry(&repo, "f.txt").unwrap().unwrap().id;
        keep_or_put_back(&turn, "f.txt", before, Some(now))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_failed_put_back_says_the_entry_could_not_be_restored() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join("f.txt"), "wrong\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        let repo = Repo::open_isolated(&dir).unwrap();
        let oplog = Arc::new(OpLog::new(|_| {}));
        let env = crate::test_env::git_env(&dir);
        let git_at = platform::locate_git().unwrap();
        let runner = GitRunner::new(git_at, EnvSource::fixed(env), oplog, None, None);
        let writer = RepoWriter::new(repo.clone(), Arc::new(runner), 1);
        let elsewhere = diff::blob_id(gix::hash::Kind::Sha1, b"expected\n").unwrap();
        let before = index_entry(&repo, "f.txt").unwrap();
        // A held index lock makes `update-index` fail.
        std::fs::write(dir.join(".git/index.lock"), "").unwrap();

        let turn = writer.turn().await.unwrap();
        let err = keep_or_put_back(&turn, "f.txt", before, Some(elsewhere))
            .await
            .unwrap_err();
        assert!(!err.message.contains("was put back"), "{err:?}");
        assert!(err.message.contains("could not be restored"), "{err:?}");
        assert!(err.message.contains("\"f.txt\""), "{err:?}");
        assert!(err.message.contains("Check"), "{err:?}");
        assert!(
            err.detail
                .as_deref()
                .is_some_and(|d| d.starts_with("Putting the entry back failed:")),
            "{err:?}"
        );
    }

    /// A writer of a fresh repository in `dir` with `files` written and added.
    fn writer_with(dir: &Path, files: &[(&str, &str)]) -> (Repo, RepoWriter) {
        git(dir, &["init", "-q"]);
        for (name, content) in files {
            std::fs::write(dir.join(name), content).unwrap();
        }
        let repo = Repo::open_isolated(dir).unwrap();
        let env = crate::test_env::git_env(dir);
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(env),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        let writer = RepoWriter::new(repo.clone(), Arc::new(runner), 1);
        (repo, writer)
    }

    /// The put-back runs even when the turn's token has fired: a cancel between
    /// `apply --cached` and the put-back would otherwise leave the wrong entry staged.
    #[tokio::test]
    async fn the_entry_is_put_back_even_after_the_turn_was_cancelled() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        let (repo, writer) = writer_with(&dir, &[("f.txt", "before\n")]);
        git(&dir, &["add", "f.txt"]);
        let before = index_entry(&repo, "f.txt").unwrap();
        std::fs::write(dir.join("f.txt"), "wrong\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        let elsewhere = diff::blob_id(gix::hash::Kind::Sha1, b"expected\n").unwrap();

        let cancel = CancelToken::new();
        let turn = writer.turn_cancellable(&cancel).await.unwrap();
        cancel.cancel();
        let err = keep_or_put_back(&turn, "f.txt", before, Some(elsewhere))
            .await
            .unwrap_err();
        drop(turn);

        assert!(err.message.contains("was put back"), "{err:?}");
        assert_eq!(git(&dir, &["show", ":f.txt"]), "before");
    }

    /// An intent-to-add entry is put back intent-to-add, not as a staged empty file.
    #[tokio::test]
    async fn an_intent_to_add_entry_is_put_back_intent_to_add() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        let (repo, writer) = writer_with(&dir, &[("new.txt", "one\ntwo\n")]);
        git(&dir, &["add", "--intent-to-add", "new.txt"]);
        let before = index_entry(&repo, "new.txt").unwrap();
        assert!(before.is_some_and(|e| e.intent_to_add));
        git(&dir, &["add", "new.txt"]);
        let elsewhere = diff::blob_id(gix::hash::Kind::Sha1, b"expected\n").unwrap();

        let turn = writer.turn().await.unwrap();
        let err = keep_or_put_back(&turn, "new.txt", before, Some(elsewhere))
            .await
            .unwrap_err();
        drop(turn);

        assert!(err.message.contains("was put back"), "{err:?}");
        let now = index_entry(&repo, "new.txt").unwrap();
        assert!(now.is_some_and(|e| e.intent_to_add));
        // Nothing staged for the commit: the file is only marked to be added.
        assert_eq!(git(&dir, &["diff", "--cached", "--name-only"]), "");
    }

    #[test]
    fn arg_groups_stay_under_the_limit_and_keep_every_path_in_order() {
        let paths: Vec<String> = (0..10_000)
            .map(|i| format!("dir/file-{i:05}.txt"))
            .collect();
        let groups = arg_groups(&paths);
        assert!(groups.len() > 1);
        for g in &groups {
            assert!(g.iter().map(|p| p.len() + 1).sum::<usize>() <= MAX_ARG_BYTES);
        }
        let joined: Vec<&String> = groups.iter().flat_map(|g| g.iter()).collect();
        assert_eq!(joined, paths.iter().collect::<Vec<_>>());
        assert!(arg_groups(&[]).is_empty());
    }

    #[test]
    fn folder_name_strips_one_slash() {
        assert_eq!(folder_name("dir/"), ("dir", true));
        assert_eq!(folder_name("dir"), ("dir", false));
        assert_eq!(folder_name("dir//"), ("dir/", true));
    }

    /// Building a line patch opens one repository handle, for a tracked file
    /// and an untracked one.
    #[test]
    fn a_line_patch_opens_one_handle() {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        git(&dir, &["init", "-q"]);
        std::fs::write(dir.join("f.txt"), "a\nb\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        std::fs::write(dir.join("f.txt"), "a\nB\n").unwrap();
        std::fs::write(dir.join("new.txt"), "new\n").unwrap();
        let repo = Repo::open_isolated(&dir).unwrap();
        let opened = || crate::repo::HANDLES_OPENED.with(|n| n.get());
        for path in ["f.txt", "new.txt"] {
            let d = diff::worktree_file(&repo, path, WorktreeSide::Unstaged).unwrap();
            let crate::read::diff::DiffBody::Text(hunks) = &d.body else {
                panic!("a text diff");
            };
            let selection: Vec<LineSelection> = hunks
                .iter()
                .enumerate()
                .map(|(h, hunk)| LineSelection {
                    hunk: h as u32,
                    lines: hunk
                        .lines
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| l.kind != crate::read::diff::LineKind::Context)
                        .map(|(i, _)| i as u32)
                        .collect(),
                })
                .collect();
            let before = opened();
            line_patch(&repo, path, &d.stamp, &selection, false).unwrap();
            assert_eq!(opened() - before, 1, "{path}");
        }
    }
}

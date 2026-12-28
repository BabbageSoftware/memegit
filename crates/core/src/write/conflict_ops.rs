//! Finishing an operation that stopped: continue, skip or abort it, and resolve its
//! conflicted files one by one, by taking one side whole, by marking the working-tree
//! content as the resolution, or by saving an edited file.
//!
//! Each method holds one write turn for its checks, its commands and the reading of
//! their outcome. Paths from the interface are checked with [`Repo::check_relative`]
//! and reach Git only as exact paths: after `--` (plumbing that takes no pathspecs), in the
//! `--cacheinfo` value of `git update-index`, or, for `git rm`, under `--literal-pathspecs`,
//! so `*.txt` or `--theirs` is that one file.

use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use std::io::Write;
use std::path::{Path, PathBuf};

use gix::bstr::{BStr, ByteSlice};
use gix::index::entry::Stage;
use serde::Deserialize;

use crate::read::diff::{self, MAX_DIFF_BYTES, TreeEntry};
use crate::read::status::{OpKind, Status};
use crate::write::history_ops::{
    OpOutcome, after_failure, op_name, read_status, refused, run_may_stop, still_in_progress,
};
use crate::write::rebase_interactive;
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result, platform};

/// One side of a conflict, in Git's own meaning: `Ours` is the branch that was checked
/// out when the operation started (during a rebase, the branch being rebased onto) and
/// `Theirs` the commit being merged, picked or reverted (during a rebase, the commit
/// being replayed). The interface relabels them for a rebase.
#[derive(Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConflictSide {
    /// Index stage 2: the branch checked out when the operation started (during a rebase,
    /// the branch being rebased onto).
    Ours,
    /// Index stage 3: the commit being merged, picked or reverted (during a rebase, the
    /// commit being replayed).
    Theirs,
}

/// Why Continue of a rebase did not go on: Git refused over changes to tracked files it was
/// not given (the two lines of [`GIT_UNSTAGED`] on standard output).
pub const UNSTAGED: &str = "Stage your changes or discard them, then continue.";

/// Why Continue of a rebase the app started did not run: a hook or signing refused the typed
/// message of a commit Git made, and something is staged. Continue commits the message only;
/// Git's own continue would then make a second commit, for the staged change, with that
/// same message.
pub const STAGED_AT_REFUSED_MESSAGE: &str = "Continue tries again only the message you typed, not the changes you staged. Stash them first, then continue.";

/// What Git prints on standard output when it refuses to continue a rebase over changes to
/// tracked files it was not given (`git rebase --continue`, before anything else; changes
/// inside submodules do not count), each a whole line.
const GIT_UNSTAGED: [&str; 2] = [
    "You must edit all merge conflicts and then",
    "mark them as resolved using git add",
];

/// The question a continue that drops squashed commits needs answered.
const CONTINUE_DROPS: &str =
    "Nothing is left of this commit. Continuing drops it and the commits squashed into it.";
/// The question a skip that drops squashed commits needs answered.
const SKIP_DROPS: &str = "Skipping this commit also drops the commits squashed into it.";

/// The answer to a continue or skip that would drop squashed commits without the person's
/// agreement: nothing was run.
fn confirm_drop(question: &str) -> CoreError {
    CoreError::new(ErrorKind::ConfirmDrop, question)
}

/// Runs `amend` ([`rebase_interactive::amend_refused_message`]) in `turn`. Refused by a hook
/// (exit code 1) the error says [`rebase_interactive::MESSAGE_REFUSED`]; Git's own failure
/// (exit code 128: a signing failure, an `index.lock` in the way) says
/// [`rebase_interactive::AMEND_FAILED`], Git's words in the detail; any other (a
/// refused prompt, Git not starting) is told as what it is.
async fn amend_again(turn: &WriteTurn<'_>, amend: GitCmd) -> Result<()> {
    let args = amend.args.clone();
    let out = match turn.run(amend).await {
        Ok(out) => out,
        Err(mut e) if e.kind == ErrorKind::GitFailed => {
            e.message = rebase_interactive::AMEND_FAILED.into();
            return Err(e);
        }
        Err(e) => return Err(e),
    };
    if out.code == 0 {
        return Ok(());
    }
    let mut err = turn.failure(&out, &args);
    if err.kind == ErrorKind::GitFailed {
        err.message = rebase_interactive::MESSAGE_REFUSED.into();
    }
    Err(err)
}

/// `git rebase --continue` (`cmd`) in `turn`, as [`run_may_stop`] runs it, except that
/// Git's refusal over unstaged changes is told as [`UNSTAGED`].
async fn continue_rebase(turn: &WriteTurn<'_>, mut cmd: GitCmd) -> Result<OpOutcome> {
    cmd.ok_codes = vec![0, 1];
    let args = cmd.args.clone();
    let out = match turn.run(cmd).await {
        Ok(out) => out,
        Err(e) if e.kind == ErrorKind::GitFailed => return after_failure(turn, e).await,
        Err(e) => return Err(e),
    };
    if out.code == 0 {
        return Ok(OpOutcome::Done);
    }
    let mut err = turn.failure(&out, &args);
    if err.kind != ErrorKind::GitFailed {
        return Err(err);
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    if lines.windows(2).any(|w| w == GIT_UNSTAGED) {
        err.message = UNSTAGED.into();
        return Err(err);
    }
    after_failure(turn, err).await
}

/// Whether Git's own check before `git rebase --continue` finds changes to tracked files it
/// was not given: a diff of the working tree against the index, submodules left out as Git
/// leaves them, the index not written.
async fn unstaged_now(turn: &WriteTurn<'_>) -> Result<bool> {
    let mut cmd = GitCmd::new([
        "diff",
        "--quiet",
        "--ignore-submodules",
        "--no-ext-diff",
        "--no-textconv",
    ]);
    cmd.ok_codes = vec![0, 1];
    cmd.extra_env
        .push(("GIT_OPTIONAL_LOCKS".into(), "0".into()));
    Ok(turn.run(cmd).await?.code == 1)
}

impl RepoWriter {
    /// Continues the operation in progress (`git merge|rebase|cherry-pick|revert
    /// --continue`), keeping the message Git prepared. Refused, with nothing run, when
    /// nothing is in progress or a conflicted path is left. `Conflicts` when a later
    /// commit of a rebase, cherry-pick or revert stops again; a stop with no conflicted
    /// path (a failing hook, an empty commit) is a `GitFailed` error and the operation
    /// stays in progress.
    ///
    /// At a stopped rebase the app started (see [`rebase_interactive::stop`]):
    /// - when Git has not made the stopped commit and nothing is staged, the commits
    ///   squashed into it go with it; without `drop_squashed` (the person agreed) nothing
    ///   is run and the answer is `ConfirmDrop`;
    /// - when a hook or signing refused the typed message of a commit Git made, that
    ///   message is committed again first; refused again, [`rebase_interactive::MESSAGE_REFUSED`].
    ///   With something staged there, nothing is run: [`STAGED_AT_REFUSED_MESSAGE`].
    ///
    /// When Git refuses over unstaged changes, the error says [`UNSTAGED`] and the todo
    /// list is as it was.
    pub async fn op_continue(&self, drop_squashed: bool) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Continue,
            args: StepArgs::None,
        };
        self.step(spec, async |turn| {
            let status = read_status(turn).await?;
            let kind = in_progress(&status, "continue")?;
            if !status.conflicted.is_empty() {
                let count = status.conflicted.len();
                let files = if count == 1 {
                    "file still has"
                } else {
                    "files still have"
                };
                return Err(refused(format!(
                    "{count} {files} conflicts. Resolve each one before continuing the {}.",
                    op_name(kind)
                )));
            }
            // A run killed earlier left the app's folder where it put it: tidied first.
            rebase_interactive::tidy(turn.repo().git_dir());
            // The amend below commits the typed message only; what is staged would become a
            // second commit with the same message.
            if kind == OpKind::Rebase
                && !status.staged.is_empty()
                && rebase_interactive::stop(turn.repo()) == rebase_interactive::Stop::MessageRefused
            {
                return Err(refused(STAGED_AT_REFUSED_MESSAGE));
            }
            // Git has not made the stopped commit and nothing is staged: Git makes none,
            // and the commits squashed into it go with it, once the person agreed.
            let drops = kind == OpKind::Rebase
                && status.staged.is_empty()
                && rebase_interactive::joined_after_stop(turn.repo());
            if drops && !drop_squashed {
                // Git would refuse over unstaged changes: the question would be for nothing.
                if unstaged_now(turn).await? {
                    return Err(refused(UNSTAGED));
                }
                return Err(confirm_drop(CONTINUE_DROPS));
            }
            // A hook or signing refused the typed message of a commit Git made: it is
            // committed again before Git goes on, which would go on without it.
            if kind == OpKind::Rebase
                && let Some(amend) = rebase_interactive::amend_refused_message(turn.repo())
            {
                amend_again(turn, amend).await?;
            }
            let mut cmd = GitCmd::new([command(kind), "--continue"]);
            let finish = rebase_interactive::finishing(turn.repo(), kind, drops, &mut cmd);
            let outcome = if kind == OpKind::Rebase {
                continue_rebase(turn, cmd).await
            } else {
                run_may_stop(turn, cmd).await
            };
            let ended = finish.ended(turn, outcome).await;
            // What automatic resolution kept belongs to this stop only.
            crate::resolve::ops::tidy(turn.repo());
            ended
        })
        .await
    }

    /// Skips the commit a rebase, cherry-pick or revert stopped at (`git rebase|
    /// cherry-pick|revert --skip`), dropping its changes, the conflicted files' content
    /// included, and goes on with the next. A merge has no commit to skip and is refused,
    /// as is a repository with nothing in progress. The outcome as for
    /// [`RepoWriter::op_continue`]. At a stop of a rebase the app started where Git has not
    /// made the commit, the commits squashed into it go with it; without `drop_squashed`
    /// nothing is run and the answer is `ConfirmDrop`.
    pub async fn op_skip(&self, drop_squashed: bool) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Skip,
            args: StepArgs::None,
        };
        self.step(spec, async |turn| {
            let status = read_status(turn).await?;
            let kind = in_progress(&status, "skip")?;
            if kind == OpKind::Merge {
                return Err(refused(
                    "A merge has no commit to skip. Continue it or abort it.",
                ));
            }
            // A run killed earlier left the app's folder where it put it: tidied first.
            rebase_interactive::tidy(turn.repo().git_dir());
            // Git has not made the stopped commit: the commits squashed into it go with
            // it, once the person agreed. A commit made already stays, and they fold in.
            let drops =
                kind == OpKind::Rebase && rebase_interactive::joined_after_stop(turn.repo());
            if drops && !drop_squashed {
                return Err(confirm_drop(SKIP_DROPS));
            }
            let mut cmd = GitCmd::new([command(kind), "--skip"]);
            let finish = rebase_interactive::finishing(turn.repo(), kind, drops, &mut cmd);
            // A skip that failed with the stop where it was did nothing: its conflicts are
            // the stop's own, not a new stop's.
            let before = stop_identity(turn.repo());
            let outcome = match turn.run(cmd).await {
                Ok(_) => Ok(OpOutcome::Done),
                Err(e) if e.kind == ErrorKind::GitFailed => {
                    if stop_identity(turn.repo()) == before {
                        Err(still_in_progress(e, kind))
                    } else {
                        after_failure(turn, e).await
                    }
                }
                Err(e) => Err(e),
            };
            let ended = finish.ended(turn, outcome).await;
            crate::resolve::ops::tidy(turn.repo());
            ended
        })
        .await
    }

    /// Abandons the operation in progress with Git's own abort (`git merge|rebase|
    /// cherry-pick|revert --abort`); GitPerseus never resets or cleans by itself. HEAD and
    /// the branch return to where they were before the operation started, and the files
    /// the operation changed, conflicted ones and their edits included, return to that
    /// state. Uncommitted changes that existed before it started, in files it did not
    /// touch, are kept, and untracked files are kept (Git's `reset --merge` behaviour:
    /// a merge or pick refuses to start when it would overwrite local changes, and a
    /// rebase refuses to start with any). A cherry-pick or revert of several commits is
    /// not rewound past a commit made by hand since its last pick (Git warns "You seem to
    /// have moved HEAD" and only ends the sequence). Refused when nothing is in progress.
    pub async fn op_abort(&self) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Abort,
            args: StepArgs::None,
        };
        self.step(spec, async |turn| {
            let status = read_status(turn).await?;
            let kind = in_progress(&status, "abort")?;
            rebase_interactive::tidy(turn.repo().git_dir());
            let aborted = turn
                .run(GitCmd::new([command(kind), "--abort"]))
                .await
                .map(|_| ());
            crate::resolve::ops::tidy(turn.repo());
            aborted
        })
        .await
    }

    /// Resolves the conflicted `path` by taking `side` whole: afterwards the path is no
    /// longer conflicted and the working tree and the index hold exactly that side's
    /// version (file, executable file, symbolic link or binary content alike; where a
    /// filter driver is configured, the index holds what Git stores for that file, as
    /// `git add` would stage it). When that
    /// side deleted the path, the file is removed and its removal staged. Nothing but
    /// `path` changes in the working tree and the index. An automatic resolution's record of
    /// `path` stays until the stop ends: the undo of this step puts back the file and its
    /// conflict, and the record's hash check decides whether it is listed again.
    ///
    /// Refused, with nothing changed, when `path` is not conflicted, when either side is
    /// a submodule (resolve those in a terminal), when the working tree holds a folder at
    /// `path`, or when a parent folder of `path` is a symbolic link.
    pub async fn conflict_take(&self, path: &str, side: ConflictSide) -> Result<()> {
        let kind = match side {
            ConflictSide::Ours => StepKind::TakeOurs,
            ConflictSide::Theirs => StepKind::TakeTheirs,
        };
        let spec = StepSpec {
            kind,
            args: StepArgs::Path(path.into()),
        };
        self.step(spec, async |turn| {
            let repo = turn.repo();
            let stages = conflict_stages(repo, path)?;
            if stages.iter().flatten().any(|e| e.mode.is_submodule()) {
                return Err(refused(format!(
                    "{path:?} is a submodule. GitPerseus cannot take a side for a submodule; \
                     resolve it in a terminal."
                )));
            }
            match tree_entry(repo, path)? {
                TreeEntry::Blocked => return Err(beyond_link(path)),
                TreeEntry::Found(meta) if meta.is_dir() => {
                    return Err(refused(format!(
                        "The working tree has a folder at {path:?}. Move it away first, so \
                         taking a side cannot delete what is in it."
                    )));
                }
                TreeEntry::Found(_) | TreeEntry::Missing => {}
            }
            let (stage, chosen) = match side {
                ConflictSide::Ours => ("--stage=2", stages[1]),
                ConflictSide::Theirs => ("--stage=3", stages[2]),
            };
            match chosen {
                Some(entry) => {
                    // The working tree first: if that fails, the path stays conflicted.
                    turn.run(GitCmd::new([
                        "checkout-index",
                        "--force",
                        stage,
                        "--",
                        path,
                    ]))
                    .await?;
                    let info = format!("{:o},{},{path}", entry.mode.bits(), entry.id);
                    turn.run(GitCmd::new(["update-index", "--cacheinfo", info.as_str()]))
                        .await?;
                    // A filter driver may store the file differently from the side's
                    // object (a clean filter that changes what it reads): staged again from
                    // the working tree, as Git's own `add` would, it does not show modified.
                    if crate::read::status::status_route(repo)?
                        == crate::read::status::StatusRoute::Git
                    {
                        turn.run(GitCmd::new(["update-index", "--", path])).await?;
                    }
                }
                None => {
                    turn.run(GitCmd::new([
                        "--literal-pathspecs",
                        "rm",
                        "--quiet",
                        "--force",
                        "--",
                        path,
                    ]))
                    .await?;
                }
            }
            // What automatic resolution kept of the file stays until its stop ends, so the
            // undo of this step, which writes the file's bytes back, leaves it as it was.
            Ok(())
        })
        .await
    }

    /// Resolves the conflicted `path` with what the working tree holds now (`git
    /// update-index --add --remove`): its content is staged, or, when the file was
    /// deleted, its removal. Conflict markers left in the file are staged as they are,
    /// as Git allows; the interface warns about them. Refused, with nothing changed,
    /// when `path` is not conflicted. This is also how a file resolved automatically is
    /// accepted: its record and saved bytes stay until the stop ends, so the undo of this
    /// step leaves it resolved automatically and not accepted (see [`crate::resolve`]).
    pub async fn conflict_mark_resolved(&self, path: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::MarkResolved,
            args: StepArgs::Path(path.into()),
        };
        self.step(spec, async |turn| mark_resolved_in(turn, path).await)
            .await
    }

    /// Saves `contents` as the existing regular file at the repo-relative `path`, for
    /// a file resolved by hand. The bytes are written as given (line endings included),
    /// atomically: to a new file in the same folder, which then replaces the old one, so
    /// the file is never seen half written. The file's permission bits (the executable
    /// bit especially) are kept; on failure the new file is removed and the old one is
    /// unchanged.
    ///
    /// Refused (`PathOutsideRepo` or `Io`) for a path outside the working tree or inside
    /// a git directory, a path that leads through a symbolic link, a symbolic link, a
    /// folder or anything else that is not an existing regular file, and contents larger
    /// than [`MAX_DIFF_BYTES`], the limit for reading.
    ///
    /// `expected`: the text [`file_text`](crate::read::file_text) returned when the file
    /// was read. When given and the file on disk is no longer exactly that, nothing is
    /// written and the save fails as `FileChanged`.
    pub async fn file_write(
        &self,
        path: &str,
        contents: &str,
        expected: Option<&str>,
    ) -> Result<()> {
        if contents.len() as u64 > MAX_DIFF_BYTES {
            return Err(CoreError::new(
                ErrorKind::Io,
                format!(
                    "{path:?} was not saved: the text is larger than the {} MiB limit.",
                    MAX_DIFF_BYTES / (1024 * 1024)
                ),
            ));
        }
        let turn = self.turn().await?;
        let repo = turn.repo().clone();
        let path = path.to_owned();
        let bytes = contents.as_bytes().to_vec();
        let expected = expected.map(|e| e.as_bytes().to_vec());
        blocking(&turn, move || {
            save_file_as(&repo, &path, &bytes, expected.as_deref(), true, true)
        })
        .await
    }
}

/// The operation in progress, or the refusal to `action` when there is none.
fn in_progress(status: &Status, action: &str) -> Result<OpKind> {
    status.in_progress.ok_or_else(|| {
        let mut message =
            format!("No merge, rebase, cherry-pick or revert is in progress, so there is nothing to {action}.");
        if !status.conflicted.is_empty() {
            message.push_str(
                " The conflicted files (from applying a stash, say) are finished by \
                 resolving each one.",
            );
        }
        refused(message)
    })
}

/// What tells one stop of an operation from the next: HEAD's commit and Git's own record of
/// how far it is (rebase, `git am` backend, sequence, the commit being picked or reverted).
pub(crate) fn stop_identity(repo: &Repo) -> Vec<Option<Vec<u8>>> {
    let head = repo
        .gix_for_read()
        .ok()
        .and_then(|gix| gix.head_id().ok().map(|id| id.as_bytes().to_vec()));
    let git = repo.git_dir();
    let mut parts = vec![head];
    for file in [
        "rebase-merge/done",
        "rebase-apply/next",
        "sequencer/todo",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
    ] {
        parts.push(std::fs::read(git.join(file)).ok());
    }
    parts
}

/// The `git` subcommand that continues, skips or aborts `kind`.
fn command(kind: OpKind) -> &'static str {
    match kind {
        OpKind::Merge => "merge",
        OpKind::Rebase => "rebase",
        OpKind::CherryPick => "cherry-pick",
        OpKind::Revert => "revert",
    }
}

/// An index entry of a conflicted path: its mode and object.
#[derive(Clone, Copy)]
pub(crate) struct StageEntry {
    /// The entry's mode: a regular or executable file, a symbolic link or a submodule.
    pub(crate) mode: gix::index::entry::Mode,
    /// The object the entry stages: a blob, or a submodule's commit.
    pub(crate) id: gix::ObjectId,
}

/// [`RepoWriter::conflict_mark_resolved`]'s work, in the step's turn: also how
/// [`RepoWriter::auto_accept`] marks a file it has checked.
pub(crate) async fn mark_resolved_in(turn: &WriteTurn<'_>, path: &str) -> Result<()> {
    let repo = turn.repo();
    conflict_stages(repo, path)?;
    if matches!(tree_entry(repo, path)?, TreeEntry::Blocked) {
        return Err(beyond_link(path));
    }
    turn.run(GitCmd::new([
        "update-index",
        "--add",
        "--remove",
        "--",
        path,
    ]))
    .await?;
    // What automatic resolution kept of the file stays until its stop ends, so the undo
    // of this step leaves the file as resolved automatically and not accepted, with its
    // conflict to put back (see `crate::resolve::store`).
    Ok(())
}

/// The base, ours and theirs entries of `path`, read fresh from the index. An error,
/// before anything runs, when `path` is not a valid path or is not conflicted.
pub(crate) fn conflict_stages(repo: &Repo, path: &str) -> Result<[Option<StageEntry>; 3]> {
    let stages = stages_now(repo, path)?;
    if stages.iter().all(Option::is_none) {
        return Err(refused(format!("{path:?} has no conflict to resolve.")));
    }
    Ok(stages)
}

/// The index's conflict stages (base, ours, theirs) of `path` now: none when it is not
/// conflicted, or when there is no index.
pub(crate) fn stages_now(repo: &Repo, path: &str) -> Result<[Option<StageEntry>; 3]> {
    repo.check_relative(path)?;
    let gix = repo.gix_for_read()?;
    if !gix.index_path().exists() {
        return Ok([None, None, None]);
    }
    let index = gix.open_index().map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read the index.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })?;
    let key: &BStr = path.as_bytes().as_bstr();
    let entry = |stage| {
        index
            .entry_by_path_and_stage(key, stage)
            .map(|e| StageEntry {
                mode: e.mode,
                id: e.id,
            })
    };
    Ok([entry(Stage::Base), entry(Stage::Ours), entry(Stage::Theirs)])
}

/// What the working tree holds at `path`, found without following a symbolic link.
fn tree_entry(repo: &Repo, path: &str) -> Result<TreeEntry> {
    diff::tree_entry_at(repo.workdir(), path).map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not look at {path:?} in the working tree."),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })
}

/// The refusal, before anything runs, for a `path` inside a folder of the working tree that
/// is a symbolic link or a file.
fn beyond_link(path: &str) -> CoreError {
    refused(format!(
        "{path:?} is inside a folder that is a symbolic link or a file in the working tree."
    ))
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
            message: "Saving the file stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

/// Checks `path` and replaces the file there with `bytes`, if it still holds `expected`
/// when that is given. `sync`: the new content reaches the disk before the rename (a file
/// a person saves); without it the rename may reach the disk first, as with Git's own
/// checkout (undo's bulk write-back, whose content stays in the object store).
pub(crate) fn save_file(
    repo: &Repo,
    path: &str,
    bytes: &[u8],
    expected: Option<&[u8]>,
    sync: bool,
) -> Result<()> {
    save_file_as(repo, path, bytes, expected, sync, false)
}

/// [`save_file`]; `person`: a person's save, refused for a read-only file, which the
/// rename would otherwise replace without asking.
pub(crate) fn save_file_as(
    repo: &Repo,
    path: &str,
    bytes: &[u8],
    expected: Option<&[u8]>,
    sync: bool,
    person: bool,
) -> Result<()> {
    repo.check_relative(path)?;
    let full = repo.resolve_inside(path)?;
    let refuse =
        |why: &str| CoreError::new(ErrorKind::Io, format!("{path:?} was not saved: {why}"));
    match tree_entry(repo, path)? {
        TreeEntry::Found(meta) if meta.is_file() => {}
        TreeEntry::Found(meta) if meta.is_symlink() => {
            return Err(refuse("it is a symbolic link, not a file."));
        }
        TreeEntry::Found(meta) if meta.is_dir() => return Err(refuse("it is a folder.")),
        TreeEntry::Found(_) => return Err(refuse("it is not a regular file.")),
        TreeEntry::Missing => {
            return Err(refuse(
                "there is no such file; only existing files are saved.",
            ));
        }
        TreeEntry::Blocked => {
            return Err(refuse(
                "it is inside a symbolic link or a file, not a folder.",
            ));
        }
    }
    let failed = |e: std::io::Error| CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not save {path:?}."),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    };
    // Opened without following a link anywhere on the way: what was checked is what
    // is replaced, and its permissions are read from it.
    let mut opened = platform::open_no_follow(&full).map_err(failed)?;
    let meta = opened.metadata().map_err(failed)?;
    if !meta.is_file() {
        return Err(refuse("it is not a regular file."));
    }
    // The system's own answer, so an owner, a group or an ACL that denies writing counts
    // as well as the mode bits.
    if person && (meta.permissions().readonly() || !platform::writable(&full)) {
        return Err(refuse(
            "it is read-only. Make it writable, then save again.",
        ));
    }
    if let Some(expected) = expected {
        // Read from the file just checked, one byte past what was read at most.
        let mut now = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(&mut opened, expected.len() as u64 + 1),
            &mut now,
        )
        .map_err(failed)?;
        if now != expected {
            return Err(CoreError::new(
                ErrorKind::FileChanged,
                format!(
                    "{path:?} was not saved: it changed on disk since it was opened. Your \
                     text is kept; compare it with the file as it is now, then save again."
                ),
            ));
        }
    }
    replace_file(&full, bytes, meta.permissions(), Some(opened), sync).map_err(failed)
}

/// Writes `bytes` with `permissions` to a new file next to `target` (`sync`: and to the
/// disk), with the extended attributes and ACL of `like` (the file it replaces, opened;
/// closed once they are copied, so no handle of ours is open on `target` during the
/// replace), then renames it over `target`. On a failure the new file is removed, unless the
/// failed replace left no file at `target` (Windows can, mid-replace): the new file then holds
/// the only copy of the content, so it is kept and the error names it.
fn replace_file(
    target: &Path,
    bytes: &[u8],
    permissions: std::fs::Permissions,
    like: Option<std::fs::File>,
    sync: bool,
) -> std::io::Result<()> {
    let dir = target
        .parent()
        .ok_or_else(|| std::io::Error::other("the file has no folder"))?;
    let (temp, mut file) = create_temp(dir)?;
    // Kept where the volume can keep them; a volume that holds none (FAT, some network
    // shares) does not stop the save.
    if let Some(like) = like {
        let _ = platform::copy_attributes(&like, &file);
    }
    let written = file
        .write_all(bytes)
        .and_then(|()| file.set_permissions(permissions))
        .and_then(|()| if sync { file.sync_all() } else { Ok(()) });
    drop(file);
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    match platform::replace_keeping_attributes(&temp, target) {
        Ok(()) => Ok(()),
        Err(e) if target.symlink_metadata().is_err() => Err(std::io::Error::new(
            e.kind(),
            format!("{e}; the new text is kept at {}", temp.display()),
        )),
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            Err(e)
        }
    }
}

/// A new, randomly named file in `dir`, created only if nothing has that name (a
/// symbolic link included). The caller removes it when it is not renamed away.
pub fn create_temp(dir: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let mut last = None;
    for _ in 0..8 {
        let mut random = [0u8; 6];
        platform::random_bytes(&mut random).map_err(|e| std::io::Error::other(e.message))?;
        let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let path = dir.join(format!(".perseus-{name}.tmp"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no free temporary name")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_replace_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        // Renaming a file over a folder that is not empty fails after the new file was
        // written.
        let target = dir.path().join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("inside"), b"x").unwrap();
        let permissions = std::fs::metadata(&target).unwrap().permissions();
        assert!(replace_file(&target, b"new", permissions, None, true).is_err());
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["target"]);
        assert_eq!(std::fs::read(target.join("inside")).unwrap(), b"x");
    }
}

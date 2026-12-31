//! Merge, rebase, cherry-pick, revert and reset, each one `git` command run through the
//! repository's write queue.
//!
//! Whatever the interface names is checked before Git runs: a branch, tag or commit id is
//! resolved with `gix` and handed to Git as a reference name (short when that is
//! unambiguous, full otherwise) or a commit id, after `--end-of-options`, so no name can
//! be read as an option or a path.
//!
//! Each method holds one write turn for its checks, its command and the reading of its
//! outcome, so no other write can change the repository in between.

use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use gix::hash::ObjectId;
use serde::{Deserialize, Serialize};

use crate::prompt::PromptOperation;
use crate::read::commits::parse_oid;
use crate::read::status::{self, OpKind, Status};
use crate::write::{CancelToken, GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result};

/// The most commits [`RepoWriter::cherry_pick_run`] takes: as many as a selection holds.
pub const MAX_PICKS: usize = crate::graph::MAX_RUN;

/// How far `reset` goes.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ResetMode {
    /// Moves the branch only; the index and working tree keep their changes, staged.
    Soft,
    /// Moves the branch and resets the index; working tree changes are kept, unstaged.
    Mixed,
    /// Moves the branch and makes the index and working tree match it: changes are lost.
    Hard,
}

/// What a merge does when the current branch has nothing of its own, so Git could simply
/// move it forward. Said to Git explicitly either way: `merge.ff` is never read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FastForward {
    /// Always make a merge commit (`--no-ff`).
    Never,
    /// Move the branch forward when it can (`--ff`); otherwise make a merge commit.
    WhenPossible,
}

impl FastForward {
    /// The flag `git merge` is given.
    pub fn flag(self) -> &'static str {
        match self {
            FastForward::Never => "--no-ff",
            FastForward::WhenPossible => "--ff",
        }
    }
}

/// How an operation that can stop part way ended.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpOutcome {
    /// Git's command succeeded (also when there was nothing to do).
    Done,
    /// Git stopped with at least one conflicted path; the status shows what is left.
    Conflicts,
}

impl RepoWriter {
    /// `git merge --no-ff|--ff --no-edit <rev>`: makes a merge commit with Git's default
    /// message, or fast-forwards when `fast_forward` allows it and the current branch has
    /// nothing of its own. Something already merged is `Done` and changes nothing.
    pub async fn merge(&self, rev: &str, fast_forward: FastForward) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Merge,
            args: StepArgs::Rev(rev.into()),
        };
        self.step(spec, async |turn| {
            merge_in_turn(turn, rev, fast_forward).await
        })
        .await
    }

    /// `git rebase <onto>`: replays the current branch's commits that `onto` lacks on top
    /// of it. Like Git without `--rebase-merges`, merge commits are not replayed: the
    /// commits they brought in are replayed one by one, so the result is linear.
    pub async fn rebase(&self, onto: &str) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Rebase,
            args: StepArgs::Rev(onto.into()),
        };
        self.step(spec, async |turn| {
            ensure_not_stopped(turn).await?;
            let target = revision_arg(turn.repo(), onto)?;
            run_may_stop(
                turn,
                GitCmd::new(["rebase", "--end-of-options", target.as_str()]),
            )
            .await
        })
        .await
    }

    /// `git cherry-pick <oid>`. A merge commit is refused: picking one needs a choice of
    /// parent, which GitPerseus does not offer.
    pub async fn cherry_pick(&self, oid: &str) -> Result<OpOutcome> {
        let id = parse_oid(oid)?;
        let spec = StepSpec {
            kind: StepKind::CherryPick,
            args: StepArgs::Commit(oid.into()),
        };
        self.step(spec, async |turn| {
            ensure_not_stopped(turn).await?;
            single_parent_commits(turn.repo(), &[id], "cherry-pick")?;
            run_may_stop(
                turn,
                GitCmd::new(["cherry-pick", "--end-of-options", id.to_string().as_str()]),
            )
            .await
        })
        .await
    }

    /// `git cherry-pick <ids>`: a run of commits applied on the current branch as one step,
    /// one undo. `oids` are newest first, as the graph shows them, and are applied oldest
    /// first. Each must be a full id of a commit that is not a merge, given once; a run holds
    /// 2 to [`MAX_PICKS`] of them. Like one commit, a conflict stops with `Conflicts` and a
    /// commit whose change is already on the branch stops with an error, the cherry-pick in
    /// progress either way: Continue or Skip goes on with the rest.
    pub async fn cherry_pick_run(&self, oids: &[String]) -> Result<OpOutcome> {
        if oids.len() < 2 {
            return Err(CoreError::new(
                ErrorKind::Internal,
                "A cherry-pick of a run needs at least two commits.",
            ));
        }
        if oids.len() > MAX_PICKS {
            return Err(refused(format!(
                "A selection holds at most {MAX_PICKS} commits."
            )));
        }
        let mut ids = Vec::with_capacity(oids.len());
        for oid in oids.iter().rev() {
            let id = parse_oid(oid)?;
            if ids.contains(&id) {
                return Err(CoreError::new(
                    ErrorKind::Internal,
                    format!("Commit {oid} is given twice."),
                ));
            }
            ids.push(id);
        }
        let spec = StepSpec {
            kind: StepKind::CherryPick,
            args: StepArgs::CherryPickRun {
                count: ids.len() as u32,
            },
        };
        self.step(spec, async |turn| {
            ensure_not_stopped(turn).await?;
            single_parent_commits(turn.repo(), &ids, "cherry-pick")?;
            let mut args = vec!["cherry-pick".to_string(), "--end-of-options".to_string()];
            args.extend(ids.iter().map(|id| id.to_string()));
            run_may_stop(turn, GitCmd::new(args)).await
        })
        .await
    }

    /// `git revert --no-edit <oid>`. A merge commit is refused: reverting one needs a
    /// choice of parent, which GitPerseus does not offer.
    pub async fn revert(&self, oid: &str) -> Result<OpOutcome> {
        let id = parse_oid(oid)?;
        let spec = StepSpec {
            kind: StepKind::Revert,
            args: StepArgs::Commit(oid.into()),
        };
        self.step(spec, async |turn| {
            ensure_not_stopped(turn).await?;
            single_parent_commits(turn.repo(), &[id], "revert")?;
            run_may_stop(
                turn,
                GitCmd::new([
                    "revert",
                    "--no-edit",
                    "--end-of-options",
                    id.to_string().as_str(),
                ]),
            )
            .await
        })
        .await
    }

    /// `git reset --soft|--mixed|--hard <oid> --`. `Hard` discards uncommitted changes
    /// without asking: the interface confirms first.
    pub async fn reset(&self, oid: &str, mode: ResetMode) -> Result<()> {
        parse_oid(oid)?;
        let kind = match mode {
            ResetMode::Soft => StepKind::ResetSoft,
            ResetMode::Mixed => StepKind::ResetMixed,
            ResetMode::Hard => StepKind::ResetHard,
        };
        let spec = StepSpec {
            kind,
            args: StepArgs::Reset { oid: oid.into() },
        };
        self.step(spec, async |turn| reset_in_turn(turn, oid, mode).await)
            .await
    }
}

/// The reset's body, within `turn`: refused when `oid` names no commit, and for `Hard`
/// when a tracked file became a folder holding files; then `git reset --soft|--mixed <oid>
/// --`, or `git reset --hard --no-recurse-submodules <oid> --`: GitPerseus's hard reset never
/// reaches into submodules, whatever `submodule.recurse` says, so it cannot discard work
/// inside one that its question did not name and undo cannot bring back.
pub(crate) async fn reset_in_turn(turn: &WriteTurn<'_>, oid: &str, mode: ResetMode) -> Result<()> {
    let id = commit_id(turn.repo(), oid)?;
    if matches!(mode, ResetMode::Hard) {
        refuse_folder_where_a_tracked_file_was(turn).await?;
    }
    let flags: &[&str] = match mode {
        ResetMode::Soft => &["--soft"],
        ResetMode::Mixed => &["--mixed"],
        ResetMode::Hard => &["--hard", "--no-recurse-submodules"],
    };
    let id = id.to_string();
    let args = ["reset", "--quiet"]
        .into_iter()
        .chain(flags.iter().copied())
        .chain(["--end-of-options", id.as_str(), "--"]);
    turn.run(GitCmd::new(args)).await.map(|_| ())
}

/// The merge's body, within `turn`: refused while an operation is stopped or `rev` names
/// nothing; then `git merge --no-ff|--ff --no-edit <rev>`.
pub(crate) async fn merge_in_turn(
    turn: &WriteTurn<'_>,
    rev: &str,
    fast_forward: FastForward,
) -> Result<OpOutcome> {
    ensure_not_stopped(turn).await?;
    let target = revision_arg(turn.repo(), rev)?;
    run_may_stop(
        turn,
        GitCmd::new([
            "merge",
            fast_forward.flag(),
            "--no-edit",
            "--end-of-options",
            target.as_str(),
        ]),
    )
    .await
}

/// Refuses a hard reset, before Git runs, when a tracked file was replaced on disk by a
/// folder holding files: Git would delete them to write the file back.
pub(crate) async fn refuse_folder_where_a_tracked_file_was(turn: &WriteTurn<'_>) -> Result<()> {
    let repo = turn.repo().clone();
    // The step's record read the changes moments ago in this turn: that read, once.
    let tracked = crate::steps::scope::current().and_then(|scope| scope.take_tracked());
    let found = crate::steps::engine::blocking(move || {
        crate::steps::files::folder_where_a_tracked_file_was_given(&repo, tracked)
    })
    .await??;
    match found {
        Some(path) => Err(CoreError::new(
            ErrorKind::Internal,
            format!(
                "{path:?} is tracked as a file but is now a folder; a hard reset would delete \
                 the files inside it. Move them away first. Nothing was changed."
            ),
        )),
        None => Ok(()),
    }
}

/// Runs `cmd`, which may stop part way, within `turn`.
///
/// A failure that leaves conflicted paths is `Conflicts`. A failure that leaves an
/// operation in progress with no conflicted path (a failing hook, an empty cherry-pick)
/// is a `GitFailed` error carrying Git's output, and the operation stays in progress as
/// Git left it. Callers first make sure the repository was not stopped already
/// ([`ensure_not_stopped`], in the same turn), so the state afterwards is the command's
/// doing; `op_continue` checks instead that no conflicted path is left, and `op_skip`
/// runs on a stopped repository by design. If that state cannot be read, Git's error is
/// returned.
pub(crate) async fn run_may_stop(turn: &WriteTurn<'_>, cmd: GitCmd) -> Result<OpOutcome> {
    run_may_stop_cancellable(turn, cmd, turn.cancel()).await
}

/// [`run_may_stop`] that `cancel` can stop; a cancelled command is `Cancelled`.
pub(crate) async fn run_may_stop_cancellable(
    turn: &WriteTurn<'_>,
    cmd: GitCmd,
    cancel: &CancelToken,
) -> Result<OpOutcome> {
    run_may_stop_as(turn, cmd, PromptOperation::OtherGitCommand, None, cancel).await
}

/// [`run_may_stop_cancellable`] for a run that is part of `operation`, named `op_id`
/// when it has one (see [`WriteTurn::run_as`]).
pub(crate) async fn run_may_stop_as(
    turn: &WriteTurn<'_>,
    cmd: GitCmd,
    operation: PromptOperation,
    op_id: Option<&str>,
    cancel: &CancelToken,
) -> Result<OpOutcome> {
    let err = match turn.run_as(cmd, operation, op_id, cancel).await {
        Ok(_) => return Ok(OpOutcome::Done),
        Err(e) if e.kind == ErrorKind::GitFailed => e,
        Err(e) => return Err(e),
    };
    after_failure(turn, err).await
}

/// What [`run_may_stop`] makes of `err`, a command's `GitFailed` error, by the state the
/// repository is left in.
pub(crate) async fn after_failure(turn: &WriteTurn<'_>, err: CoreError) -> Result<OpOutcome> {
    let Ok(state) = read_status(turn).await else {
        return Err(err);
    };
    if !state.conflicted.is_empty() {
        return Ok(OpOutcome::Conflicts);
    }
    match state.in_progress {
        Some(kind) => Err(still_in_progress(err, kind)),
        None => Err(err),
    }
}

/// `err`, a command's `GitFailed` error, saying that the `kind` stays in progress.
pub(crate) fn still_in_progress(err: CoreError, kind: OpKind) -> CoreError {
    CoreError {
        kind: ErrorKind::GitFailed,
        message: format!(
            "{} The {} is still in progress: continue or abort it.",
            err.message,
            op_name(kind)
        ),
        detail: err.detail,
        log_entry: err.log_entry,
        access: None,
    }
}

/// The status of the repository `turn` writes to, read on the blocking pool so the async
/// executor is free; through `git status` when [`status::status`] says so.
pub(crate) async fn read_status(turn: &WriteTurn<'_>) -> Result<Status> {
    let repo = turn.repo().clone();
    let git = turn.git_status();
    tokio::task::spawn_blocking(move || status::status(&repo, &git))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Reading the status stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

/// The operation's name as the app's sentences say it (`A merge is in progress.`).
pub(crate) fn op_name(kind: OpKind) -> &'static str {
    match kind {
        OpKind::Merge => "merge",
        OpKind::Rebase => "rebase",
        OpKind::CherryPick => "cherry-pick",
        OpKind::Revert => "revert",
    }
}

/// Refuses to start an operation while another one waits to be finished, as Git does,
/// so a failure afterwards can be told apart from a stop the command caused.
pub(crate) async fn ensure_not_stopped(turn: &WriteTurn<'_>) -> Result<()> {
    match stopped(&read_status(turn).await?) {
        Some(message) => Err(refused(message)),
        None => Ok(()),
    }
}

/// Why nothing may start while `status` holds: an operation waits to be finished, or a
/// file has unresolved conflicts. The words [`ensure_not_stopped`] refuses with, and the
/// finish plan's (`read::flow::finish_plan`).
pub(crate) fn stopped(status: &Status) -> Option<String> {
    match status.in_progress {
        Some(kind) => Some(format!(
            "A {} is in progress. Continue or abort it first.",
            op_name(kind)
        )),
        None if !status.conflicted.is_empty() => {
            Some("Some files have unresolved conflicts. Resolve them first.".to_string())
        }
        None => None,
    }
}

/// The argument that names `rev` (a branch, remote branch, tag, or full commit id
/// chosen in the interface) to Git: the reference's short name when Git reads it as this
/// reference and nothing else (so Git words messages as from the command line, `Merge
/// branch 'x'`), else its full name, or the commit id. Fails before Git runs when `rev`
/// names nothing that leads to a commit.
///
/// Git looks a short name up by its `ref_rev_parse_rules` (`<short>`, `refs/<short>`,
/// `refs/tags/<short>`, `refs/heads/<short>`, `refs/remotes/<short>`,
/// `refs/remotes/<short>/HEAD`); when more than one of them exists the name is ambiguous,
/// and `git branch` or `git switch --create` refuse it (`ambiguous object name`). So the
/// short name is given only when exactly one of them exists and it is this reference: not
/// for local branch `origin/x` beside remote branch `origin/x`, nor for a tag and a branch
/// of one name. A short name of 40 or 64 hex digits, which Git reads as a commit id, and
/// one that starts with `-`, are never given either.
pub(crate) fn revision_arg(repo: &Repo, rev: &str) -> Result<String> {
    if let Ok(id) = parse_oid(rev) {
        return commit_id(repo, rev).map(|_| id.to_string());
    }
    let gix = repo.gix_for_read()?;
    let unknown = || refused(format!("There is no branch, tag or commit named {rev:?}."));
    // Names that start with "-" are never looked up: Git could read them as options.
    if rev.is_empty() || rev.starts_with('-') {
        return Err(unknown());
    }
    let mut reference = match gix.try_find_reference(rev) {
        Ok(Some(reference)) => reference,
        _ => return Err(unknown()),
    };
    let id = reference.peel_to_id().map_err(|_| unknown())?.detach();
    let leads_to_commit = gix
        .find_object(id)
        .ok()
        .and_then(|object| object.peel_to_commit().ok())
        .is_some();
    if !leads_to_commit {
        return Err(refused(format!("{rev:?} does not point at a commit.")));
    }
    // A name that is not valid UTF-8 cannot be passed as a `String`: pass the commit.
    let full = reference.name().as_bstr().to_owned();
    let Ok(full) = String::from_utf8(full.into()) else {
        return Ok(id.to_string());
    };
    let short = reference.name().shorten().to_string();
    let looks_like_id =
        matches!(short.len(), 40 | 64) && short.bytes().all(|b| b.is_ascii_hexdigit());
    Ok(
        if !short.starts_with('-') && !looks_like_id && only_match(&gix, &short, &full) {
            short
        } else {
            full
        },
    )
}

/// Whether, of the names Git tries for `short` (its `ref_rev_parse_rules`), exactly one
/// exists, and it is `full`. Each is looked up as itself: a lookup that finds another
/// reference does not count for it. Unreadable counts as existing, so the full name is
/// given.
fn only_match(gix: &gix::Repository, short: &str, full: &str) -> bool {
    let candidates = [
        short.to_string(),
        format!("refs/{short}"),
        format!("refs/tags/{short}"),
        format!("refs/heads/{short}"),
        format!("refs/remotes/{short}"),
        format!("refs/remotes/{short}/HEAD"),
    ];
    let mut found = candidates
        .iter()
        .filter(|name| match gix.try_find_reference(name.as_str()) {
            Ok(Some(r)) => r.name().as_bstr() == name.as_str(),
            Ok(None) => false,
            Err(_) => true,
        });
    found.next().is_some_and(|one| one == full) && found.next().is_none()
}

/// `oid`, a full 40-character commit id, checked to name a commit in the repository.
pub(crate) fn commit_id(repo: &Repo, oid: &str) -> Result<ObjectId> {
    let id = parse_oid(oid)?;
    repo.gix_for_read()?
        .find_commit(id)
        .map_err(|_| refused(format!("There is no commit {oid} in this repository.")))?;
    Ok(id)
}

/// How many repository handles the write side's checks opened ([`check_handle`]), per
/// repository (its git directory).
#[cfg(any(test, feature = "test-support"))]
static CHECK_OPENS: std::sync::Mutex<Vec<(std::path::PathBuf, usize)>> =
    std::sync::Mutex::new(Vec::new());

/// Tests: how many repository handles the checks before a pick, revert or unstage opened
/// in this process for the repository whose git directory is `git_dir`.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn check_opens(git_dir: &std::path::Path) -> usize {
    let key = git_dir
        .canonicalize()
        .unwrap_or_else(|_| git_dir.to_path_buf());
    let opens = CHECK_OPENS.lock().unwrap_or_else(|e| e.into_inner());
    opens
        .iter()
        .find(|(dir, _)| *dir == key)
        .map_or(0, |(_, n)| *n)
}

/// A repository handle for a check before a command; counted in test builds
/// ([`check_opens`]).
pub(crate) fn check_handle(repo: &Repo) -> Result<gix::Repository> {
    #[cfg(any(test, feature = "test-support"))]
    count_check_open(repo);
    repo.gix_for_read()
}

/// Counts one [`check_handle`] for `repo` (test builds only).
#[cfg(any(test, feature = "test-support"))]
fn count_check_open(repo: &Repo) {
    let git_dir = repo.git_dir();
    let key = git_dir
        .canonicalize()
        .unwrap_or_else(|_| git_dir.to_path_buf());
    {
        let mut opens = CHECK_OPENS.lock().unwrap_or_else(|e| e.into_inner());
        match opens.iter_mut().find(|(dir, _)| *dir == key) {
            Some((_, n)) => *n += 1,
            None => opens.push((key, 1)),
        }
    }
}

/// Checks that each of `ids` is a commit and not a merge commit, which `action` refuses,
/// through one repository handle.
fn single_parent_commits(repo: &Repo, ids: &[ObjectId], action: &str) -> Result<()> {
    let gix = check_handle(repo)?;
    for &id in ids {
        let commit = gix
            .find_commit(id)
            .map_err(|_| refused(format!("There is no commit {id} in this repository.")))?;
        if commit.parent_ids().count() > 1 {
            return Err(refused(format!(
                "Commit {} is a merge commit. GitPerseus cannot {action} a merge commit, because \
                 that needs a choice of which parent to compare it with.",
                id.to_hex_with_len(10)
            )));
        }
    }
    Ok(())
}

/// A request refused before Git runs, for a reason Git would refuse it too.
pub(crate) fn refused(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorKind::GitFailed, message)
}

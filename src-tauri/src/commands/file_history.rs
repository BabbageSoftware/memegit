//! A file's history and blame: the two reads that run Git (`perseus_core::read::history`,
//! `perseus_core::read::blame`), each in a lane of its own per repository.
//!
//! A lane holds at most one read: a new request in a lane cancels the one before it (its
//! Git is ended and it answers `Cancelled`), and `read_cancel` cancels the lane's read
//! when the view that asked closes or blame is turned off. Each request carries a number
//! the interface chose (`ask`), and `read_cancel` names it: a cancel that arrives after a
//! newer request has replaced that one leaves the newer one running. The interface drops
//! the answer of a request it has replaced. What the interface sends (the path, a commit id, how
//! far into the history) is checked by the core before Git runs.
//!
//! Each read is planned (the repository read in-process) and parsed on a blocking thread,
//! through [`blocking`] as every other read; only the Git run itself waits on the runtime.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use perseus_core::prompt::{PromptAsker, PromptContext, PromptOperation};
use perseus_core::read::blame::{self, BlameAnswer, BlameOf, BlameStep};
use perseus_core::read::git_read::GitRead;
use perseus_core::read::history::{self, HistoryPage, HistoryPlan};
use perseus_core::write::CancelToken;
use perseus_core::{CoreError, Repo};
use serde::Deserialize;
use tauri::State;

use crate::commands::read::blocking;
use crate::state::{AppState, RepoId};

/// Which of a repository's read lanes a request runs in.
#[derive(Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum ReadLane {
    /// Pages of a file's history.
    History,
    /// A file's blame.
    Blame,
}

/// The read running in each lane of each repository, with a number that tells it from the
/// read that may replace it. Cheap to clone; clones share the lanes.
#[derive(Clone, Default)]
pub struct ReadLanes {
    /// Per repository and lane: the running read's number and its token.
    running: Arc<Mutex<Lanes>>,
}

/// The running reads, and the number the next one gets.
#[derive(Default)]
struct Lanes {
    /// Per repository and lane: the running read's number, the interface's number for it
    /// (`ask`) and its token.
    reads: HashMap<(RepoId, ReadLane), (u64, u32, CancelToken)>,
    /// The number the next read gets.
    next: u64,
}

/// A read's place in its lane: gives it up when dropped, unless a newer read took it.
struct Ticket {
    /// The lanes the read is in.
    lanes: ReadLanes,
    /// Its repository and lane.
    key: (RepoId, ReadLane),
    /// Its number.
    number: u64,
    /// Its token, which a newer read or `read_cancel` fires.
    cancel: CancelToken,
}

impl Drop for Ticket {
    fn drop(&mut self) {
        let mut lanes = self.lanes.lock();
        if lanes
            .reads
            .get(&self.key)
            .is_some_and(|(number, _, _)| *number == self.number)
        {
            lanes.reads.remove(&self.key);
        }
    }
}

impl ReadLanes {
    /// The lanes, a poisoned lock taken as it is: they hold only tokens.
    fn lock(&self) -> MutexGuard<'_, Lanes> {
        self.running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A place in lane `lane` of repository `id` for a new read the interface numbered
    /// `ask`: the read running there is cancelled.
    fn enter(&self, id: RepoId, lane: ReadLane, ask: u32) -> Ticket {
        let mut lanes = self.lock();
        lanes.next += 1;
        let number = lanes.next;
        let cancel = CancelToken::new();
        if let Some((_, _, older)) = lanes
            .reads
            .insert((id, lane), (number, ask, cancel.clone()))
        {
            older.cancel();
        }
        Ticket {
            lanes: self.clone(),
            key: (id, lane),
            number,
            cancel,
        }
    }

    /// Cancels the read running in lane `lane` of repository `id` if it is the one the
    /// interface numbered `ask`.
    pub fn cancel(&self, id: RepoId, lane: ReadLane, ask: u32) {
        let mut lanes = self.lock();
        let key = (id, lane);
        if lanes
            .reads
            .get(&key)
            .is_some_and(|(_, running, _)| *running == ask)
            && let Some((_, _, token)) = lanes.reads.remove(&key)
        {
            token.cancel();
        }
    }
}

/// The context a read's Git run carries: the repository's tab. Its prompts are refused, so
/// it is never shown.
fn context(id: RepoId, repo: &Repo) -> PromptContext {
    PromptContext {
        op_id: None,
        operation: PromptOperation::OtherGitCommand,
        asker: PromptAsker::Repository {
            id: id.0,
            name: repo.name(),
        },
    }
}

/// One page of the history of `path` (repo-relative), newest first, with renames followed:
/// at most 200 commits, starting `skip` commits into the walk from commit `from` (a full
/// id; `None`: HEAD). Pass the page's `start` as `from` for the pages after it. Runs in
/// the repository's history lane: a newer page request cancels this one (`Cancelled`);
/// `ask` is the interface's number for the request, which `read_cancel` names.
/// A path that never existed gives an empty page.
#[tauri::command]
pub async fn file_history(
    state: State<'_, AppState>,
    lanes: State<'_, ReadLanes>,
    id: RepoId,
    path: String,
    from: Option<String>,
    skip: u32,
    ask: u32,
) -> Result<HistoryPage, CoreError> {
    history_page(&state, &lanes, id, &path, from.as_deref(), skip, ask).await
}

/// [`file_history`] on the app's state.
pub(crate) async fn history_page(
    state: &AppState,
    lanes: &ReadLanes,
    id: RepoId,
    path: &str,
    from: Option<&str>,
    skip: u32,
    ask: u32,
) -> Result<HistoryPage, CoreError> {
    let repo = state.repo(id)?;
    let runner = state.runner()?;
    let ticket = lanes.enter(id, ReadLane::History, ask);
    let read = GitRead {
        runner: &runner,
        context: context(id, &repo),
        cancel: &ticket.cancel,
    };
    let (owned_path, owned_from) = (path.to_string(), from.map(str::to_string));
    let plan = blocking(repo.clone(), move |repo| {
        history::plan_history(&repo, &owned_path, owned_from.as_deref(), skip)
    })
    .await?;
    let job = match plan {
        HistoryPlan::Done(page) => return Ok(page),
        HistoryPlan::Run(job) => job,
    };
    let printed = job.run(&read).await?;
    blocking(repo, move |_| job.finish(printed)).await
}

/// Which commit last changed each line of `path` (repo-relative), in the version `of`
/// names: a commit's, or the new side of a working-tree diff. A file larger than the diff
/// view shows, binary or not a file is refused (`Refused`, with why), with no Git run.
/// Runs in the repository's blame lane: a newer blame request cancels this one; `ask` is
/// the interface's number for the request, which `read_cancel` names.
#[tauri::command]
pub async fn blame_file(
    state: State<'_, AppState>,
    lanes: State<'_, ReadLanes>,
    id: RepoId,
    path: String,
    of: BlameOf,
    ask: u32,
) -> Result<BlameAnswer, CoreError> {
    blame_of(&state, &lanes, id, &path, &of, ask).await
}

/// [`blame_file`] on the app's state.
pub(crate) async fn blame_of(
    state: &AppState,
    lanes: &ReadLanes,
    id: RepoId,
    path: &str,
    of: &BlameOf,
    ask: u32,
) -> Result<BlameAnswer, CoreError> {
    let repo = state.repo(id)?;
    let runner = state.runner()?;
    let ticket = lanes.enter(id, ReadLane::Blame, ask);
    let read = GitRead {
        runner: &runner,
        context: context(id, &repo),
        cancel: &ticket.cancel,
    };
    let (owned_path, owned_of) = (path.to_string(), of.clone());
    let step = blocking(repo.clone(), move |repo| {
        blame::plan_blame(&repo, &owned_path, &owned_of)
    })
    .await?;
    let job = match step {
        BlameStep::Done(answer) => return Ok(answer),
        BlameStep::Run(job) => job,
    };
    let printed = job.run(&read).await?;
    blocking(repo, move |_| job.finish(printed)).await
}

/// Cancels the read running in lane `lane` of repository `id` when it is request `ask`:
/// the view that asked for it closed, or blame was turned off. Nothing happens when none
/// runs or a newer request has replaced it.
#[tauri::command]
pub fn read_cancel(lanes: State<'_, ReadLanes>, id: RepoId, lane: ReadLane, ask: u32) {
    lanes.cancel(id, lane, ask);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::Fixture;
    use crate::test_git;
    use perseus_core::ErrorKind;
    use perseus_core::read::diff::WorktreeSide;

    /// Runs `git args` in `dir` with the tests' clean environment.
    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = test_git::git(dir).args(args).status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn a_newer_read_in_a_lane_cancels_the_older_and_other_lanes_are_left_alone() {
        let lanes = ReadLanes::default();
        let (a, b) = (RepoId(1), RepoId(2));
        let first = lanes.enter(a, ReadLane::History, 1);
        let blame = lanes.enter(a, ReadLane::Blame, 2);
        let elsewhere = lanes.enter(b, ReadLane::History, 3);
        let second = lanes.enter(a, ReadLane::History, 4);
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled());
        assert!(!blame.cancel.is_cancelled() && !elsewhere.cancel.is_cancelled());
        // The older read ending leaves the newer one in place.
        drop(first);
        // A cancel of the replaced request arriving late leaves the newer one running.
        lanes.cancel(a, ReadLane::History, 1);
        assert!(!second.cancel.is_cancelled());
        lanes.cancel(a, ReadLane::History, 4);
        assert!(second.cancel.is_cancelled());
        lanes.cancel(a, ReadLane::Blame, 2);
        assert!(blame.cancel.is_cancelled());
        assert!(!elsewhere.cancel.is_cancelled());
        // Nothing running: nothing to cancel.
        lanes.cancel(RepoId(9), ReadLane::Blame, 1);
    }

    #[test]
    fn what_the_interface_sends_is_checked_before_git_runs() {
        let f = Fixture::new();
        let dir = f.repo("a");
        std::fs::write(dir.join("f.txt"), "one\n").unwrap();
        git(&dir, &["add", "f.txt"]);
        git(
            &dir,
            &[
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@x",
                "commit",
                "-q",
                "-m",
                "first",
            ],
        );
        let state = f.state();
        let env =
            test_git::git_env_with(&dir, std::path::Path::new("/dev/null"), &test_git::IDENTITY);
        state.start_writes(perseus_core::write::EnvSource::fixed(env), |_| {});
        let id = state.open(&dir).unwrap().id;
        let lanes = ReadLanes::default();
        use tauri::async_runtime::block_on as run;
        for path in ["../f.txt", "/etc/hosts", ".git/config", "", "a\0b"] {
            let err = run(history_page(&state, &lanes, id, path, None, 0, 1)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path:?}");
            let of = BlameOf::Worktree(WorktreeSide::Unstaged);
            let err = run(blame_of(&state, &lanes, id, path, &of, 1)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path:?}");
        }
        for oid in [
            "HEAD",
            "-n1",
            "ABCDEF0123456789ABCDEF0123456789ABCDEF01",
            "1234",
        ] {
            let err = run(history_page(&state, &lanes, id, "f.txt", Some(oid), 0, 1)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{oid:?}");
            let of = BlameOf::Commit(oid.into());
            let err = run(blame_of(&state, &lanes, id, "f.txt", &of, 1)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{oid:?}");
            // The id is never repeated raw: only through Rust's quoting.
            assert!(!err.message.contains("\u{0}"));
        }
        let err = run(history_page(&state, &lanes, id, "f.txt", None, u32::MAX, 1)).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
        // A closed tab is refused as any command refuses it.
        assert!(
            run(history_page(
                &state,
                &lanes,
                RepoId(999),
                "f.txt",
                None,
                0,
                1
            ))
            .is_err()
        );

        let page = run(history_page(&state, &lanes, id, "f.txt", None, 0, 1)).unwrap();
        assert_eq!(page.commits.len(), 1);
        assert_eq!(page.commits[0].summary, "first");
        let of = BlameOf::Worktree(WorktreeSide::Unstaged);
        let BlameAnswer::Blamed(b) = run(blame_of(&state, &lanes, id, "f.txt", &of, 1)).unwrap()
        else {
            panic!("refused");
        };
        assert_eq!(b.lines, 1);
    }
}

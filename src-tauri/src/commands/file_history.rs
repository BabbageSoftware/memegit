//! A file's history and blame: the two reads that run Git (`memegit_core::read::history`,
//! `memegit_core::read::blame`), each in a lane of its own per repository.
//!
//! A lane holds at most one read: a new request in a lane cancels the one before it (its
//! Git is ended and it answers `Cancelled`), and `read_cancel` cancels the lane's read
//! when the view that asked closes or blame is turned off. The interface drops the answer
//! of a request it has replaced. What the interface sends (the path, a commit id, how
//! far into the history) is checked by the core before Git runs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use memegit_core::prompt::{PromptAsker, PromptContext, PromptOperation};
use memegit_core::read::blame::{self, BlameAnswer, BlameOf};
use memegit_core::read::git_read::GitRead;
use memegit_core::read::history::{self, HistoryPage};
use memegit_core::write::CancelToken;
use memegit_core::{CoreError, Repo};
use serde::Deserialize;
use tauri::State;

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
    /// Per repository and lane: the running read's number and its token.
    reads: HashMap<(RepoId, ReadLane), (u64, CancelToken)>,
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
            .is_some_and(|(number, _)| *number == self.number)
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

    /// A place in lane `lane` of repository `id` for a new read: the read running there
    /// is cancelled.
    fn enter(&self, id: RepoId, lane: ReadLane) -> Ticket {
        let mut lanes = self.lock();
        lanes.next += 1;
        let number = lanes.next;
        let cancel = CancelToken::new();
        if let Some((_, older)) = lanes.reads.insert((id, lane), (number, cancel.clone())) {
            older.cancel();
        }
        Ticket {
            lanes: self.clone(),
            key: (id, lane),
            number,
            cancel,
        }
    }

    /// Cancels the read running in lane `lane` of repository `id`, if any.
    pub fn cancel(&self, id: RepoId, lane: ReadLane) {
        if let Some((_, token)) = self.lock().reads.remove(&(id, lane)) {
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
/// the repository's history lane: a newer page request cancels this one (`Cancelled`).
/// A path that never existed gives an empty page.
#[tauri::command]
pub async fn file_history(
    state: State<'_, AppState>,
    lanes: State<'_, ReadLanes>,
    id: RepoId,
    path: String,
    from: Option<String>,
    skip: u32,
) -> Result<HistoryPage, CoreError> {
    history_page(&state, &lanes, id, &path, from.as_deref(), skip).await
}

/// [`file_history`] on the app's state.
pub(crate) async fn history_page(
    state: &AppState,
    lanes: &ReadLanes,
    id: RepoId,
    path: &str,
    from: Option<&str>,
    skip: u32,
) -> Result<HistoryPage, CoreError> {
    let repo = state.repo(id)?;
    let runner = state.runner()?;
    let ticket = lanes.enter(id, ReadLane::History);
    let read = GitRead {
        runner: &runner,
        context: context(id, &repo),
        cancel: &ticket.cancel,
    };
    history::file_history(&repo, &read, path, from, skip).await
}

/// Which commit last changed each line of `path` (repo-relative), in the version `of`
/// names: a commit's, or the new side of a working-tree diff. A file larger than the diff
/// view shows, binary or not a file is refused (`Refused`, with why), with no Git run.
/// Runs in the repository's blame lane: a newer blame request cancels this one.
#[tauri::command]
pub async fn blame_file(
    state: State<'_, AppState>,
    lanes: State<'_, ReadLanes>,
    id: RepoId,
    path: String,
    of: BlameOf,
) -> Result<BlameAnswer, CoreError> {
    blame_of(&state, &lanes, id, &path, &of).await
}

/// [`blame_file`] on the app's state.
pub(crate) async fn blame_of(
    state: &AppState,
    lanes: &ReadLanes,
    id: RepoId,
    path: &str,
    of: &BlameOf,
) -> Result<BlameAnswer, CoreError> {
    let repo = state.repo(id)?;
    let runner = state.runner()?;
    let ticket = lanes.enter(id, ReadLane::Blame);
    let read = GitRead {
        runner: &runner,
        context: context(id, &repo),
        cancel: &ticket.cancel,
    };
    blame::blame(&repo, &read, path, of).await
}

/// Cancels the read running in lane `lane` of repository `id`: the view that asked for it
/// closed, or blame was turned off. Nothing happens when none runs.
#[tauri::command]
pub fn read_cancel(lanes: State<'_, ReadLanes>, id: RepoId, lane: ReadLane) {
    lanes.cancel(id, lane);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::Fixture;
    use crate::test_git;
    use memegit_core::ErrorKind;
    use memegit_core::read::diff::WorktreeSide;

    /// Runs `git args` in `dir` with the tests' clean environment.
    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = test_git::git(dir).args(args).status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn a_newer_read_in_a_lane_cancels_the_older_and_other_lanes_are_left_alone() {
        let lanes = ReadLanes::default();
        let (a, b) = (RepoId(1), RepoId(2));
        let first = lanes.enter(a, ReadLane::History);
        let blame = lanes.enter(a, ReadLane::Blame);
        let elsewhere = lanes.enter(b, ReadLane::History);
        let second = lanes.enter(a, ReadLane::History);
        assert!(first.cancel.is_cancelled());
        assert!(!second.cancel.is_cancelled());
        assert!(!blame.cancel.is_cancelled() && !elsewhere.cancel.is_cancelled());
        // The older read ending leaves the newer one in place.
        drop(first);
        lanes.cancel(a, ReadLane::History);
        assert!(second.cancel.is_cancelled());
        lanes.cancel(a, ReadLane::Blame);
        assert!(blame.cancel.is_cancelled());
        assert!(!elsewhere.cancel.is_cancelled());
        // Nothing running: nothing to cancel.
        lanes.cancel(RepoId(9), ReadLane::Blame);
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
        state.start_writes(memegit_core::write::EnvSource::fixed(env), |_| {});
        let id = state.open(&dir).unwrap().id;
        let lanes = ReadLanes::default();
        use tauri::async_runtime::block_on as run;
        for path in ["../f.txt", "/etc/hosts", ".git/config", "", "a\0b"] {
            let err = run(history_page(&state, &lanes, id, path, None, 0)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path:?}");
            let of = BlameOf::Worktree(WorktreeSide::Unstaged);
            let err = run(blame_of(&state, &lanes, id, path, &of)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path:?}");
        }
        for oid in [
            "HEAD",
            "-n1",
            "ABCDEF0123456789ABCDEF0123456789ABCDEF01",
            "1234",
        ] {
            let err = run(history_page(&state, &lanes, id, "f.txt", Some(oid), 0)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{oid:?}");
            let of = BlameOf::Commit(oid.into());
            let err = run(blame_of(&state, &lanes, id, "f.txt", &of)).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{oid:?}");
            // The id is never repeated raw: only through Rust's quoting.
            assert!(!err.message.contains("\u{0}"));
        }
        let err = run(history_page(&state, &lanes, id, "f.txt", None, u32::MAX)).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
        // A closed tab is refused as any command refuses it.
        assert!(run(history_page(&state, &lanes, RepoId(999), "f.txt", None, 0)).is_err());

        let page = run(history_page(&state, &lanes, id, "f.txt", None, 0)).unwrap();
        assert_eq!(page.commits.len(), 1);
        assert_eq!(page.commits[0].summary, "first");
        let of = BlameOf::Worktree(WorktreeSide::Unstaged);
        let BlameAnswer::Blamed(b) = run(blame_of(&state, &lanes, id, "f.txt", &of)).unwrap()
        else {
            panic!("refused");
        };
        assert_eq!(b.lines, 1);
    }
}

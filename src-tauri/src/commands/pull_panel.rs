//! The PULL REQUESTS section of the left panel: the repository's open pull requests (one
//! GraphQL request per refresh), checking one out, merging one on GitHub, and opening the
//! repository's pull request page.
//!
//! The repository is the one pull requests belong to ([`pull_home`]); its owner and name
//! come only from its remote's address. Every request runs off the main thread and outside
//! the write turn. The list is held in memory per repository ([`PullListHeld`]): replaced
//! only by an answer to the newest request for the same repository, remote and account.
//! A number the interface sends is looked up in that held list and refused when absent;
//! the head, its commit id and the base used are the held ones, never the interface's.
//! Titles are never logged, never put in an error, an event or a step's record. The token
//! is lent to the core's request functions inside `GithubAccount::with_token` or
//! `with_token_noting` and does not reach the interface.

use std::sync::atomic::{AtomicU64, Ordering};

use memegit_core::github::pull_list::{self, MergeMethod, PullAnswer, PullItem, PullParent};
use memegit_core::github::pull_merge::{self, MergeProblem};
use memegit_core::github::pulls::{self, PullProblem};
use memegit_core::read::pull_request::{PullHome, pull_home, remote_branch_of, with_targets};
use memegit_core::write::progress::Progress;
use memegit_core::write::pull_ops::{PrFetch, not_fetched, pr_branch};
use memegit_core::{CoreError, ErrorKind, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use super::pulls::{PrAccount, problem_error, standing};
use super::repo::off_main;
use crate::events::op_progress;
use crate::state::{AppState, PullListHeld, PullListKey, RepoId};

/// Tickets of list requests, across every repository: never reused while the app runs, so
/// an answer can never pass for a later request's.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Which of the open pull requests the section shows.
#[derive(Deserialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrFilter {
    /// Authored by the signed-in login.
    Mine,
    /// Every open pull request listed.
    All,
}

/// The open pull requests of the repository pull requests belong to.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PullList {
    /// `OWNER/REPO`: the repository the list is for.
    pub repo_key: String,
    /// Newest first; only the signed-in login's for [`PrFilter::Mine`].
    pub items: Vec<PullItem>,
    /// GitHub has more open pull requests than the first 100: `More on GitHub…`.
    pub more: bool,
    /// The merge methods the repository allows (all three when GitHub does not say), in
    /// the dialog's order.
    pub methods: Vec<MergeMethod>,
    /// The repository this one was forked from, when it is a fork.
    pub parent: Option<PullParent>,
}

/// What [`pr_list`] answers.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum PrList {
    /// The repository pull requests belong to is not on GitHub (or there is no remote): no
    /// section. No request.
    NotGithub,
    /// No account is signed in (or sign-in is not set up in this build): `Connect to
    /// GitHub to see pull requests`. No request, or a `401` dropped the sign-in.
    SignIn,
    /// The account lacks the `repo` permission. No request.
    ConnectAgain,
    /// A newer request was made, or the repository's remote or the account changed, before
    /// this answer came: it was dropped, and what is shown stays.
    Dropped,
    /// The list, as the core read it from GitHub's answer and filtered it.
    Listed(PullList),
}

/// The open pull requests of repository `id`'s GitHub repository (the first 100, newest
/// first), `filter`ed in the core: one request. `Err` for a refusal, with its sentence.
/// Takes no write turn. The answer is held for this tab: `pr_checkout` and `pr_merge` act
/// only on numbers it holds, and `pr_open` accepts them among others.
#[tauri::command]
pub async fn pr_list(app: AppHandle, id: RepoId, filter: PrFilter) -> Result<PrList> {
    off_main(app, move |state| list(state, id, filter)).await
}

/// Checks out pull request `number` of repository `id` (one the held list has), as
/// operation `op_id`: a head in this repository as its remote branch is switched to (its
/// remote fetched first when the branch is not there yet); a fork's head fetched as
/// `pr/N`, then switched to.
///
/// A `number` the held list does not have for the repository, remote and account as they are now is
/// refused; the head and remote used are the held ones. A fetch is filed as a fetch step (a fork's
/// `pr/N` cannot be undone, the remote's fetch has nothing to undo) and the switch as an undoable
/// step, each in its own write turn. It sends no `RepoChanged` itself: the tab's file watcher, when
/// one runs, reports the fetch and the switch. Its fetch does not touch the fetch status or the
/// auto fetch interval. `op_id` is registered first; a cancel stops the fetch.
#[tauri::command]
pub async fn pr_checkout(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    number: u32,
    op_id: String,
) -> Result<()> {
    checkout(&state, id, number, &op_id, op_progress(&app, &op_id)).await
}

/// Merges pull request `number` of repository `id` on GitHub with `method`, only while
/// its head is still `head_oid` (the commit the list showed), as operation `op_id`.
/// Nothing in the repository changes, and no `RepoChanged` is sent.
///
/// Refused before any request, among other checks: no sign-in or no `repo` permission, a
/// number the held list does not have, a stale list or a `head_oid` that is not the held
/// head, a draft, a method the repository does not allow, and an `op_id` that is not a UUID
/// or is already running. The request runs outside the write turn; a
/// request that was sent is then recorded as a step through the repository's record
/// queue: a merge GitHub made cannot be undone, a refusal has nothing to undo. A merge
/// GitHub made whose step could not be recorded sends `MergeNotRecorded`. A cancel stops
/// it only before the request.
#[tauri::command]
pub async fn pr_merge(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    number: u32,
    method: MergeMethod,
    head_oid: String,
    op_id: String,
) -> Result<()> {
    let (outcome, record) = merge_sent(&state, id, number, method, &head_oid, &op_id, || {}).await;
    if let Some(record) = record {
        state.merge_records.queue(id, record, tell_window(&app));
    }
    outcome
}

/// Opens the pull request page of repository `id`'s GitHub repository in the browser. The
/// address is built by the core from the owner and name of the remote's address; a
/// repository whose pull requests are not on GitHub is refused.
#[tauri::command]
pub async fn pr_open_list(app: AppHandle, id: RepoId) -> Result<()> {
    off_main(app, move |state| open_list(state, id)).await
}

/// A refusal of `kind` with the app's `message`.
fn refusal(kind: ErrorKind, message: impl Into<String>) -> CoreError {
    CoreError::new(kind, message)
}

/// The refusal of a number the held list does not have for the repository now.
fn not_held() -> CoreError {
    refusal(
        ErrorKind::PullChanged,
        "This pull request is not in the list memegit holds. Refresh and look again.",
    )
}

/// The body of [`pr_list`]: the request ([`begin`], the request, [`finish`]).
fn list(state: &AppState, id: RepoId, filter: PrFilter) -> Result<PrList> {
    let Some(home) = pull_home(&state.repo(id)?)? else {
        state.pull_lists().remove(&id);
        return Ok(PrList::NotGithub);
    };
    let login = match (standing(state), state.github().signed_in()) {
        (PrAccount::Ready, Some(signed)) => signed.login,
        (PrAccount::ConnectAgain, _) => {
            state.pull_lists().remove(&id);
            return Ok(PrList::ConnectAgain);
        }
        _ => {
            state.pull_lists().remove(&id);
            return Ok(PrList::SignIn);
        }
    };
    let key = PullListKey {
        repo: home.repo.clone(),
        remote: home.remote.clone(),
        login,
    };
    let ticket = begin(state, id, &key)?;
    let github = state.github();
    let got = with_targets(&state.repo(id)?, &home.remote, |listed| {
        github.with_token(|e, t| pull_list::read(e, t, &home.repo, listed))
    })?;
    finish(state, id, ticket, &key, got, filter)
}

/// Notes a request for `key` as the newest of repository `id`; its ticket. What is held
/// for another key is dropped.
fn begin(state: &AppState, id: RepoId, key: &PullListKey) -> Result<u64> {
    let mut lists = state.pull_lists();
    // Under the lock `forget` takes after the tab is gone, so nothing is kept for a
    // closed tab.
    state.repo(id)?;
    let ticket = ASKED.fetch_add(1, Ordering::SeqCst) + 1;
    let held = lists.entry(id).or_insert_with(|| PullListHeld {
        asked: ticket,
        key: key.clone(),
        answer: None,
        stale: false,
    });
    if held.key != *key {
        *held = PullListHeld {
            asked: ticket,
            key: key.clone(),
            answer: None,
            stale: false,
        };
    }
    held.asked = ticket;
    Ok(ticket)
}

/// Takes `got`, the answer to request `ticket` for `key`, unless a newer request was made
/// since, or the repository's home remote, its repository or the account changed: then it
/// is [`PrList::Dropped`], whatever it was.
fn finish(
    state: &AppState,
    id: RepoId,
    ticket: u64,
    key: &PullListKey,
    got: std::result::Result<PullAnswer, PullProblem>,
    filter: PrFilter,
) -> Result<PrList> {
    let now = state
        .repo(id)
        .ok()
        .and_then(|r| pull_home(&r).ok().flatten());
    let login = state.github().signed_in().map(|s| s.login);
    let same = now.is_some_and(|h| h.repo == key.repo && h.remote == key.remote)
        && login.as_ref() == Some(&key.login);
    let mut lists = state.pull_lists();
    let Some(held) = lists
        .get_mut(&id)
        .filter(|h| h.asked == ticket && h.key == *key)
    else {
        return Ok(PrList::Dropped);
    };
    // The `401` dropped the sign-in (so the account reads as changed): said as such.
    if got == Err(PullProblem::SignedOut) {
        lists.remove(&id);
        return Ok(PrList::SignIn);
    }
    if !same {
        return Ok(PrList::Dropped);
    }
    match got {
        Ok(answer) => {
            let shown = view(key, &answer, filter);
            held.answer = Some(answer);
            held.stale = false;
            Ok(PrList::Listed(shown))
        }
        Err(problem) => Err(problem_error(problem, "", "")),
    }
}

/// `answer` as the interface gets it for `key` and `filter`.
fn view(key: &PullListKey, answer: &PullAnswer, filter: PrFilter) -> PullList {
    let items = match filter {
        PrFilter::All => answer.items.clone(),
        PrFilter::Mine => pull_list::mine(&answer.items, key.login.as_deref()),
    };
    PullList {
        repo_key: format!("{}/{}", key.repo.owner, key.repo.name),
        items,
        more: answer.more,
        methods: answer.methods.clone(),
        parent: answer.parent.clone(),
    }
}

/// Pull request `number` as held for repository `id`, with the key it was listed for and
/// the methods the repository allows; refused unless the held list is for the repository,
/// remote and account as they are now.
pub(super) fn held(
    state: &AppState,
    id: RepoId,
    number: u32,
) -> Result<(PullListKey, PullItem, Vec<MergeMethod>, bool)> {
    let home: Option<PullHome> = pull_home(&state.repo(id)?)?;
    let login = state.github().signed_in().map(|s| s.login);
    let lists = state.pull_lists();
    let found = lists.get(&id).and_then(|h| {
        let now = home.as_ref()?;
        let same = h.key.repo == now.repo
            && h.key.remote == now.remote
            && login.as_ref() == Some(&h.key.login);
        let answer = h.answer.as_ref().filter(|_| same)?;
        let item = answer.items.iter().find(|i| i.number == number)?;
        Some((h.key.clone(), item.clone(), answer.methods.clone(), h.stale))
    });
    found.ok_or_else(not_held)
}

/// The body of [`pr_checkout`].
pub(crate) async fn checkout(
    state: &AppState,
    id: RepoId,
    number: u32,
    op_id: &str,
    on_progress: impl Fn(Progress) + Send + 'static,
) -> Result<()> {
    let (key, item, _, _) = held(state, id, number)?;
    let op = state.op_begin(op_id)?;
    let writer = state.writer(id)?;
    let remote = key.remote.as_str();
    if item.head_in_fork {
        writer
            .pr_fetch(
                Some(op.id()),
                remote,
                PrFetch::Head(number),
                on_progress,
                op.cancel_token(),
            )
            .await?;
        // Fetched, whatever the switch says: the person can switch to it later.
        return writer
            .branch_switch(&pr_branch(number))
            .await
            .map_err(|mut e| {
                if e.kind != ErrorKind::Cancelled {
                    e.message = format!(
                        "{} {} was fetched, so you can switch to it later.",
                        e.message.trim_end(),
                        pr_branch(number)
                    );
                }
                e
            });
    }
    // Where the remote's fetch refspec keeps the branch, as delete and set-upstream find it.
    let listed = || remote_branch_of(&state.repo(id)?, remote, &item.head);
    let found = match listed()? {
        Some(found) => found,
        None => {
            writer
                .pr_fetch(
                    Some(op.id()),
                    remote,
                    PrFetch::Remote,
                    on_progress,
                    op.cancel_token(),
                )
                .await?;
            listed()?
                .ok_or_else(|| refusal(ErrorKind::Internal, not_fetched(remote, &item.head)))?
        }
    };
    // As a remote branch: a local branch literally named `REMOTE/HEAD` is never taken
    // for it.
    writer.remote_branch_switch(&found).await
}

/// A merge's outcome to record as its step once the write turn is free.
pub(crate) struct Record {
    /// The pull request's number, as sent to GitHub.
    pub(crate) number: u32,
    /// GitHub merged it: a record that is missing is told.
    pub(crate) merged: bool,
    /// Records the step; `true` when a merge GitHub made could not be recorded.
    pub(crate) run: std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>,
}

/// Told for each merge GitHub made whose step could not be recorded: pull request
/// `number`, by the number the app sent, never by text from an answer.
pub(crate) fn merge_not_recorded(number: u32) -> String {
    format!(
        "Pull request #{number} was merged, but the step could not be recorded, so this merge \
         cannot be undone from here."
    )
}

/// A merge GitHub made in repository `id` could not be recorded as a step: notify, under
/// that repository, with `message` ([`merge_not_recorded`]). Sent once per record.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct MergeNotRecorded {
    /// The tab the merge was made from.
    pub id: RepoId,
    /// The app's sentence, from `merge_not_recorded`.
    pub message: String,
}

/// Tells that pull request `number` of repository `id` was merged but not recorded.
pub(crate) type Tell = std::sync::Arc<dyn Fn(RepoId, u32) + Send + Sync>;

/// The merges' records, one queue per repository: each runs its records one after
/// another in the order the merges were answered, so two merges of one repository never
/// record out of order, and a turn held in one repository holds up no other.
#[derive(Default)]
pub(crate) struct RecordQueues(
    std::sync::Mutex<std::collections::HashMap<RepoId, tokio::sync::mpsc::UnboundedSender<Record>>>,
);

impl RecordQueues {
    /// Queues `record` for repository `id`; a missing record is said with `tell`.
    pub(crate) fn queue(&self, id: RepoId, record: Record, tell: Tell) {
        let mut queues = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let record = match queues.get(&id) {
            None => record,
            Some(queue) => match queue.send(record) {
                Ok(()) => return,
                // Its task is gone: a new queue takes this record and the next.
                Err(tokio::sync::mpsc::error::SendError(record)) => record,
            },
        };
        let (queue, records) = tokio::sync::mpsc::unbounded_channel();
        tauri::async_runtime::spawn(run_records(id, records, tell.clone()));
        if let Err(tokio::sync::mpsc::error::SendError(record)) = queue.send(record)
            && record.merged
        {
            tell(id, record.number);
        }
        queues.insert(id, queue);
    }
}

/// Runs repository `id`'s records in order. Each runs in a task of its own, so one that
/// panics is told like one that failed, and the next still runs.
async fn run_records(
    id: RepoId,
    mut records: tokio::sync::mpsc::UnboundedReceiver<Record>,
    tell: Tell,
) {
    while let Some(Record {
        number,
        merged,
        run,
    }) = records.recv().await
    {
        let missing = tauri::async_runtime::spawn(run).await.unwrap_or(merged);
        if missing {
            tell(id, number);
        }
    }
}

/// Sends [`MergeNotRecorded`] to the window.
fn tell_window(app: &AppHandle) -> Tell {
    let app = app.clone();
    std::sync::Arc::new(move |id, number| {
        let event = MergeNotRecorded {
            id,
            message: merge_not_recorded(number),
        };
        if let Err(e) = tauri_specta::Event::emit(&event, &app) {
            eprintln!("memegit: could not send MergeNotRecorded: {e}");
        }
    })
}

/// The body of [`pr_merge`]: the checks against the held list, then the request outside
/// the turn. Gives back its outcome at once, and the step's record to run (`None` when
/// nothing was sent), which [`pr_merge`] queues: a long fetch or push may hold the turn,
/// GitHub has merged by then, and Cancel can do nothing more. `before_send` runs once the
/// checks passed, just before the request (tests cancel there); a cancel by then sends
/// nothing.
pub(crate) async fn merge_sent(
    state: &AppState,
    id: RepoId,
    number: u32,
    method: MergeMethod,
    head_oid: &str,
    op_id: &str,
    before_send: impl FnOnce(),
) -> (Result<()>, Option<Record>) {
    match merge_request(state, id, number, method, head_oid, op_id, before_send).await {
        Ok((outcome, writer, base)) => {
            let recorded = outcome.clone();
            let merged = outcome.is_ok();
            let record = Record {
                number,
                merged,
                // The outcome is already told. A refusal is recorded with its error and
                // returned as it; only a merge GitHub made whose step is missing is said.
                run: Box::pin(async move {
                    let result = writer
                        .pr_merge_record(number, base.as_deref(), recorded)
                        .await;
                    merged && result.is_err()
                }),
            };
            (outcome, Some(record))
        }
        Err(e) => (Err(e), None),
    }
}

/// A merge request's outcome, with the writer and base its step is recorded with.
type Sent = (
    Result<()>,
    std::sync::Arc<memegit_core::write::RepoWriter>,
    Option<String>,
);

/// The checks and the request of [`merge_sent`]: what was sent and how it went; `Err` when
/// nothing was sent.
async fn merge_request(
    state: &AppState,
    id: RepoId,
    number: u32,
    method: MergeMethod,
    head_oid: &str,
    op_id: &str,
    before_send: impl FnOnce(),
) -> Result<Sent> {
    match standing(state) {
        PrAccount::Ready => {}
        PrAccount::SignIn => return Err(problem_error(PullProblem::SignedOut, "", "")),
        PrAccount::ConnectAgain => return Err(problem_error(PullProblem::NotAllowed, "", "")),
    }
    let (key, item, methods, stale) = held(state, id, number)?;
    let changed = || {
        refusal(
            ErrorKind::PullChanged,
            pull_merge::sentence(MergeProblem::Changed, number),
        )
    };
    if stale || item.head_oid != head_oid {
        return Err(changed());
    }
    if item.draft {
        return Err(refusal(ErrorKind::Internal, "This is a draft."));
    }
    if !methods.contains(&method) {
        // The kind GitHub's own refusal of it has (below).
        return Err(refusal(
            ErrorKind::Io,
            pull_merge::sentence(MergeProblem::NotAllowed, number),
        ));
    }
    let op = state.op_begin(op_id)?;
    let writer = state.writer(id)?;
    before_send();
    if op.cancel_token().is_cancelled() {
        return Err(refusal(
            ErrorKind::Cancelled,
            "Cancelled. Nothing was merged.",
        ));
    }
    let github = state.github();
    let (repo, sha) = (key.repo.clone(), item.head_oid.clone());
    let sent = tokio::task::spawn_blocking(move || {
        github.with_token_noting(|e, t, refused| {
            let merged = pull_merge::merge(e, t, &repo, number, method, &sha);
            *refused |= merged == Err(MergeProblem::Other(PullProblem::SignedOut));
            Ok(merged)
        })
    })
    .await
    .map_err(|_| refusal(ErrorKind::Internal, "The command stopped unexpectedly."))?;
    let merged = match sent {
        Ok(merged) => merged,
        // No token: nothing was sent.
        Err(problem) => return Err(problem_error(problem, "", "")),
    };
    // The request went: whatever its outcome, the list is asked again before another.
    {
        let mut lists = state.pull_lists();
        if let Some(h) = lists.get_mut(&id).filter(|h| h.key == key) {
            h.stale = true;
            if merged.is_ok()
                && let Some(answer) = h.answer.as_mut()
            {
                answer.items.retain(|i| i.number != number);
            }
        }
    }
    let outcome = merged.map_err(|problem| match problem {
        MergeProblem::Changed => changed(),
        MergeProblem::NotAllowed => refusal(ErrorKind::Io, pull_merge::sentence(problem, number)),
        MergeProblem::Other(p) => problem_error(p, "", ""),
    });
    Ok((outcome, writer, item.base))
}

/// The body of [`pr_open_list`].
fn open_list(state: &AppState, id: RepoId) -> Result<()> {
    let Some(home) = pull_home(&state.repo(id)?)? else {
        return Err(refusal(
            ErrorKind::Internal,
            "This repository's pull requests are not on GitHub.",
        ));
    };
    (state.opener())(&pulls::list_address(&home.repo))
}

/// The parent held for the repository `repo` of repository `id`, from its newest list.
pub(crate) fn held_parent(
    state: &AppState,
    id: RepoId,
    repo: &memegit_core::github::pulls::GithubRepo,
) -> Option<PullParent> {
    state
        .pull_lists()
        .get(&id)
        .filter(|h| h.key.repo == *repo)
        .and_then(|h| h.answer.as_ref())
        .and_then(|a| a.parent.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::pulls::{PrInput, PrOutcome, create, entry, open};
    use memegit_core::github::pull_list::{LIST_QUERY, PullState};
    use memegit_core::github::test_server::{Reply, TestServer};
    use memegit_core::github::{Endpoints, MemoryStore, SecretStore};
    use memegit_core::steps::{CannotUndo, StepKind, UndoState};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    const OP: &str = "4f1c2b3a-5d6e-4f70-8a9b-0c1d2e3f4a5b";
    const OP2: &str = "5f1c2b3a-5d6e-4f70-8a9b-0c1d2e3f4a5b";

    /// A working repository on `main` whose remote `origin` reads as
    /// `https://github.com/o/r.git`; Git is told (`url.<bare>.insteadOf`) to use a local
    /// bare repository for that address, so every fetch reads the local folder, never the
    /// network (and `GIT_ALLOW_PROTOCOL=file` refuses anything else). The bare repository
    /// has `main` and `feature`, both fetched, and a fork's head at `refs/pull/7/head`.
    struct Repos {
        _tmp: tempfile::TempDir,
        env: HashMap<String, String>,
        work: PathBuf,
        bare: PathBuf,
        /// The commit `refs/pull/7/head` is at.
        fork_head: String,
    }

    impl Repos {
        fn new() -> Repos {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let home = base.join("home");
            std::fs::create_dir(&home).unwrap();
            std::fs::write(home.join("gitconfig"), "").unwrap();
            let mut env = HashMap::new();
            env.insert("PATH".into(), std::env::var("PATH").unwrap_or_default());
            env.insert("HOME".into(), home.to_string_lossy().into_owned());
            env.insert(
                "GIT_CONFIG_GLOBAL".into(),
                home.join("gitconfig").to_string_lossy().into_owned(),
            );
            env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
            env.insert("GIT_TERMINAL_PROMPT".into(), "0".into());
            env.insert("GIT_ALLOW_PROTOCOL".into(), "file".into());
            for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
                env.insert(k.into(), "T".into());
            }
            for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
                env.insert(k.into(), "t@example.com".into());
            }
            let (work, bare) = (base.join("work"), base.join("remote.git"));
            let mut r = Repos {
                _tmp: tmp,
                env,
                work,
                bare,
                fork_head: String::new(),
            };
            r.git(&base, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
            r.git(&base, &["init", "-q", "-b", "main", "work"]);
            r.commit("first");
            r.at(&["branch", "feature"]);
            let bare = r.bare.to_string_lossy().into_owned();
            r.at(&["remote", "add", "origin", "https://github.com/o/r.git"]);
            r.at(&[
                "config",
                &format!("url.{bare}.insteadOf"),
                "https://github.com/o/r.git",
            ]);
            r.at(&["push", "-q", "origin", "main", "feature"]);
            r.at(&["branch", "-q", "-D", "feature"]);
            r.at(&["switch", "-q", "-c", "theirs"]);
            r.commit("From a fork");
            r.fork_head = r.at(&["rev-parse", "HEAD"]);
            r.at(&["push", "-q", "origin", "theirs:refs/pull/7/head"]);
            r.at(&["switch", "-q", "main"]);
            r.at(&["branch", "-q", "-D", "theirs"]);
            r.at(&["fetch", "-q", "origin"]);
            r
        }

        fn git(&self, dir: &Path, args: &[&str]) -> String {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .env_clear()
                .envs(&self.env)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        }

        fn at(&self, args: &[&str]) -> String {
            self.git(&self.work, args)
        }

        fn commit(&self, message: &str) {
            self.at(&["commit", "-q", "--allow-empty", "-m", message]);
        }

        fn current(&self) -> String {
            self.at(&["branch", "--show-current"])
        }
    }

    struct App {
        state: AppState,
        id: RepoId,
    }

    fn app(repos: &Repos, signed: bool, base: &str) -> App {
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        state.start_writes(
            memegit_core::write::EnvSource::fixed(repos.env.clone()),
            |_| {},
        );
        let store = MemoryStore::default();
        if signed {
            store
                .save(&format!("memegit-github-v2\nocto-me\nrepo\n{TOKEN}"))
                .unwrap();
        }
        state.use_github_store(Endpoints::local(base), "client", Box::new(store));
        let id = state.open(&repos.work).unwrap().id;
        App { state, id }
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    fn oid(c: char) -> String {
        c.to_string().repeat(40)
    }

    /// A pull request node as GitHub answers it.
    fn node(number: u32, author: &str, head: &str, fork: bool) -> Value {
        json!({
            "number": number,
            "title": format!("Title of {number}"),
            "isDraft": false,
            "author": { "login": author },
            "headRefName": head,
            "headRefOid": oid('a'),
            "isCrossRepository": fork,
            "baseRefName": "main",
            "reviewDecision": null,
            "commits": { "nodes": [ { "commit": { "statusCheckRollup": null } } ] },
        })
    }

    fn list_reply(nodes: Vec<Value>, repository: Value) -> Reply {
        let mut repository = repository;
        repository["pullRequests"] =
            json!({ "pageInfo": { "hasNextPage": false }, "nodes": nodes });
        Reply::json(
            200,
            &json!({ "data": { "repository": repository } }).to_string(),
        )
    }

    fn usual() -> Reply {
        list_reply(
            vec![
                node(131, "ana", "nest", false),
                node(128, "octo-me", "feature", false),
                node(7, "Octo-Me", "theirs", true),
            ],
            json!({ "squashMergeAllowed": false }),
        )
    }

    fn listed(a: &App, filter: PrFilter) -> PullList {
        match list(&a.state, a.id, filter).unwrap() {
            PrList::Listed(l) => l,
            other => panic!("not listed: {other:?}"),
        }
    }

    fn numbers(l: &PullList) -> Vec<u32> {
        l.items.iter().map(|i| i.number).collect()
    }

    #[test]
    fn the_list_is_one_request_and_mine_is_filtered_by_the_signed_in_login() {
        let server = TestServer::start(vec![usual(), usual()]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        let mine = listed(&a, PrFilter::Mine);
        assert_eq!(numbers(&mine), [128, 7]);
        assert_eq!(mine.repo_key, "o/r");
        assert_eq!(mine.methods, [MergeMethod::Merge, MergeMethod::Rebase]);
        assert_eq!(mine.parent, None);
        assert!(!mine.more);
        assert_eq!(mine.items[0].state, PullState::Ready);
        assert_eq!(mine.items[0].base.as_deref(), Some("main"));
        let all = listed(&a, PrFilter::All);
        assert_eq!(numbers(&all), [131, 128, 7]);
        let seen = server.seen();
        assert_eq!(seen.len(), 2);
        for s in &seen {
            assert_eq!((s.method.as_str(), s.path.as_str()), ("POST", "/graphql"));
            let body: Value = serde_json::from_str(&s.body).unwrap();
            assert_eq!(
                body,
                json!({ "query": LIST_QUERY, "variables": { "owner": "o", "name": "r" } })
            );
        }
    }

    #[test]
    fn the_list_belongs_to_the_upstreams_remote() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        let bare = repos.bare.to_string_lossy().into_owned();
        repos.at(&["remote", "add", "up", "git@github.com:team/app.git"]);
        repos.at(&[
            "config",
            &format!("url.{bare}.insteadOf"),
            "git@github.com:team/app.git",
        ]);
        repos.at(&[
            "config",
            "--add",
            &format!("url.{bare}.insteadOf"),
            "https://github.com/o/r.git",
        ]);
        repos.at(&["fetch", "-q", "up"]);
        repos.at(&["branch", "-q", "-u", "up/main"]);
        let a = app(&repos, true, &server.base);
        assert_eq!(listed(&a, PrFilter::All).repo_key, "team/app");
        let body: Value = serde_json::from_str(&server.seen()[0].body).unwrap();
        assert_eq!(body["variables"], json!({ "owner": "team", "name": "app" }));
    }

    #[test]
    fn no_request_without_a_github_repository_or_a_sign_in() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        let a = app(&repos, false, &server.base);
        assert_eq!(
            list(&a.state, a.id, PrFilter::Mine).unwrap(),
            PrList::SignIn
        );
        let a = app(&repos, true, &server.base);
        repos.at(&["remote", "set-url", "origin", "https://example.com/o/r.git"]);
        assert_eq!(
            list(&a.state, a.id, PrFilter::All).unwrap(),
            PrList::NotGithub
        );
        assert!(server.seen().is_empty());
    }

    #[test]
    fn a_401_drops_the_sign_in_and_a_refusal_keeps_its_sentence() {
        let server = TestServer::start(vec![
            Reply::json(403, "{}"),
            Reply::json(
                200,
                r#"{"errors":[{"type":"FORBIDDEN","message":"GITHUBS"}],"data":null}"#,
            ),
            Reply::json(401, "{}"),
        ]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        for _ in 0..2 {
            let err = list(&a.state, a.id, PrFilter::All).unwrap_err();
            assert!(
                err.message.starts_with("GitHub did not allow this."),
                "{}",
                err.message
            );
            assert!(!err.message.contains("GITHUBS"));
        }
        assert_eq!(list(&a.state, a.id, PrFilter::All).unwrap(), PrList::SignIn);
        assert!(a.state.github().signed_in().is_none());
        assert_eq!(server.seen().len(), 3);
    }

    fn answer_of(numbers: &[u32]) -> PullAnswer {
        PullAnswer {
            items: numbers
                .iter()
                .map(|n| PullItem {
                    number: *n,
                    title: String::new(),
                    author: None,
                    draft: false,
                    state: PullState::Ready,
                    blocked_by: None,
                    head: "feature".into(),
                    head_in_fork: false,
                    head_oid: oid('a'),
                    base: None,
                })
                .collect(),
            more: false,
            methods: vec![],
            parent: None,
        }
    }

    fn key_now(a: &App) -> PullListKey {
        let home = pull_home(&a.state.repo(a.id).unwrap()).unwrap().unwrap();
        PullListKey {
            repo: home.repo,
            remote: home.remote,
            login: Some("octo-me".into()),
        }
    }

    fn held_numbers(a: &App) -> Vec<u32> {
        a.state
            .pull_lists()
            .get(&a.id)
            .and_then(|h| h.answer.as_ref())
            .map(|ans| ans.items.iter().map(|i| i.number).collect())
            .unwrap_or_default()
    }

    #[test]
    fn an_older_answer_never_replaces_a_newer_one_in_either_order() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        let key = key_now(&a);
        // The newer answer first, then the older.
        let older = begin(&a.state, a.id, &key).unwrap();
        let newer = begin(&a.state, a.id, &key).unwrap();
        let got = finish(
            &a.state,
            a.id,
            newer,
            &key,
            Ok(answer_of(&[2])),
            PrFilter::All,
        )
        .unwrap();
        assert!(matches!(got, PrList::Listed(_)));
        let got = finish(
            &a.state,
            a.id,
            older,
            &key,
            Ok(answer_of(&[1])),
            PrFilter::All,
        )
        .unwrap();
        assert_eq!(got, PrList::Dropped);
        assert_eq!(held_numbers(&a), [2]);
        // The older first, then the newer.
        let older = begin(&a.state, a.id, &key).unwrap();
        let newer = begin(&a.state, a.id, &key).unwrap();
        let got = finish(
            &a.state,
            a.id,
            older,
            &key,
            Ok(answer_of(&[3])),
            PrFilter::All,
        )
        .unwrap();
        assert_eq!(got, PrList::Dropped);
        assert_eq!(held_numbers(&a), [2]);
        // An older refusal is dropped too, not shown.
        let got = finish(
            &a.state,
            a.id,
            older,
            &key,
            Err(PullProblem::NotAllowed),
            PrFilter::All,
        )
        .unwrap();
        assert_eq!(got, PrList::Dropped);
        finish(
            &a.state,
            a.id,
            newer,
            &key,
            Ok(answer_of(&[4])),
            PrFilter::All,
        )
        .unwrap();
        assert_eq!(held_numbers(&a), [4]);
    }

    #[test]
    fn an_answer_after_the_remote_the_account_or_the_tab_changed_is_dropped() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        let key = key_now(&a);
        // The remote's repository changed while it was asked.
        let ticket = begin(&a.state, a.id, &key).unwrap();
        repos.at(&[
            "remote",
            "set-url",
            "origin",
            "https://github.com/o/other.git",
        ]);
        let got = finish(
            &a.state,
            a.id,
            ticket,
            &key,
            Ok(answer_of(&[1])),
            PrFilter::All,
        );
        assert_eq!(got.unwrap(), PrList::Dropped);
        assert_eq!(held_numbers(&a), Vec::<u32>::new());
        repos.at(&["remote", "set-url", "origin", "https://github.com/o/r.git"]);
        // The account changed.
        let ticket = begin(&a.state, a.id, &key).unwrap();
        a.state.github().disconnect().unwrap();
        let got = finish(
            &a.state,
            a.id,
            ticket,
            &key,
            Ok(answer_of(&[1])),
            PrFilter::All,
        );
        assert_eq!(got.unwrap(), PrList::Dropped);
        assert_eq!(held_numbers(&a), Vec::<u32>::new());
        // The tab closed: nothing kept.
        let ticket = begin(&a.state, a.id, &key).unwrap();
        a.state.close(a.id).unwrap();
        let got = finish(
            &a.state,
            a.id,
            ticket,
            &key,
            Ok(answer_of(&[1])),
            PrFilter::All,
        );
        assert_eq!(got.unwrap(), PrList::Dropped);
        assert!(a.state.pull_lists().get(&a.id).is_none());
    }

    #[test]
    fn a_head_in_this_repository_is_checked_out_as_its_remote_branch() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        rt().block_on(checkout(&a.state, a.id, 128, OP, |_| {}))
            .unwrap();
        assert_eq!(repos.current(), "feature");
        assert_eq!(
            repos.at(&["rev-parse", "--abbrev-ref", "feature@{upstream}"]),
            "origin/feature"
        );
        assert_eq!(server.seen().len(), 1);
        assert_eq!(a.state.running_ops(), 0);
    }

    /// A remote whose fetch refspec keeps its branches elsewhere: the head is found
    /// there and switched to, never called not fetched.
    #[test]
    fn a_head_kept_elsewhere_by_the_fetch_refspec_is_switched_to() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        repos.at(&[
            "config",
            "remote.origin.fetch",
            "+refs/heads/*:refs/remotes/mirror/*",
        ]);
        for gone in ["main", "feature", "nest"] {
            let _ = repos.at(&["update-ref", "-d", &format!("refs/remotes/origin/{gone}")]);
        }
        repos.at(&["fetch", "-q", "origin"]);
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        rt().block_on(checkout(&a.state, a.id, 128, OP, |_| {}))
            .unwrap();
        assert_eq!(repos.current(), "feature");
        assert_eq!(
            repos.at(&["rev-parse", "--symbolic-full-name", "feature@{upstream}"]),
            "refs/remotes/mirror/feature"
        );
    }

    #[test]
    fn a_local_branch_named_like_the_remote_head_is_not_taken_for_it() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        repos.at(&["branch", "origin/feature", "main"]);
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        rt().block_on(checkout(&a.state, a.id, 128, OP, |_| {}))
            .unwrap();
        assert_eq!(repos.current(), "feature");
        assert_eq!(
            repos.at(&["rev-parse", "--symbolic-full-name", "feature@{upstream}"]),
            "refs/remotes/origin/feature"
        );
    }

    #[test]
    fn a_head_not_fetched_yet_is_fetched_first_then_switched_to() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        // `nest` reaches the remote after the last fetch.
        repos.git(&repos.bare, &["branch", "nest", "main"]);
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        rt().block_on(checkout(&a.state, a.id, 131, OP, |_| {}))
            .unwrap();
        assert_eq!(repos.current(), "nest");
        let log: Vec<String> = a
            .state
            .oplog_list()
            .into_iter()
            .map(|e| e.command)
            .collect();
        assert!(
            log.iter()
                .any(|c| c.ends_with("fetch --prune --progress -- origin")),
            "{log:?}"
        );
        // Gone from the remote: refused with what to do.
        repos.at(&["switch", "-q", "main"]);
        let server = TestServer::start(vec![list_reply(
            vec![node(5, "ana", "gone", false)],
            json!({}),
        )]);
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        let err = rt()
            .block_on(checkout(&a.state, a.id, 5, OP, |_| {}))
            .unwrap_err();
        assert_eq!(
            err.message,
            "origin/gone is not fetched. Fetch origin, then try again."
        );
        assert_eq!(repos.current(), "main");
    }

    #[test]
    fn a_forks_head_is_checked_out_as_pr_n() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        rt().block_on(checkout(&a.state, a.id, 7, OP, |_| {}))
            .unwrap();
        assert_eq!(repos.current(), "pr/7");
        assert_eq!(repos.at(&["rev-parse", "HEAD"]), repos.fork_head);
        let log: Vec<String> = a
            .state
            .oplog_list()
            .into_iter()
            .map(|e| e.command)
            .collect();
        assert!(
            log.iter()
                .any(|c| c.ends_with("fetch --progress -- origin refs/pull/7/head:refs/heads/pr/7")),
            "{log:?}"
        );
        // Again while on it: refused in words, nothing run.
        let err = rt()
            .block_on(checkout(&a.state, a.id, 7, OP, |_| {}))
            .unwrap_err();
        assert_eq!(
            err.message,
            "pr/7 is checked out. Switch to another branch, then check out #7 again."
        );
    }

    /// B157: a fork's head fetched as `pr/N` whose switch is refused says it was fetched.
    #[test]
    fn a_forks_head_fetched_but_not_switched_to_says_so() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        // Something holds the index: the switch is refused, the fetch is not.
        std::fs::write(repos.work.join(".git/index.lock"), "").unwrap();
        let err = rt()
            .block_on(checkout(&a.state, a.id, 7, OP, |_| {}))
            .unwrap_err();
        std::fs::remove_file(repos.work.join(".git/index.lock")).unwrap();
        assert!(
            err.message
                .ends_with(" pr/7 was fetched, so you can switch to it later."),
            "{}",
            err.message
        );
        assert_eq!(repos.current(), "main");
        assert_eq!(repos.at(&["rev-parse", "pr/7"]), repos.fork_head);
    }

    #[test]
    fn a_number_the_held_list_lacks_is_refused_before_anything_runs() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        // Nothing held yet.
        let err = rt()
            .block_on(checkout(&a.state, a.id, 128, OP, |_| {}))
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::PullChanged);
        listed(&a, PrFilter::Mine);
        for number in [0, 1, 999_999_999] {
            let err = rt()
                .block_on(checkout(&a.state, a.id, number, OP, |_| {}))
                .unwrap_err();
            assert_eq!(
                err.message,
                "This pull request is not in the list memegit holds. Refresh and look again."
            );
        }
        // The remote's repository changed since: what is held is not for it.
        repos.at(&[
            "remote",
            "set-url",
            "origin",
            "https://github.com/o/other.git",
        ]);
        let err = rt()
            .block_on(checkout(&a.state, a.id, 128, OP, |_| {}))
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::PullChanged);
        assert!(
            a.state
                .oplog_list()
                .iter()
                .all(|e| !e.command.contains("fetch"))
        );
        assert_eq!(repos.current(), "main");
        assert_eq!(a.state.running_ops(), 0);
    }

    /// A merge, its step recorded before it returns.
    fn merge_in(a: &App, number: u32, method: MergeMethod, head: &str, op: &str) -> Result<()> {
        rt().block_on(async {
            let (outcome, record) =
                merge_sent(&a.state, a.id, number, method, head, op, || {}).await;
            if let Some(record) = record {
                assert!(!record.run.await, "recorded");
            }
            outcome
        })
    }

    /// Review minor 2: a merge GitHub made whose step cannot be recorded says so, in the
    /// app's words.
    #[test]
    fn a_merge_whose_step_cannot_be_recorded_says_so() {
        let server = TestServer::start(vec![usual(), Reply::json(200, r#"{"merged":true}"#)]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        let rt = rt();
        let (outcome, record) = rt.block_on(merge_sent(
            &a.state,
            a.id,
            128,
            MergeMethod::Merge,
            &oid('a'),
            OP,
            || {},
        ));
        outcome.unwrap();
        // The step cannot get the write turn: a write holds it, and the record's wait for
        // it is stopped.
        let writer = a.state.writer(a.id).unwrap();
        let record = record.expect("a record to make");
        assert_eq!((record.number, record.merged), (128, true));
        let (tell, told) = telling();
        let turn = rt.block_on(writer.turn()).unwrap();
        a.state.merge_records.queue(
            a.id,
            Record {
                run: Box::pin(async move {
                    let stop = memegit_core::write::CancelToken::new();
                    stop.cancel();
                    memegit_core::write::cancellable(stop, record.run).await
                }),
                ..record
            },
            tell,
        );
        assert_eq!(told.recv_timeout(SECOND).unwrap(), (a.id, 128));
        drop(turn);
        assert!(told.recv_timeout(SHORT).is_err(), "told once");
        assert!(writer.steps().steps.is_empty());
        assert_eq!(
            merge_not_recorded(128),
            "Pull request #128 was merged, but the step could not be recorded, so this merge \
             cannot be undone from here."
        );
    }

    const SECOND: std::time::Duration = std::time::Duration::from_secs(5);
    const SHORT: std::time::Duration = std::time::Duration::from_millis(200);

    /// A [`Tell`] that sends what it is told to the receiver returned.
    fn telling() -> (Tell, std::sync::mpsc::Receiver<(RepoId, u32)>) {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = std::sync::Mutex::new(tx);
        (
            std::sync::Arc::new(move |id, number| {
                tx.lock().unwrap().send((id, number)).unwrap();
            }),
            rx,
        )
    }

    /// A record of pull request `number` that runs `body`.
    fn fake_record(
        number: u32,
        body: impl std::future::Future<Output = bool> + Send + 'static,
    ) -> Record {
        Record {
            number,
            merged: true,
            run: Box::pin(body),
        }
    }

    /// Fix round 2: one repository's records run in the order the merges were answered,
    /// though the first takes longer.
    #[test]
    fn records_of_one_repository_run_in_order() {
        let queues = RecordQueues::default();
        let (tell, told) = telling();
        let (ran, order) = std::sync::mpsc::channel();
        for number in 1..=3u32 {
            let ran = ran.clone();
            queues.queue(
                RepoId(1),
                fake_record(number, async move {
                    if number == 1 {
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                    ran.send(number).unwrap();
                    false
                }),
                tell.clone(),
            );
        }
        let got: Vec<u32> = (0..3)
            .map(|_| order.recv_timeout(SECOND).unwrap())
            .collect();
        assert_eq!(got, [1, 2, 3]);
        assert!(told.recv_timeout(SHORT).is_err(), "nothing told");
    }

    /// Fix round 2: a failed record and a panicking one are each told once, with the
    /// number and the repository, and the next record still runs.
    #[test]
    fn a_failed_or_panicking_record_is_told_and_the_next_runs() {
        let queues = RecordQueues::default();
        let (tell, told) = telling();
        let (ran, after) = std::sync::mpsc::channel();
        queues.queue(RepoId(4), fake_record(7, async { true }), tell.clone());
        queues.queue(
            RepoId(4),
            fake_record(8, async { panic!("a record that panics") }),
            tell.clone(),
        );
        queues.queue(
            RepoId(4),
            fake_record(9, async move {
                ran.send(()).unwrap();
                false
            }),
            tell.clone(),
        );
        after.recv_timeout(SECOND).unwrap();
        assert_eq!(told.recv_timeout(SECOND).unwrap(), (RepoId(4), 7));
        assert_eq!(told.recv_timeout(SECOND).unwrap(), (RepoId(4), 8));
        assert!(told.recv_timeout(SHORT).is_err(), "each told once");
        // A refused merge that panics claims no merge.
        queues.queue(
            RepoId(4),
            Record {
                merged: false,
                ..fake_record(10, async { panic!("a refusal's record that panics") })
            },
            tell,
        );
        assert!(
            told.recv_timeout(SHORT).is_err(),
            "a refusal is not said merged"
        );
    }

    /// Fix round 2: a record held up in repository A (its turn held) holds up no record
    /// of repository B.
    #[test]
    fn a_held_turn_in_one_repository_holds_up_no_other() {
        let queues = RecordQueues::default();
        let (tell, _told) = telling();
        let held = std::sync::Arc::new(tokio::sync::Notify::new());
        let release = held.clone();
        let (ran, done) = std::sync::mpsc::channel();
        let ran_a = ran.clone();
        queues.queue(
            RepoId(1),
            fake_record(1, async move {
                release.notified().await;
                ran_a.send(1).unwrap();
                false
            }),
            tell.clone(),
        );
        queues.queue(
            RepoId(2),
            fake_record(2, async move {
                ran.send(2).unwrap();
                false
            }),
            tell,
        );
        assert_eq!(done.recv_timeout(SECOND).unwrap(), 2);
        held.notify_one();
        assert_eq!(done.recv_timeout(SECOND).unwrap(), 1);
    }

    /// B148: the merge's outcome comes back as soon as GitHub answers, though a long write
    /// holds the turn; its step is recorded once the turn is free.
    #[test]
    fn a_merge_answers_at_once_while_a_write_holds_the_turn() {
        let server = TestServer::start(vec![usual(), Reply::json(200, r#"{"merged":true}"#)]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        let writer = a.state.writer(a.id).unwrap();
        let rt = rt();
        let (outcome, record) = rt.block_on(async {
            let turn = writer.turn().await.unwrap();
            let merged = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                merge_sent(
                    &a.state,
                    a.id,
                    128,
                    MergeMethod::Merge,
                    &oid('a'),
                    OP,
                    || {},
                ),
            )
            .await
            .expect("the merge waited for the turn");
            assert!(
                writer.steps().steps.is_empty(),
                "not recorded while the turn is held"
            );
            drop(turn);
            merged
        });
        outcome.unwrap();
        assert!(!rt.block_on(record.expect("a record to make").run));
        let steps = writer.steps().steps;
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].title, "Merge #128 into main on GitHub");
        assert_eq!(a.state.running_ops(), 0);
    }

    #[test]
    fn a_merge_sends_the_method_and_the_held_head_and_is_a_step_that_cannot_be_undone() {
        let server = TestServer::start(vec![usual(), Reply::json(200, r#"{"merged":true}"#)]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        listed(&a, PrFilter::All);
        let head = repos.at(&["rev-parse", "HEAD"]);
        merge_in(&a, 128, MergeMethod::Rebase, &oid('a'), OP).unwrap();
        let seen = server.seen();
        assert_eq!(seen.len(), 2);
        assert_eq!(
            (seen[1].method.as_str(), seen[1].path.as_str()),
            ("PUT", "/repos/o/r/pulls/128/merge")
        );
        let body: Value = serde_json::from_str(&seen[1].body).unwrap();
        assert_eq!(body, json!({ "merge_method": "rebase", "sha": oid('a') }));
        // Nothing local changed.
        assert_eq!(repos.at(&["rev-parse", "HEAD"]), head);
        assert_eq!(repos.current(), "main");
        // The step: number and base only, no title.
        let steps = a.state.writer(a.id).unwrap().steps().steps;
        let step = &steps[0];
        assert_eq!(step.kind, StepKind::PullRequestMerge);
        assert_eq!(step.title, "Merge #128 into main on GitHub");
        assert_eq!(step.undo, UndoState::Cannot(CannotUndo::OnGithub));
        let log = a.state.oplog_list();
        assert!(
            log.iter()
                .all(|e| !e.command.contains("Title of") && !e.output.contains("Title of"))
        );
        // The held list is stale and lacks it: the list is asked again before another merge.
        assert_eq!(held_numbers(&a), [131, 7]);
        let err = merge_in(&a, 131, MergeMethod::Merge, &oid('a'), OP).unwrap_err();
        assert_eq!(err.kind, ErrorKind::PullChanged);
        assert_eq!(server.seen().len(), 2);
        assert_eq!(a.state.running_ops(), 0);
    }

    #[test]
    fn each_merge_refusal_has_its_sentence() {
        let repos = Repos::new();
        for (reply, kind, sentence) in [
            (
                Reply::json(409, r#"{"message":"GITHUBS"}"#),
                ErrorKind::PullChanged,
                "#128 changed on GitHub. Refresh and look again.",
            ),
            (
                Reply::json(405, r#"{"message":"GITHUBS"}"#),
                ErrorKind::Io,
                "GitHub did not allow this merge.",
            ),
            (
                Reply::json(401, "{}"),
                ErrorKind::Io,
                "Sign in to GitHub again.",
            ),
            (
                Reply::json(422, "{}"),
                ErrorKind::PullRefused,
                "GitHub refused the pull request.",
            ),
            (
                Reply::json(502, "{}"),
                ErrorKind::Io,
                "Could not reach GitHub. Try again.",
            ),
        ] {
            let server = TestServer::start(vec![usual(), reply]);
            let a = app(&repos, true, &server.base);
            listed(&a, PrFilter::All);
            let err = merge_in(&a, 128, MergeMethod::Merge, &oid('a'), OP).unwrap_err();
            assert_eq!((err.kind, err.message.as_str()), (kind, sentence));
            assert_eq!(server.seen().len(), 2);
            let step = a.state.writer(a.id).unwrap().steps().steps[0].clone();
            assert_eq!(step.title, "Merge #128 into main on GitHub");
            assert!(!step.ok);
        }
    }

    #[test]
    fn a_merge_the_held_list_refuses_sends_nothing() {
        let mut draft = node(9, "ana", "draft", false);
        draft["isDraft"] = json!(true);
        let reply = list_reply(
            vec![node(128, "octo-me", "feature", false), draft],
            json!({ "squashMergeAllowed": false }),
        );
        let server = TestServer::start(vec![reply]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        // Nothing held yet.
        let err = merge_in(&a, 128, MergeMethod::Merge, &oid('a'), OP).unwrap_err();
        assert_eq!(err.kind, ErrorKind::PullChanged);
        listed(&a, PrFilter::All);
        let refused = |number: u32, method: MergeMethod, head: &str| {
            merge_in(&a, number, method, head, OP).unwrap_err()
        };
        assert_eq!(
            refused(5, MergeMethod::Merge, &oid('a')).message,
            "This pull request is not in the list memegit holds. Refresh and look again."
        );
        assert_eq!(
            refused(9, MergeMethod::Merge, &oid('a')).message,
            "This is a draft."
        );
        // B158: one kind for this sentence, before the request as after it.
        let not_allowed = refused(128, MergeMethod::Squash, &oid('a'));
        assert_eq!(
            (not_allowed.kind, not_allowed.message.as_str()),
            (ErrorKind::Io, "GitHub did not allow this merge.")
        );
        let moved = refused(128, MergeMethod::Merge, &oid('b'));
        assert_eq!(
            (moved.kind, moved.message.as_str()),
            (
                ErrorKind::PullChanged,
                "#128 changed on GitHub. Refresh and look again."
            )
        );
        // A look cancelled before the request: nothing sent, no step.
        let err = rt()
            .block_on(merge_sent(
                &a.state,
                a.id,
                128,
                MergeMethod::Merge,
                &oid('a'),
                OP2,
                || a.state.op_cancel(OP2),
            ))
            .0
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(server.seen().len(), 1);
        assert!(a.state.writer(a.id).unwrap().steps().steps.is_empty());
        assert_eq!(a.state.running_ops(), 0);
    }

    static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record(address: &str) -> Result<()> {
        OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn the_list_page_is_built_from_the_remotes_address() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        a.state.use_opener(record);
        open_list(&a.state, a.id).unwrap();
        assert_eq!(*OPENED.lock().unwrap(), ["https://github.com/o/r/pulls"]);
        repos.at(&["remote", "set-url", "origin", "https://example.com/o/r.git"]);
        assert!(open_list(&a.state, a.id).is_err());
        assert_eq!(OPENED.lock().unwrap().len(), 1);
        assert!(server.seen().is_empty());
    }

    fn create_input(target: &str, into_parent: bool) -> PrInput {
        PrInput {
            branch: "feature".into(),
            remote: "origin".into(),
            remote_branch: "feature".into(),
            target: target.into(),
            title: "Fix the radius".into(),
            body: "Why".into(),
            draft: false,
            reviewers: vec![],
            assignees: vec![],
            labels: vec![],
            push: false,
            into_parent,
        }
    }

    fn create_in(a: &App, input: PrInput) -> Result<PrOutcome> {
        let _ = entry(&a.state, a.id);
        rt().block_on(create(&a.state, a.id, input, OP, |_| {}, |_| {}, || {}))
    }

    #[test]
    fn a_fork_proposes_to_its_parent_with_login_and_branch() {
        let fork = list_reply(
            vec![],
            json!({
                "isFork": true,
                "parent": { "name": "app", "owner": { "login": "team" }, "defaultBranchRef": { "name": "trunk" } },
            }),
        );
        let server = TestServer::start(vec![fork, Reply::json(201, r#"{"number":42}"#)]);
        let repos = Repos::new();
        repos.at(&["switch", "-q", "feature"]);
        let a = app(&repos, true, &server.base);
        // No list held: refused, nothing sent.
        let err = create_in(&a, create_input("trunk", true)).unwrap_err();
        assert_eq!(
            err.message,
            "The repository this one was forked from is not known. Refresh the pull requests, then try again."
        );
        let held = listed(&a, PrFilter::All);
        assert_eq!(
            held.parent,
            Some(PullParent {
                owner: "team".into(),
                name: "app".into(),
                base: Some("trunk".into())
            })
        );
        // A target other than the parent's default branch: refused.
        let err = create_in(&a, create_input("main", true)).unwrap_err();
        assert_eq!(
            err.message,
            "The branch or the remote changed. Open the dialog again."
        );
        assert_eq!(server.seen().len(), 1);
        let got = create_in(&a, create_input("trunk", true)).unwrap();
        assert!(matches!(got, PrOutcome::Created { number: 42, .. }));
        let seen = server.seen();
        assert_eq!(
            (seen[1].method.as_str(), seen[1].path.as_str()),
            ("POST", "/repos/team/app/pulls")
        );
        let body: Value = serde_json::from_str(&seen[1].body).unwrap();
        assert_eq!(
            body,
            json!({ "title": "Fix the radius", "body": "Why", "head": "o:feature", "base": "trunk", "draft": false })
        );
        // Its page opens in the parent.
        a.state.use_opener(record_created);
        crate::commands::pulls::open(&a.state, a.id, 42).unwrap();
        assert_eq!(
            *CREATED.lock().unwrap(),
            ["https://github.com/team/app/pull/42"]
        );
    }

    static LISTED_OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record_listed(address: &str) -> Result<()> {
        LISTED_OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn a_listed_pull_request_opens_and_one_in_no_list_is_refused() {
        let server = TestServer::start(vec![usual()]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        a.state.use_opener(record_listed);
        // Before the list is held, nothing is known: refused, nothing opened.
        assert!(open(&a.state, a.id, 131).is_err());
        assert!(LISTED_OPENED.lock().unwrap().is_empty());
        listed(&a, PrFilter::All);
        // 131's head is `nest`, not the current branch: known only to the panel's list.
        open(&a.state, a.id, 131).unwrap();
        assert_eq!(
            *LISTED_OPENED.lock().unwrap(),
            ["https://github.com/o/r/pull/131"]
        );
        let err = open(&a.state, a.id, 999).unwrap_err();
        assert_eq!(
            err.message,
            "This pull request is not one memegit knows for this branch."
        );
        assert_eq!(LISTED_OPENED.lock().unwrap().len(), 1);
        // The list held is for the remote as it was: once it changes, nothing opens.
        repos.at(&[
            "remote",
            "set-url",
            "origin",
            "https://github.com/o/other.git",
        ]);
        assert!(open(&a.state, a.id, 131).is_err());
        assert_eq!(LISTED_OPENED.lock().unwrap().len(), 1);
        assert_eq!(server.seen().len(), 1);
    }

    static CREATED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record_created(address: &str) -> Result<()> {
        CREATED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn the_answer_and_errors_hold_no_token() {
        let server = TestServer::start(vec![usual(), Reply::json(500, TOKEN)]);
        let repos = Repos::new();
        let a = app(&repos, true, &server.base);
        let shown = format!("{:?}", list(&a.state, a.id, PrFilter::All));
        let err = format!("{:?}", list(&a.state, a.id, PrFilter::All));
        for text in [shown, err] {
            assert!(!text.contains(TOKEN), "{text}");
        }
    }
}

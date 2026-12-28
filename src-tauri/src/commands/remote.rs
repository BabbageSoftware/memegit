//! Talking to remotes: clone, fetch, pull and push, cancelling them, and answering the
//! credential prompts Git and SSH raise.
//!
//! Each operation is named by an `op_id` the interface makes (a UUID); its progress
//! arrives as `OpProgress` events with that id, and `op_cancel` stops it, ending it as
//! `Cancelled`. A `RepoChanged` "whatever the outcome" below is sent once the tab is found
//! (and a required `op_id` registered), whether the write then succeeds or fails.
//!
//! Fetch, Fetch all, the fetch after an add, Pull and Push end with `crate::access::settle`:
//! a run that failed against a GitHub remote while an account is connected may carry an
//! access finding on its error (`CoreError::access`, one request to GitHub, after the run,
//! off the main thread); a remote a run reached well loses its access mark. Nothing else
//! of the outcome changes.

use std::path::{Path, PathBuf};

use perseus_core::prompt::PromptRequest;
use perseus_core::watch::ChangeScope;
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_manage::{self, RemoteLook};
use perseus_core::write::remote_ops::{
    self, CloneUrl, ForcedPush, GithubRemote, PullMode, PushTarget, PushTo,
};
use perseus_core::write::{OpOutcome, RepoWriter};
use perseus_core::{CoreError, ErrorKind};
use tauri::{AppHandle, State};

use crate::access::{Ran, settle};
use crate::auto_fetch::ByHand;
use crate::events::{ClonePasswordIgnored, op_progress, repo_changed};
use crate::state::{AppState, RepoId, RepoInfo};

/// A credential prompt's id, from `PromptRequested`. A plain TypeScript `number`:
/// never near 2^32.
#[derive(serde::Deserialize, specta::Type, Clone, Copy, Debug)]
pub struct PromptId(#[specta(type = u32)] pub u64);

/// Answers the credential prompt shown; `null` cancels it, which fails its Git
/// command as `PromptRefused`. Ignored when that prompt is no longer pending.
///
/// Takes no tab id, no write turn and no operation id; changes no repository and sends no
/// `RepoChanged`.
#[tauri::command]
pub fn prompt_answer(state: State<'_, AppState>, prompt_id: PromptId, answer: Option<String>) {
    state.prompt_answer(prompt_id.0, answer);
}

/// The credential prompts waiting for an answer now, oldest first; the first is the one
/// shown. For an interface that starts listening after a prompt was raised. Never holds
/// an answer.
///
/// A read with no tab id, no write turn and no operation id.
#[tauri::command]
pub fn prompt_current(state: State<'_, AppState>) -> Vec<PromptRequest> {
    state.prompts_pending()
}

/// Clones `url` into a new folder inside `dest`, the folder `pick_directory` returned
/// last in this run (any other `dest` is refused as `PathOutsideRepo` before Git runs),
/// and opens it in a tab. The new folder is named from the URL as Git
/// names it (`https://host/team/app.git` → `app`); it must not exist yet or must be
/// empty. On failure or cancellation, nothing this call created is left behind.
///
/// A password in `url` is never used: `ClonePasswordIgnored` is sent before Git runs,
/// and Git asks for the password through the credential prompt instead.
///
/// Checks first, in this order: `dest` against the picked folder, `op_id` (a UUID not
/// already running, as `AppState::op_begin` asks), then `url` through the clone gate
/// (`CloneUrl::parse`); the refusals after those are `clone_target`'s and the core's. No
/// tab id: there is no repository yet, so there is no write turn
/// and no step to undo. Operation `op_id` sends `OpProgress` and can be cancelled with
/// `op_cancel`. Sends no `RepoChanged`: the new tab builds its own graph when it opens.
#[tauri::command]
pub async fn clone(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    dest: String,
    op_id: String,
) -> Result<RepoInfo, CoreError> {
    let event = ClonePasswordIgnored {
        op_id: op_id.clone(),
    };
    let cloned = clone_into(
        &state,
        &url,
        Path::new(&dest),
        &op_id,
        op_progress(&app, &op_id),
        || {
            // Only fails once the window is gone.
            let _ = tauri_specta::Event::emit(&event, &app);
        },
    )
    .await?;
    // Opening reads the new repository: off the async runtime's threads.
    super::repo::off_main(app, move |state| state.open(&cloned)).await
}

/// The body of [`clone`]: checks `parent` is the picked folder, registers `op_id`, clones into the folder named from `url`
/// inside `parent`, and returns the new repository's folder, which [`clone`] opens in a
/// tab. `password_ignored` is called when `url` held a password and the clone got as far
/// as starting Git.
async fn clone_into(
    state: &AppState,
    url: &str,
    parent: &Path,
    op_id: &str,
    on_progress: impl Fn(Progress) + Send + 'static,
    password_ignored: impl FnOnce(),
) -> Result<PathBuf, CoreError> {
    state.check_clone_dest(parent)?;
    let op = state.op_begin(op_id)?;
    let runner = state.runner()?;
    let parsed = CloneUrl::parse(url)?;
    let target = clone_target(&parsed, parent)?;
    let started = |url: &CloneUrl| {
        if url.password_removed() {
            password_ignored();
        }
    };
    let repo = remote_ops::clone_with_start(
        &runner,
        url,
        &target,
        Some(op.id()),
        started,
        on_progress,
        op.cancel_token(),
    )
    .await?;
    Ok(repo.workdir().to_path_buf())
}

/// Fetches every remote of repository `id`: one `git fetch --prune -- NAME` each, in the
/// order `git remote` lists them. One failing does not stop the others; the error names
/// the ones that failed.
///
/// Checks the tab id (`AppState::writer`) and `op_id` (`AppState::op_begin`); the names
/// come from `git remote` inside the write turn, never from the interface. One step, which
/// cannot be undone. Operation `op_id` sends `OpProgress`; `op_cancel` stops the wait for
/// the turn and every run. Sends `RepoChanged` with `Refs` whatever the outcome, and tells
/// auto fetch (`FetchStatusChanged` when the fetch succeeded).
#[tauri::command]
pub async fn fetch_all(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    op_id: String,
) -> Result<(), CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .fetch_all(Some(op.id()), op_progress(&app, &op_id), op.cancel_token())
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    let result = settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Fetch,
        op.cancel_token(),
        result,
    )
    .await;
    crate::auto_fetch::by_hand(&app, id, ByHand::fetch(result.is_ok()));
    result
}

/// `git fetch --prune -- REMOTE` in repository `id`: one remote. The name is untrusted: it
/// must be, byte for byte, one `git remote` lists, or it is refused before Git runs.
///
/// Checks the tab id and `op_id`; inside the write turn, `remote` must be, byte for byte,
/// one of the names `git remote` lists there, and must not start with `-` or be `.`
/// (`listed_remote`). One step, which cannot be undone. Operation `op_id`, with
/// `OpProgress` and Cancel. Sends `RepoChanged` with `Refs` whatever the outcome, and tells
/// auto fetch (`FetchStatusChanged` when the fetch succeeded).
#[tauri::command]
pub async fn fetch_remote(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    remote: String,
    op_id: String,
) -> Result<(), CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .fetch_remote(
            Some(op.id()),
            &remote,
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    let result = settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Fetch,
        op.cancel_token(),
        result,
    )
    .await;
    crate::auto_fetch::by_hand(&app, id, ByHand::fetch(result.is_ok()));
    result
}

/// Fetches remote `remote` of repository `id` straight after it was added, as
/// [`fetch_remote`] does; when that fetch ended well and `remote` is still the repository's
/// only remote, its branches are matched by name (`RepoWriter::match_upstreams`, decided by
/// the core inside its own write turn). The number of branches matched. The name is
/// untrusted, as [`fetch_remote`] says; nothing else comes from the interface. A failed
/// fetch is the error; a match that fails after a fetch that ended well is not (the fetch
/// is done) and comes back as [`AddedFetch::unmatched`], its own sentence.
///
/// Checks the tab id and `op_id`. The fetch is one step that cannot be undone, in its own
/// write turn; the match, when there is one, is a second step, which undo can take back.
/// Operation `op_id`: the fetch sends `OpProgress` with it, and Cancel stops the fetch.
/// Sends `RepoChanged` with `Refs` whatever the outcome, and tells auto fetch whether the
/// fetch ended well (`FetchStatusChanged` when it did).
#[tauri::command]
pub async fn fetch_added_remote(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    remote: String,
    op_id: String,
) -> Result<AddedFetch, CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let (fetched, result) = fetch_then_match(
        &writer,
        Some(op.id()),
        &remote,
        op_progress(&app, &op_id),
        op.cancel_token(),
    )
    .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    let result = settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Fetch,
        op.cancel_token(),
        result,
    )
    .await;
    crate::auto_fetch::by_hand(&app, id, ByHand::fetch(fetched));
    result
}

/// What [`fetch_added_remote`] answers once the fetch ended well.
#[derive(serde::Serialize, specta::Type, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AddedFetch {
    /// The branches matched by name with the remote.
    pub matched: u32,
    /// The match's failure, when it failed: `Fetched NAME, but could not match its branches
    /// by name.`, the failure itself in its detail. Branches matched before it stay matched.
    pub unmatched: Option<CoreError>,
}

/// The body of [`fetch_added_remote`]: whether the fetch ended well, and the outcome.
async fn fetch_then_match(
    writer: &perseus_core::write::RepoWriter,
    op_id: Option<&str>,
    remote: &str,
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &perseus_core::write::CancelToken,
) -> (bool, Result<AddedFetch, CoreError>) {
    if let Err(e) = writer
        .fetch_remote(op_id, remote, on_progress, cancel)
        .await
    {
        return (false, Err(e));
    }
    let done = match writer.match_upstreams(remote).await {
        Ok(matched) => AddedFetch {
            matched,
            unmatched: None,
        },
        Err(e) => AddedFetch {
            matched: 0,
            unmatched: Some(perseus_core::write::branch_ops::match_failed(remote, e)),
        },
    };
    (true, Ok(done))
}

/// Pulls the current branch of repository `id` from its upstream: the upstream's remote
/// fetched, then a merge or rebase onto its branch, as `mode` says (`None`: the saved
/// `pull_mode` setting). Refused before Git runs when the branch has no upstream.
///
/// Checks the tab id and `op_id`; the upstream is read in the write turn, never sent by
/// the interface. One step, which undo can take back. Operation `op_id`, with `OpProgress`
/// and Cancel. Sends `RepoChanged` with `Worktree`, `Index` and `Refs` whatever the outcome,
/// and tells auto fetch (`FetchStatusChanged` when the pull returns without an error, a
/// stop at conflicts included).
#[tauri::command]
pub async fn pull(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    mode: Option<PullMode>,
    op_id: String,
) -> Result<OpOutcome, CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let mode = mode.unwrap_or(state.pull_mode());
    let result = writer
        .pull(
            Some(op.id()),
            mode,
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    repo_changed(
        &app,
        id,
        vec![ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs],
    );
    let result = settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Fetch,
        op.cancel_token(),
        result,
    )
    .await;
    crate::auto_fetch::by_hand(&app, id, ByHand::fetch(result.is_ok()));
    result
}

/// Pulls local branch `branch` of repository `id` from its upstream: the current branch as
/// `pull` does, in `mode` (`None`: the saved `pull_mode` setting); any other by a
/// fast-forward only, as a step that can be undone, with no checkout. The name is
/// untrusted: the core finds `refs/heads/<branch>` before any Git command sees it, and
/// refuses in words otherwise (no such branch, no upstream, checked out in another
/// worktree, diverged, already ahead).
///
/// Checks the tab id and `op_id`; `branch` as above. One step, which undo can take back.
/// Operation `op_id`, with `OpProgress` and Cancel. Sends `RepoChanged` with `Worktree`,
/// `Index` and `Refs` whatever the outcome, and tells auto fetch (`FetchStatusChanged` when
/// the pull returns without an error, a stop at conflicts included).
#[tauri::command]
pub async fn pull_branch(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    branch: String,
    mode: Option<PullMode>,
    op_id: String,
) -> Result<OpOutcome, CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let mode = mode.unwrap_or(state.pull_mode());
    let result = writer
        .pull_branch(
            Some(op.id()),
            &branch,
            mode,
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    repo_changed(
        &app,
        id,
        vec![ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs],
    );
    let result = settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Fetch,
        op.cancel_token(),
        result,
    )
    .await;
    crate::auto_fetch::by_hand(&app, id, ByHand::fetch(result.is_ok()));
    result
}

/// Pushes `branch` of repository `id` (`None`: the current branch). The name is untrusted:
/// the core finds `refs/heads/<branch>` before any Git command sees it.
/// `to`: where it goes, as the push dialog answered (a listed remote and a branch name
/// there, and whether to set it as the upstream); `None`: the branch's upstream, refused
/// before Git runs when it has none. `forced`: force the push with `--force-with-lease`,
/// replacing the remote branch only if it is still at the lease, the `tracking_oid` of
/// `push_target` the person saw, and only to the remote and branch of that `push_target`,
/// from its `source` at its `source_oid` (refused when the push would now go elsewhere or
/// send something else); the interface confirms first. `PushRejected` when a push that is
/// not forced is refused because the remote branch has commits this one does not. The
/// answer: a notice when the push went through but what followed it did not (`Pushed
/// BRANCH to REMOTE, but could not make it the upstream.`), else `None`.
///
/// Checks the tab id and `op_id`. Among the refusals `RepoWriter::push` lists, inside the
/// write turn: `to.remote` must be, byte for byte, one of the names `git remote` lists
/// there. One step, which cannot be undone. Operation
/// `op_id`, with `OpProgress` and Cancel. Then `after_push`: `RepoChanged` with `Refs`
/// whatever the outcome.
#[tauri::command]
pub async fn push_branch(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    branch: Option<String>,
    to: Option<PushTo>,
    forced: Option<ForcedPush>,
    op_id: String,
) -> Result<Option<CoreError>, CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .push(
            Some(op.id()),
            branch.as_deref(),
            to.as_ref(),
            forced.as_ref(),
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    after_push(&app, id, result.is_ok());
    settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Push,
        op.cancel_token(),
        result,
    )
    .await
}

/// What follows a push of repository `id`, whether it succeeded (`ok`) or not, for
/// [`push_branch`], [`delete_remote_branch`] and the push of one tag
/// (`commands::flow::push_tag`): the interface is told its references may have changed,
/// and auto fetch's interval restarts.
pub(crate) fn after_push(app: &AppHandle, id: RepoId, ok: bool) {
    repo_changed(app, id, vec![ChangeScope::Refs]);
    // A push fetches nothing, but restarts the interval as the design asks; one that
    // reached the remote ends a failure streak.
    crate::auto_fetch::by_hand(app, id, ByHand::push(ok));
}

/// Where a push of `branch` of repository `id` (`None`: the current branch) would go, to
/// `to` as [`push_branch`] takes it, and where its remote branch was at the last fetch:
/// what a force push confirmation shows and leases on.
///
/// A read: checks the tab id, takes no write turn and no operation id (it cannot be
/// cancelled), runs no Git process, and sends no `RepoChanged`. `to.remote` is compared with
/// the remotes the configuration lists, read in-process.
#[tauri::command]
pub async fn push_target(
    state: State<'_, AppState>,
    id: RepoId,
    branch: Option<String>,
    to: Option<PushTo>,
) -> Result<PushTarget, CoreError> {
    let writer = state.writer(id)?;
    writer
        .push_target(
            branch.as_deref(),
            to.as_ref(),
            &perseus_core::write::CancelToken::new(),
        )
        .await
}

/// Makes branch `name` on remote `remote` the upstream of local branch `branch` of
/// repository `id`, as a step that can be undone. Every name is untrusted: refused before
/// anything is written unless `branch` is a local branch, `remote` is, byte for byte, one
/// `git remote` lists, and `name` is a branch name.
///
/// Checks the tab id; the remote list is the one `git remote` gives inside the write turn.
/// An operation, which can be cancelled, only when `op_id` is given
/// (`AppState::run_as_op`, which checks it): a cancel stops the wait for the write turn,
/// `git remote` and the name check (`git check-ref-format --branch`), and a cancel before
/// the write writes nothing. Once the write starts it finishes, whether it is `git branch
/// --set-upstream-to` or the two `git config` writes used when the remote branch is not
/// fetched here: either way Git writes the two settings one after the other, and a cancel
/// never leaves one without the other. Sends `RepoChanged` with `Refs` whatever the
/// outcome.
#[tauri::command]
pub async fn set_upstream(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    branch: String,
    remote: String,
    name: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result =
        set_upstream_write(&state, &writer, &branch, &remote, &name, op_id.as_deref()).await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// The write of [`set_upstream`] in `writer`: `RepoWriter::set_upstream`, run as operation
/// `op_id` when there is one (`AppState::run_as_op`).
pub(crate) async fn set_upstream_write(
    state: &AppState,
    writer: &RepoWriter,
    branch: &str,
    remote: &str,
    name: &str,
    op_id: Option<&str>,
) -> Result<(), CoreError> {
    state
        .run_as_op(op_id, writer.set_upstream(branch, remote, name))
        .await
}

/// Removes the upstream of local branch `branch` of repository `id`, as a step that can be
/// undone. Refused when it has none.
///
/// Checks the tab id. Among the refusals `RepoWriter::unset_upstream` lists, inside the
/// write turn: `branch` must be a local branch (not a symbolic reference, not starting
/// with `-`). An operation, which can be cancelled, only when `op_id` is given
/// (`AppState::run_as_op`, which checks it): a cancel stops the wait for the write turn
/// (no Git runs before the write; the checks are reads), and a cancel before the write
/// removes nothing. Once `git branch --unset-upstream` starts it finishes: Git removes the
/// two settings one after the other, and a cancel never leaves one without the other.
/// Sends `RepoChanged` with `Refs` whatever the outcome.
#[tauri::command]
pub async fn unset_upstream(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    branch: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = unset_upstream_write(&state, &writer, &branch, op_id.as_deref()).await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// The write of [`unset_upstream`] in `writer`: `RepoWriter::unset_upstream`, run as
/// operation `op_id` when there is one (`AppState::run_as_op`).
pub(crate) async fn unset_upstream_write(
    state: &AppState,
    writer: &RepoWriter,
    branch: &str,
    op_id: Option<&str>,
) -> Result<(), CoreError> {
    state.run_as_op(op_id, writer.unset_upstream(branch)).await
}

/// Deletes branch `name` on remote `remote` of repository `id`, with a lease on
/// `seen_oid`, the commit the interface showed for `REMOTE/NAME`: refused as stale when this
/// repository's copy is no longer there, and by Git when the remote's branch moved. Refused
/// for `HEAD` and for a remote or name that is not, byte for byte, listed. Cannot be undone.
/// A network push like [`push_branch`]: operation `op_id`, with progress and Cancel.
///
/// Checks the tab id and `op_id`. Among the refusals `RepoWriter::delete_remote_branch`
/// lists, inside the write turn: `remote` must be, byte for byte, one of the names `git
/// remote` lists there. One step, which cannot be undone. Then `after_push`: `RepoChanged` with
/// `Refs` whatever the outcome.
#[tauri::command]
pub async fn delete_remote_branch(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    remote: String,
    name: String,
    seen_oid: String,
    op_id: String,
) -> Result<(), CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .delete_remote_branch(
            Some(op.id()),
            &remote,
            &name,
            &seen_oid,
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    after_push(&app, id, result.is_ok());
    settle(
        &app,
        &state,
        id,
        &writer,
        op.id(),
        Ran::Push,
        op.cancel_token(),
        result,
    )
    .await
}

/// Switches repository `id` to the local branch for remote branch `name` (`origin/x`):
/// local `x`, made tracking it when there is none. A local branch literally named `name` is
/// never taken for it.
///
/// Checks the tab id. Inside the write turn, before Git switches, it refuses, among them:
/// `name` empty or starting with `-`; a name `git check-ref-format --branch` refuses or
/// rewrites; no `refs/remotes/<name>`, or one that cannot be read; a name that only names
/// the remote's `HEAD`; a local name that is not a valid new branch name (`HEAD`, a name
/// starting with `refs/`, or one the same name checks refuse); a local branch of that name
/// that cannot be read; and that local branch checked out in another worktree. One step,
/// which undo can take back. Runs as an operation, and can be cancelled, only when `op_id`
/// is given (`AppState::run_as_op`, which checks it). Sends `RepoChanged` with `Worktree`,
/// `Index` and `Refs` whatever the outcome.
#[tauri::command]
pub async fn remote_branch_switch(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.remote_branch_switch(&name))
        .await;
    repo_changed(&app, id, crate::commands::history::ALL.to_vec());
    result
}

/// Adds remote `name` to repository `id` with the GitHub address `url`, as a step that
/// can be undone; nothing is fetched. A refused address or name runs no `git remote add`.
///
/// Checks the tab id. `url` must be one of the accepted `github.com` forms
/// (`GithubRemote::parse`, run before the turn; its refusal is returned inside the turn,
/// before any Git command). Inside the write turn, `name` must be inside the remote-name
/// rule, make a `refs/remotes/<name>/HEAD` that `git check-ref-format` accepts, and not be a
/// configured remote's name in any letter case. One step, which undo can take back. An operation,
/// which can be cancelled, only when `op_id` is given. Sends `RepoChanged` with `Refs`
/// whatever the outcome.
#[tauri::command]
pub async fn remote_add(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    url: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.remote_add(&name, &url))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Makes remote `name` the active remote of repository `id` (the one a first push and pull
/// requests default to), as a step that can be undone. A name that is not a configured remote is
/// refused before anything is written.
///
/// Checks the tab id; inside the write turn, `name` must be, byte for byte, one of the
/// names `git remote` lists, and must not start with `-` or be `.`. One step, which undo can
/// take back. An operation, which can be cancelled, only when `op_id` is given. Sends
/// `RepoChanged` with `Refs` whatever the outcome.
#[tauri::command]
pub async fn remote_set_active(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.remote_set_active(&name))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Renames remote `old` of repository `id` to `new`, as a step that can be undone: its
/// branches, the upstreams naming it and the active remote follow.
///
/// Checks the tab id. Among the refusals `RepoWriter::remote_rename` lists, inside the
/// write turn: `old` must be, byte for byte, one of the names `git remote` lists, must not
/// start with `-`, and must be set up in the repository's own configuration file and
/// nowhere else; `new` must pass the rule `remote_add` applies. An operation, which can be
/// cancelled, only when `op_id` is given. Sends `RepoChanged` with `Refs` whatever the
/// outcome.
#[tauri::command]
pub async fn remote_rename(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    old: String,
    new: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.remote_rename(&old, &new))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    if result.is_ok() {
        // The remote now names another repository, or none: its access mark goes.
        crate::access::forget_remote(&app, &state, id, &old);
    }
    result
}

/// Points remote `name` of repository `id` at the GitHub address `url`, as a step that
/// can be undone; nothing is fetched and a separate push address is left as it is.
///
/// Checks the tab id. Among the refusals `RepoWriter::remote_set_address` lists: `url` must
/// be one of the accepted `github.com` forms (`GithubRemote::parse`, run before the turn;
/// its refusal is returned inside the turn, before any Git command), and, inside the write
/// turn, `name` must be, byte for byte, one of the names `git remote` lists, must not start
/// with `-`, and must be set up in the repository's own configuration file and nowhere
/// else. An operation, which can be cancelled, only when `op_id` is given.
/// Sends `RepoChanged` with `Refs` whatever the outcome.
#[tauri::command]
pub async fn remote_set_address(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    url: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.remote_set_address(&name, &url))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    if result.is_ok() {
        // The remote now names another repository, or none: its access mark goes.
        crate::access::forget_remote(&app, &state, id, &name);
    }
    result
}

/// What removing remote `name` of repository `id` takes away, looked at now. Takes no
/// write turn and runs no Git process.
///
/// Checks the tab id (`AppState::repo`) and nothing else: `name` is not checked against the
/// configured remotes. No operation id, and no `RepoChanged`.
#[tauri::command]
pub async fn remote_look(
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
) -> Result<RemoteLook, CoreError> {
    let repo = state.repo(id)?;
    tauri::async_runtime::spawn_blocking(move || remote_manage::look(&repo, &name))
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "A repository read stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

/// Removes remote `name` of repository `id`, as a step that can be undone; refused when
/// the remote changed since `confirmed` was looked at.
///
/// Checks the tab id. Among the refusals `RepoWriter::remote_remove` lists, inside the
/// write turn: `name` must be, byte for byte, one of the names `git remote` lists, must not
/// start with `-`, and must be set up in the repository's own configuration file and
/// nowhere else; the look is taken again there and must equal `confirmed`. An operation,
/// which can be cancelled, only when `op_id` is given. Sends `RepoChanged` with `Refs`
/// whatever the outcome.
#[tauri::command]
pub async fn remote_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    confirmed: RemoteLook,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.remote_remove(&name, &confirmed))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    if result.is_ok() {
        // The remote now names another repository, or none: its access mark goes.
        crate::access::forget_remote(&app, &state, id, &name);
    }
    result
}

/// A GitHub repository an address names.
#[derive(serde::Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct GithubRepo {
    /// The owner (a user or an organisation), as the address writes it.
    pub owner: String,
    /// The repository's name, as the address writes it, without `.git`.
    pub repo: String,
}

/// Whether `url` can be added as a remote (the rule `remote_add` applies): the owner and
/// repository it names, or the refusal. Reads and runs nothing.
///
/// Takes no tab id, no write turn and no operation id.
#[tauri::command]
pub fn github_remote_check(url: String) -> Result<GithubRepo, CoreError> {
    let remote = GithubRemote::parse(&url)?;
    Ok(GithubRepo {
        owner: remote.owner,
        repo: remote.repo,
    })
}

/// Cancels running operation `op_id` (a clone, fetch, pull or push, or any write given
/// an `op_id`), which then fails as `Cancelled`. Does nothing when no such operation is
/// running.
///
/// `op_id` is compared in lower case with the running operations; it is not checked
/// otherwise. Takes no tab id and no write turn.
#[tauri::command]
pub fn op_cancel(state: State<'_, AppState>, op_id: String) {
    state.op_cancel(&op_id);
}

/// Asks for the folder to clone into with the native dialog. `None` when cancelled.
/// The folder returned is the only one `clone` accepts until the next pick.
///
/// Takes no tab id, no write turn and no operation id; changes no repository.
#[tauri::command]
pub async fn pick_directory(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>, CoreError> {
    let Some(path) = super::repo::pick_folder(app, "Choose Where to Clone").await? else {
        return Ok(None);
    };
    let text = path.to_str().map(str::to_owned).ok_or_else(|| {
        CoreError::new(
            ErrorKind::Io,
            "The chosen folder's path cannot be used: it is not valid UTF-8.",
        )
    })?;
    state.clone_dest_picked(path);
    Ok(Some(text))
}

/// The folder a clone of `url` goes into: `parent` (a full path to an existing folder)
/// joined with the name [`CloneUrl::folder_name`] gives.
fn clone_target(url: &CloneUrl, parent: &Path) -> Result<PathBuf, CoreError> {
    let name = url.folder_name()?;
    if !parent.is_absolute() || !parent.is_dir() {
        return Err(CoreError::new(
            ErrorKind::Io,
            format!("The folder {} does not exist.", parent.display()),
        ));
    }
    Ok(parent.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(url: &str, parent: &Path) -> Result<PathBuf, CoreError> {
        clone_target(&CloneUrl::parse(url)?, parent)
    }

    #[test]
    fn clone_target_joins_the_name_from_the_url_to_the_chosen_folder() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        assert_eq!(
            target("https://example.com/team/app.git", &parent).unwrap(),
            parent.join("app")
        );
        assert!(target("https://example.com/team/..", &parent).is_err());
        assert!(target("--upload-pack=x", &parent).is_err());
        assert!(target("https://example.com/app", Path::new("relative")).is_err());
        assert!(target("https://example.com/app", &parent.join("missing")).is_err());
    }

    /// A missing folder is named as it is, and crosses to the interface as one line: a line
    /// feed or U+202E in its name is escaped.
    #[test]
    fn a_missing_clone_folder_is_named_in_one_line() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().join("a\nb\u{202E}c");
        let e = target("https://example.com/team/app.git", &parent).unwrap_err();
        let name = perseus_core::one_line(parent.to_str().unwrap());
        assert!(name.ends_with(r"/a\nb\u{202e}c"), "{name}");
        let crossed = serde_json::to_value(&e).unwrap();
        assert_eq!(
            crossed["message"],
            format!("The folder {name} does not exist.")
        );
    }

    /// A local server on 127.0.0.1 that accepts connections and never answers.
    fn silent_server() -> u16 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming().flatten() {
                held.push(stream);
            }
        });
        port
    }

    /// A clone goes only into the folder the picker returned last in this run: any other
    /// folder, or any folder before one was picked, is refused before Git runs.
    #[test]
    fn a_clone_into_a_folder_not_picked_in_this_run_is_refused() {
        const OP: &str = "7e1d2c3b-4a59-4687-9a0b-c1d2e3f40516";
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let other = base.join("other");
        std::fs::create_dir(&other).unwrap();
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let env = crate::test_git::git_env(&base, Path::new("/dev/null"));
        state.start_writes(perseus_core::write::EnvSource::fixed(env), |_| {});
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let url = "https://example.invalid/team/app.git";
        let attempt = |parent: &Path| {
            rt.block_on(clone_into(&state, url, parent, OP, |_| {}, || {}))
                .unwrap_err()
        };

        let err = attempt(&base);
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{err:?}");
        assert!(err.message.contains("Choose the folder"), "{}", err.message);

        state.clone_dest_picked(other.clone());
        let err = attempt(&base);
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{err:?}");
        assert!(!base.join("app").exists());
        assert_eq!(state.running_ops(), 0);

        // The picked folder passes the check (and fails later, at the unreachable host).
        let err = attempt(&other);
        assert_ne!(err.kind, ErrorKind::PathOutsideRepo, "{err:?}");
    }

    /// A clone refused before Git runs (its folder is not empty) does not report the
    /// password in its address as ignored.
    #[test]
    fn a_clone_refused_before_git_runs_does_not_report_the_password() {
        const OP: &str = "5d0e9a41-7c2b-4f3e-9a8d-1b2c3d4e5f60";
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        std::fs::create_dir(base.join("app")).unwrap();
        std::fs::write(base.join("app/keep.txt"), "mine\n").unwrap();
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let env = crate::test_git::git_env(&base, Path::new("/dev/null"));
        state.start_writes(perseus_core::write::EnvSource::fixed(env), |_| {});
        state.clone_dest_picked(base.clone());

        let url = "https://alice:hunter2@example.invalid/team/app.git";
        let ignored = std::cell::Cell::new(false);
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(clone_into(
                &state,
                url,
                &base,
                OP,
                |_| {},
                || ignored.set(true),
            ));
        assert_eq!(result.unwrap_err().kind, ErrorKind::GitFailed);
        assert!(!ignored.get(), "no clone started, so nothing is reported");
        assert_eq!(std::fs::read(base.join("app/keep.txt")).unwrap(), b"mine\n");
        assert_eq!(state.running_ops(), 0);
    }

    /// A cancelled clone through the command's body: `Cancelled`, no folder left, the
    /// registry entry gone; a password in the address is reported, not used.
    #[test]
    fn cancelled_clone_frees_its_op_id_and_leaves_no_folder() {
        const OP: &str = "0b7c4f2e-1d3a-4c5b-8e9f-a0b1c2d3e4f5";
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let global = base.join("gitconfig");
        std::fs::write(&global, "").unwrap();
        // The clone below talks to a local HTTP listener: `http` too, never `https`.
        let env =
            crate::test_git::git_env_with(&base, &global, &[("GIT_ALLOW_PROTOCOL", "file:http")]);
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        state.start_writes(perseus_core::write::EnvSource::fixed(env), |_| {});
        state.clone_dest_picked(base.clone());

        let url = format!(
            "http://alice:hunter2@127.0.0.1:{}/team/app.git",
            silent_server()
        );
        let dest = base.join("app");
        let ignored = std::cell::Cell::new(false);
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let clone = clone_into(&state, &url, &base, OP, |_| {}, || ignored.set(true));
                let cancel = async {
                    for _ in 0..400 {
                        if dest.join(".git").exists() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    }
                    assert_eq!(state.running_ops(), 1);
                    state.op_cancel(OP);
                };
                tokio::join!(clone, cancel).0
            });
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        assert!(ignored.get(), "the removed password is reported");
        assert!(!dest.exists());
        assert_eq!(state.running_ops(), 0);
        assert!(
            state
                .oplog_list()
                .iter()
                .all(|e| !e.command.contains("hunter2") && !e.output.contains("hunter2"))
        );
    }

    /// `git args` in `dir`, isolated from the person's settings; its trimmed output.
    fn git_in(
        dir: &Path,
        env: &std::collections::HashMap<String, String>,
        args: &[&str],
    ) -> String {
        let out = crate::test_git::git_with(dir, env)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// The fetch after an add, then the match: a branch is matched once the fetch brought
    /// the remote's branch; with a second remote, or after a failed fetch, nothing is.
    #[test]
    fn a_fetch_after_an_add_matches_the_first_remotes_branches_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let global = base.join("gitconfig");
        std::fs::write(&global, "[user]\n\tname = T\n\temail = t@example.com\n").unwrap();
        let env = crate::test_git::git_env(&base, &global);
        let origin = base.join("origin.git");
        let work = base.join("work");
        let other = base.join("other");
        for d in [&origin, &work, &other] {
            std::fs::create_dir(d).unwrap();
        }
        git_in(&origin, &env, &["init", "-q", "--bare", "-b", "main"]);
        git_in(&work, &env, &["init", "-q", "-b", "main"]);
        std::fs::write(work.join("a.txt"), "a\n").unwrap();
        git_in(&work, &env, &["add", "a.txt"]);
        git_in(&work, &env, &["commit", "-q", "-m", "base"]);
        git_in(&work, &env, &["branch", "-q", "feat"]);
        git_in(
            &work,
            &env,
            &["push", "-q", origin.to_str().unwrap(), "main", "feat"],
        );
        let url = format!("file://{}", origin.display());
        git_in(&work, &env, &["remote", "add", "origin", &url]);

        let state = AppState::without_settings(perseus_core::platform::locate_git());
        state.start_writes(perseus_core::write::EnvSource::fixed(env.clone()), |_| {});
        let id = state.open(&work).unwrap().id;
        let writer = state.writer(id).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |remote: &str| {
            rt.block_on(fetch_then_match(
                &writer,
                None,
                remote,
                |_| {},
                &perseus_core::write::CancelToken::new(),
            ))
        };
        let upstream = |b: &str| {
            git_in(
                &work,
                &env,
                &["config", "--get-regexp", &format!("^branch\\.{b}\\.")],
            )
        };

        // Not listed: refused before Git runs, nothing fetched, nothing matched.
        let (fetched, result) = run("nope");
        assert!(!fetched);
        assert_eq!(result.unwrap_err().kind, ErrorKind::GitFailed);

        let (fetched, result) = run("origin");
        assert!(fetched);
        let done = result.unwrap();
        assert_eq!(done.matched, 2);
        assert!(done.unmatched.is_none(), "{done:?}");
        assert_eq!(
            upstream("main"),
            "branch.main.remote origin\nbranch.main.merge refs/heads/main"
        );
        assert_eq!(
            upstream("feat"),
            "branch.feat.remote origin\nbranch.feat.merge refs/heads/feat"
        );

        // A second remote: the fetch runs, nothing is matched.
        git_in(&work, &env, &["branch", "-q", "--unset-upstream", "feat"]);
        git_in(&other, &env, &["init", "-q", "--bare", "-b", "main"]);
        let other_url = format!("file://{}", other.display());
        git_in(&work, &env, &["remote", "add", "other", &other_url]);
        let (fetched, result) = run("origin");
        assert!(fetched);
        let done = result.unwrap();
        assert_eq!(done.matched, 0);
        assert!(done.unmatched.is_none(), "{done:?}");
        assert!(
            !crate::test_git::git_with(&work, &env)
                .args(["config", "--get", "branch.feat.remote"])
                .status()
                .unwrap()
                .success()
        );

        // A match that fails after a fetch that ended well: the fetch is done, and the
        // match's failure is its own sentence, Git's words in its detail.
        git_in(&work, &env, &["remote", "remove", "other"]);
        let lock = work.join(".git/config.lock");
        std::fs::write(&lock, "").unwrap();
        let (fetched, result) = run("origin");
        std::fs::remove_file(&lock).unwrap();
        assert!(fetched);
        let done = result.unwrap();
        assert_eq!(done.matched, 0);
        let failed = done.unmatched.expect("the match's failure");
        assert_eq!(failed.kind, ErrorKind::GitFailed);
        assert_eq!(
            failed.message,
            "Fetched origin, but could not match its branches by name."
        );
        assert!(
            failed.detail.as_deref().is_some_and(|d| d.contains("lock")),
            "{failed:?}"
        );
    }

    #[test]
    fn github_remote_check_answers_owner_and_repository_or_the_refusal() {
        assert_eq!(
            github_remote_check("git@github.com:octo/app.git".into()).unwrap(),
            GithubRepo {
                owner: "octo".into(),
                repo: "app".into()
            }
        );
        let err = github_remote_check("https://ghp_abc@github.com/o/r".into()).unwrap_err();
        assert!(err.message.starts_with("This address cannot be added: "));
        assert!(!err.message.contains("ghp_abc"));
    }
}

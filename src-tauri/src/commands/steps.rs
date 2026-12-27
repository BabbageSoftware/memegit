//! The timeline of steps and undo. Each repository's steps live in its write queue; the
//! interface reads them with `steps_list` whenever `StepsChanged` says they changed.
//!
//! `undo_plan` and `undo_cover` change nothing. `undo_run` is a write like any other:
//! with an `op_id` it can be cancelled, and it reports every view as changed when it
//! returns, whether it succeeded or not, unless `state.writer` refuses first (the tab is
//! no longer open, or no usable Git was found, say): then nothing is reported.
//! `undo_drop` takes an `op_id` too; it runs no Git command, so a cancel stops it only
//! while it waits for the write turn.

use memegit_core::steps::{Cover, CoverRequest, StepList, UndoDone, UndoPlan};
use memegit_core::watch::ChangeScope;
use memegit_core::write::RepoWriter;
use memegit_core::{CoreError, ErrorKind};
use tauri::{AppHandle, State};

use crate::events::repo_changed;
use crate::state::{AppState, RepoId};

/// Everything: an undo can move HEAD, the index and files.
const ALL: &[ChangeScope] = &[ChangeScope::Worktree, ChangeScope::Index, ChangeScope::Refs];

/// Repository `id`'s steps, newest first, and what Cmd+Z means there. Changes nothing in
/// the repository; it may first close the steps of an operation that ended outside the
/// app, which sends `StepsChanged`.
#[tauri::command]
pub async fn steps_list(state: State<'_, AppState>, id: RepoId) -> Result<StepList, CoreError> {
    let writer = state.writer(id)?;
    // The target's planner runs to name its first command: off the async workers.
    tauri::async_runtime::spawn_blocking(move || writer.steps())
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Reading the steps stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })
}

/// What undoing the step Cmd+Z means would do, every check run; or why it cannot be done.
#[tauri::command]
pub async fn undo_plan(state: State<'_, AppState>, id: RepoId) -> Result<UndoPlan, CoreError> {
    state.writer(id)?.undo_plan().await
}

/// Undoes step `step` (or finishes its undo), which must still be what Cmd+Z means; the
/// checks run again first, and a refusal changes nothing. The undo of a rename gives the
/// branch its place on the priority list back under its old name. Takes the write turn; an
/// undo that runs is filed as a step of kind `Undo`, which cannot itself be undone.
/// Reports the working tree, the index and the references as changed whatever the
/// outcome.
#[tauri::command]
pub async fn undo_run(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    step: u32,
    op_id: Option<String>,
) -> Result<UndoDone, CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.undo_run(step))
        .await;
    if let Ok(UndoDone {
        renamed_branch: Some(renamed),
        ..
    }) = &result
    {
        // Before `repo_changed`, so this tab's graph is rebuilt with the list as renamed.
        super::priority::follow_rename(&app, &state, id, &renamed.from, &renamed.to);
    }
    repo_changed(&app, id, ALL.to_vec());
    result
}

/// Drops step `step`, a partly undone step whose finish cannot be checked, from what undo
/// can do: it can then no longer be undone. `gives_up` and `gives_up_staging` are what
/// the confirmation named; the core refuses when the drop would give up more. The paths in
/// `gives_up` are only compared, never acted on. The step's saved copies in the app's
/// step store are deleted; the repository's files, index and references do not change, so
/// no `RepoChanged` is sent. The timeline change arrives as `StepsChanged`. An operation
/// only when `op_id` is given (`AppState::run_as_op`, which checks it); the drop runs no Git
/// command, so a cancel stops it only while it waits for the write turn: once it has the
/// turn it ends as it would have.
#[tauri::command]
pub async fn undo_drop(
    state: State<'_, AppState>,
    id: RepoId,
    step: u32,
    gives_up: Vec<String>,
    gives_up_staging: bool,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    undo_drop_write(
        &state,
        &writer,
        step,
        &gives_up,
        gives_up_staging,
        op_id.as_deref(),
    )
    .await
}

/// The write of [`undo_drop`] in `writer`: `RepoWriter::undo_drop`, run as operation
/// `op_id` when there is one (`AppState::run_as_op`).
pub(crate) async fn undo_drop_write(
    state: &AppState,
    writer: &RepoWriter,
    step: u32,
    gives_up: &[String],
    gives_up_staging: bool,
    op_id: Option<&str>,
) -> Result<(), CoreError> {
    state
        .run_as_op(op_id, writer.undo_drop(step, gives_up, gives_up_staging))
        .await
}

/// Whether the write a confirmation asks about (a discard, a hard reset, a change of
/// references) will be undoable. A yes is kept as a promise for that write.
#[tauri::command]
pub async fn undo_cover(
    state: State<'_, AppState>,
    id: RepoId,
    request: CoverRequest,
) -> Result<Cover, CoreError> {
    state.writer(id)?.undo_cover(request).await
}

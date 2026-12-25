//! Auto fetch: whether the window is visible (the timer pauses while it is not), and a
//! repository's fetch status. The timer itself runs in the app (see `auto_fetch`); the
//! interval is a setting (`settings_set_auto_fetch_seconds`).

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use crate::auto_fetch::{AutoFetch, FetchStatus, epoch_ms_of, fetch_head_modified};
use crate::state::{AppState, RepoId};

/// The window was shown (`true`) or hidden or minimised (`false`): background fetches
/// pause while it is hidden, and one that fell due meanwhile runs once it is shown.
#[tauri::command]
pub fn window_visible(timer: State<'_, Arc<AutoFetch>>, visible: bool) {
    timer.set_visible(visible);
}

/// Whether repository `id`'s background fetches are failing, and when it was last
/// fetched (before any fetch of this run: `FETCH_HEAD`'s modification time, the same
/// time the timer measures from); changes arrive as `FetchStatusChanged`. Never fails: a
/// tab that is not open gets what the timer holds for it, by default not failing and
/// never fetched.
// Async, so it waits for the session lock and the file system off the main (interface)
// thread.
#[tauri::command]
pub async fn fetch_status(app: AppHandle, id: RepoId) -> FetchStatus {
    fetch_status_in(&app.state::<Arc<AutoFetch>>(), &app.state::<AppState>(), id)
}

/// The timer's status for tab `id`, with `FETCH_HEAD`'s time filled in while this run has
/// no fetch time of its own for the tab.
fn fetch_status_in(timer: &AutoFetch, state: &AppState, id: RepoId) -> FetchStatus {
    let mut status = timer.status(id);
    if status.last_fetched_ms.is_none() {
        status.last_fetched_ms = state
            .repo(id)
            .ok()
            .and_then(|repo| fetch_head_modified(repo.git_dir()))
            .and_then(epoch_ms_of);
    }
    status
}

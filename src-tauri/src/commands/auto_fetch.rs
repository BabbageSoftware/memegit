//! Auto fetch: whether the window is visible (the timer pauses while it is not), and a
//! repository's fetch status. The timer itself runs in the app (see `auto_fetch`); the
//! interval is a setting (`settings_set_auto_fetch_seconds`).

use std::sync::Arc;

use tauri::State;

use crate::auto_fetch::{AutoFetch, FetchStatus};
use crate::state::RepoId;

/// The window was shown (`true`) or hidden or minimised (`false`): background fetches
/// pause while it is hidden, and one that fell due meanwhile runs once it is shown.
#[tauri::command]
pub fn window_visible(timer: State<'_, Arc<AutoFetch>>, visible: bool) {
    timer.set_visible(visible);
}

/// Whether repository `id`'s background fetches are failing, and when it was last
/// fetched; changes arrive as `FetchStatusChanged`.
#[tauri::command]
pub fn fetch_status(timer: State<'_, Arc<AutoFetch>>, id: RepoId) -> FetchStatus {
    timer.status(id)
}

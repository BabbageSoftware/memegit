//! The GitHub section of the settings: the sign-in by GitHub's device flow, and the app's
//! own SSH key added to the account.
//!
//! The connect runs in Rust, in a thread of its own; the interface polls
//! [`github_connect_status`] (once a second while the dialog is open) and never gets the
//! token or the device code: only the user code, connected or not, the login name and the
//! key's fingerprint.

use memegit_core::CoreError;
use memegit_core::github::{ConnectStatus, GithubStatus};
use tauri::{AppHandle, State};

use super::repo::off_main;
use crate::state::AppState;

/// What the GitHub section shows. The first call reads the Keychain.
#[tauri::command]
pub async fn github_status(app: AppHandle) -> Result<GithubStatus, CoreError> {
    off_main(app, |state| Ok(state.github().status())).await
}

/// Starts connecting; [`github_connect_status`] follows it. Returns the connect's id, for
/// [`github_connect_cancel`]. A connect still running is cancelled first, so two never
/// poll GitHub at once. Refused when sign-in is not set up in this build.
///
/// Synchronous on purpose: starts and cancels then run in the order the interface sent
/// them (a dialog mounted twice in development sends start, start, cancel of the first).
/// It reads no Keychain and makes no request; the connect runs in a thread of its own.
#[tauri::command]
pub fn github_connect_start(state: State<'_, AppState>) -> Result<u32, CoreError> {
    state.github().connect_start()
}

/// The running connect (asking for a code, or waiting with the code to enter), or how
/// the last one ended. Reads memory only; never waits for the Keychain.
#[tauri::command]
pub fn github_connect_status(state: State<'_, AppState>) -> ConnectStatus {
    state.github().connect_status()
}

/// Stops connect `connect` if it is still the current one; nothing it got is kept. A
/// newer connect is not touched.
#[tauri::command]
pub fn github_connect_cancel(state: State<'_, AppState>, connect: u32) {
    state.github().connect_cancel(Some(connect));
}

/// Opens `https://github.com/login/device` in the default browser; no other address.
#[tauri::command]
pub async fn github_open_device_page(app: AppHandle) -> Result<(), CoreError> {
    off_main(app, |_| memegit_core::platform::github::open_device_page()).await
}

/// Makes the app's SSH key and adds it to the account; on failure no key is left.
#[tauri::command]
pub async fn github_generate_key(app: AppHandle) -> Result<GithubStatus, CoreError> {
    off_main(app, |state| state.github().generate_key()).await
}

/// Deletes the app's SSH key from this Mac; it stays listed on GitHub.
#[tauri::command]
pub async fn github_remove_key(app: AppHandle) -> Result<GithubStatus, CoreError> {
    off_main(app, |state| {
        let github = state.github();
        github.remove_key()?;
        Ok(github.status())
    })
    .await
}

/// Forgets the sign-in; the key, if any, stays and keeps working.
#[tauri::command]
pub async fn github_disconnect(app: AppHandle) -> Result<GithubStatus, CoreError> {
    off_main(app, |state| {
        let github = state.github();
        github.disconnect()?;
        Ok(github.status())
    })
    .await
}

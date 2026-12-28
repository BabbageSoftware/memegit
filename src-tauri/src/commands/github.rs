//! The GitHub section of the settings: the sign-in by GitHub's device flow, and the app's
//! own SSH key added to the account.
//!
//! The connect runs in Rust, in a thread of its own; the interface polls
//! [`github_connect_status`] (once a second while the dialog is open) and never gets the
//! token or the device code. Besides ids and errors, what it gets is what the core's
//! `GithubStatus`, `ConnectStatus`, `ConnectShown` and `RepoPage` hold, among it the user code,
//! whether a sign-in is held, the login name and the key's fingerprint; those types, in
//! `perseus_core::github`, are where that rule is kept. The one thing these commands put on the
//! clipboard is the short user code (`github_connect_show`). None of them takes a repository's
//! write turn.

use perseus_core::CoreError;
use perseus_core::github::{ConnectShown, ConnectStatus, GithubStatus, RepoPage};
use tauri::{AppHandle, State};

use super::repo::off_main;
use crate::state::AppState;

/// What the GitHub section shows. The first call reads the Keychain. When the sign-in is
/// no longer the one the access marks are of (it went, or another account signed in), the
/// marks go and each tab that had one is told (`crate::access::account_now`).
#[tauri::command]
pub async fn github_status(app: AppHandle) -> Result<GithubStatus, CoreError> {
    let handle = app.clone();
    off_main(app, move |state| {
        let status = state.github().status();
        crate::access::account_now(&handle, state);
        Ok(status)
    })
    .await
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
    off_main(app, |state| (state.device_page().open)()).await
}

/// Connect `connect` has its code on show: the first call for it puts the user code on the
/// clipboard and opens GitHub's device page in the browser, and says whether each worked;
/// a later call for the same connect does neither and answers the same. `None` while
/// `connect` is not the current connect or has no code. The interface sends only the
/// connect's id: the code comes from the core.
#[tauri::command]
pub async fn github_connect_show(
    app: AppHandle,
    connect: u32,
) -> Result<Option<ConnectShown>, CoreError> {
    off_main(app, move |state| Ok(connect_show(state, connect))).await
}

/// The body of [`github_connect_show`].
fn connect_show(state: &AppState, connect: u32) -> Option<ConnectShown> {
    let page = state.device_page();
    state
        .github()
        .connect_show(connect, page.open, |code| (page.copy)(code))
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

/// Forgets the sign-in; the key, if any, stays and keeps working. Every access mark goes,
/// and each tab that had one is told (`crate::access::account_now`).
#[tauri::command]
pub async fn github_disconnect(app: AppHandle) -> Result<GithubStatus, CoreError> {
    let handle = app.clone();
    off_main(app, move |state| {
        let github = state.github();
        let result = github.disconnect();
        crate::access::account_now(&handle, state);
        result?;
        Ok(github.status())
    })
    .await
}

/// Starts listing the person's repositories for the picker, page by page in a thread of
/// its own; [`github_repos_read`] follows it. Returns the listing's id, for
/// [`github_repos_cancel`]. Unless `refresh`, the list already loading or loaded this
/// session is the answer, with no request. Synchronous for the same reason as
/// [`github_connect_start`]; it reads no Keychain and makes no request itself.
#[tauri::command]
pub fn github_repos_start(state: State<'_, AppState>, refresh: bool) -> Result<u32, CoreError> {
    state.github().repos_start(refresh)
}

/// The session's list of repositories from position `from` on, and how the listing
/// stands. Reads memory only.
#[tauri::command]
pub fn github_repos_read(state: State<'_, AppState>, from: u32) -> RepoPage {
    state.github().repos_read(from)
}

/// The picker closed: listing `listing` stops if it is still loading, and its part-list
/// is dropped. A finished list stays for the session.
#[tauri::command]
pub fn github_repos_cancel(state: State<'_, AppState>, listing: u32) {
    state.github().repos_cancel(listing);
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    use perseus_core::github::test_server::{Reply, TestServer};
    use perseus_core::github::{Endpoints, MemoryStore};

    use super::*;
    use crate::state::DevicePage;

    static OPENED: AtomicU32 = AtomicU32::new(0);
    static COPIED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// The app starts without a browser or a pasteboard in tests: both refuse.
    #[test]
    fn tests_start_with_no_browser_and_no_clipboard() {
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let page = state.device_page();
        assert!((page.open)().is_err());
        assert!((page.copy)("WDJB-MJHT").is_err());
    }

    /// The first ask for a connect with its code copies the user code and opens the page;
    /// asking again does neither and answers the same.
    #[test]
    fn a_connect_with_its_code_is_opened_and_copied_once() {
        let server = TestServer::start(vec![Reply::json(
            200,
            r#"{"device_code":"3584d83530557fdd1f46af8289938c8ef79f9dc5","user_code":"WDJB-MJHT","expires_in":900,"interval":5}"#,
        )]);
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        state.use_github_store(
            Endpoints::local(&server.base),
            "client",
            Box::new(MemoryStore::default()),
        );
        state.use_device_page(DevicePage {
            open: || {
                OPENED.fetch_add(1, Ordering::SeqCst);
                Ok(())
            },
            copy: |code| {
                COPIED.lock().unwrap().push(code.to_string());
                Err(CoreError::new(perseus_core::ErrorKind::Io, "no pasteboard"))
            },
        });
        let connect = state.github().connect_start().unwrap();
        let start = Instant::now();
        while !matches!(
            state.github().connect_status(),
            ConnectStatus::Waiting { .. }
        ) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        let shown = ConnectShown {
            opened: true,
            copied: false,
        };
        assert_eq!(connect_show(&state, connect), Some(shown));
        assert_eq!(connect_show(&state, connect), Some(shown));
        assert_eq!(OPENED.load(Ordering::SeqCst), 1);
        assert_eq!(*COPIED.lock().unwrap(), ["WDJB-MJHT"]);
        state.github().connect_cancel(Some(connect));
        assert_eq!(connect_show(&state, connect), None);
    }
}

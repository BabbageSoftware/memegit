//! Commands that belong to no single repository: the operation log, the settings, whether
//! Git runs with the login shell's environment, whether Git can ask for a password, and the
//! command templates of the write previews.

use memegit_core::CoreError;
use memegit_core::oplog::OpLogEntry;
use memegit_core::write::preview::{self, PreviewTemplate};
use memegit_core::write::remote_ops::PullMode;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use super::repo::off_main;
use crate::settings::Theme;
use crate::state::AppState;

/// Every kept operation log entry, oldest first. New ones arrive as `OpLogAdded`.
#[tauri::command]
pub async fn oplog_list(app: AppHandle) -> Result<Vec<OpLogEntry>, CoreError> {
    off_main(app, |state| Ok(state.oplog_list())).await
}

/// The settings the interface shows and changes.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct Settings {
    /// The interface's colours: light, dark, or following the system.
    pub theme: Theme,
    /// The most commits each repository's graph loads, newest first (100 to 100,000).
    pub graph_commit_limit: u32,
    /// Whether a merge fast-forwards when it can; off: every merge makes a merge commit.
    pub merge_fast_forward: bool,
    /// How a pull joins the upstream when the person does not choose.
    pub pull_mode: PullMode,
    /// Seconds between background fetches of the active tab's repository (10 to 3600);
    /// 0: off.
    pub auto_fetch_seconds: u32,
    /// Whether the conflicted files of an operation the app ran are resolved
    /// automatically when it stops; nothing is accepted without a press.
    pub auto_resolve_conflicts: bool,
}

/// The current settings, read off the main thread with one take of the session lock.
#[tauri::command]
pub async fn settings_get(app: AppHandle) -> Result<Settings, CoreError> {
    off_main(app, |state| Ok(settings_of(state))).await
}

/// The body of [`settings_get`].
fn settings_of(state: &AppState) -> Settings {
    let kept = state.settings();
    Settings {
        theme: kept.theme,
        graph_commit_limit: kept.graph_commit_limit,
        merge_fast_forward: kept.merge_fast_forward,
        pull_mode: kept.pull_mode,
        auto_fetch_seconds: kept.auto_fetch_seconds,
        auto_resolve_conflicts: kept.auto_resolve_conflicts,
    }
}

/// Saves `limit` (100 to 100,000; anything else is refused) as the most commits a graph
/// loads, and restarts every open tab's graph with it: each gets a new generation.
#[tauri::command]
pub async fn settings_set_graph_commit_limit(app: AppHandle, limit: u32) -> Result<(), CoreError> {
    off_main(app, move |state| state.set_graph_commit_limit(limit)).await
}

/// Saves whether a merge fast-forwards when it can. The next merge and the next forecast
/// read it from the app's state; the interface never passes it with a merge.
#[tauri::command]
pub async fn settings_set_merge_fast_forward(app: AppHandle, on: bool) -> Result<(), CoreError> {
    off_main(app, move |state| state.set_merge_fast_forward(on)).await
}

/// Saves how a pull joins the upstream when the person does not choose. A pull with no
/// mode reads it from the app's state.
#[tauri::command]
pub async fn settings_set_pull_mode(app: AppHandle, mode: PullMode) -> Result<(), CoreError> {
    off_main(app, move |state| state.set_pull_mode(mode)).await
}

/// Saves whether the conflicted files of an operation the app ran are resolved
/// automatically when it stops. The interface reads it from the settings; no command
/// takes it.
#[tauri::command]
pub async fn settings_set_auto_resolve_conflicts(
    app: AppHandle,
    on: bool,
) -> Result<(), CoreError> {
    off_main(app, move |state| state.set_auto_resolve_conflicts(on)).await
}

/// Saves `seconds` as the time between background fetches (0: off; anything else is kept
/// from 10 to 3600) and returns the value saved. The timer uses it at once; the interface
/// never passes it with any other command.
#[tauri::command]
pub async fn settings_set_auto_fetch_seconds(
    app: AppHandle,
    seconds: u32,
) -> Result<u32, CoreError> {
    let saved = off_main(app.clone(), move |state| {
        state.set_auto_fetch_seconds(seconds)
    })
    .await?;
    if let Some(timer) = app.try_state::<std::sync::Arc<crate::auto_fetch::AutoFetch>>() {
        timer.set_seconds(saved);
    }
    Ok(saved)
}

/// Saves `theme` and gives the window's own appearance the same theme, so the web
/// view's system colour scheme matches it from the next launch's first paint on.
#[tauri::command]
pub async fn settings_set_theme(app: AppHandle, theme: Theme) -> Result<(), CoreError> {
    let window = app.clone();
    // Applied in the order saved: two quick changes cannot cross.
    off_main(app, move |state| {
        state.set_theme_applied(theme, |theme| window.set_theme(native_theme(theme)))
    })
    .await
}

/// The window appearance for `theme`; `None` follows the system.
pub fn native_theme(theme: Theme) -> Option<tauri::Theme> {
    match theme {
        Theme::System => None,
        Theme::Light => Some(tauri::Theme::Light),
        Theme::Dark => Some(tauri::Theme::Dark),
    }
}

/// Waits for the login shell's environment lookup to finish, then says why Git runs
/// with the environment memegit was started with instead, or `None` when it does not.
/// The reason names the shell and what went wrong; it never holds a variable's value.
/// `None` too when Git was not found: then no Git command runs at all.
#[tauri::command]
pub async fn shell_env_fallback(state: State<'_, AppState>) -> Result<Option<String>, CoreError> {
    match state.runner() {
        Ok(runner) => Ok(runner.env_fallback().await),
        Err(_) => Ok(None),
    }
}

/// Why Git cannot ask for a password or passphrase in this run (the askpass helper was
/// not found beside memegit, or the prompt service did not start), for a notice at
/// startup like [`shell_env_fallback`]'s; `None` when prompts work.
#[tauri::command]
pub fn prompt_helper_missing(state: State<'_, AppState>) -> Option<String> {
    state.prompt_notice()
}

/// The operating system the app runs on.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    /// macOS.
    Macos,
    /// Linux.
    Linux,
    /// Windows.
    Windows,
}

/// What the interface needs to know of the system: which one it is, for its keys and labels.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct AppPlatform {
    /// The operating system, from `memegit_core::platform::OS_NAME`.
    pub os: Os,
}

/// The system the app runs on, read once by the interface before its first render. Reads
/// nothing at run time: the answer is fixed when the app is built.
#[tauri::command]
pub fn app_platform() -> AppPlatform {
    let os = match memegit_core::platform::OS_NAME {
        "macos" => Os::Macos,
        "linux" => Os::Linux,
        "windows" => Os::Windows,
        // The platform module's gate stops a build for any other system.
        other => unreachable!("an operating system memegit does not build for: {other}"),
    };
    AppPlatform { os }
}

/// The Git command template of every write variant, for the interface's previews; read
/// once at start.
#[tauri::command]
pub fn preview_templates() -> Vec<PreviewTemplate> {
    preview::templates()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interface learns the system from this answer, as the JSON the bindings carry.
    #[test]
    #[cfg(target_os = "macos")]
    fn app_platform_says_macos_on_macos() {
        assert_eq!(app_platform(), AppPlatform { os: Os::Macos });
        assert_eq!(
            serde_json::to_string(&app_platform()).unwrap(),
            r#"{"os":"macos"}"#
        );
    }

    #[test]
    fn the_settings_are_read_with_one_take_of_the_session_lock() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            dir.path().join("config"),
            memegit_core::platform::locate_git(),
        );
        let before = state.session_takes();
        let read = settings_of(&state);
        assert_eq!(state.session_takes() - before, 1);
        assert_eq!(read.theme, state.theme());
        assert_eq!(read.graph_commit_limit, state.graph_commit_limit());
        assert_eq!(read.merge_fast_forward, state.merge_fast_forward());
        assert_eq!(read.pull_mode, state.pull_mode());
        assert_eq!(read.auto_fetch_seconds, state.auto_fetch_seconds());
    }
}

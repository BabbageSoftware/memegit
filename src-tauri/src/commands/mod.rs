//! Typed commands the interface calls, grouped by area.
//!
//! Each `#[tauri::command]` function's doc comment is what the generated bindings show the
//! interface. Most commands that take a tab id look it up with `AppState::repo` or
//! `AppState::writer`, which refuse a closed or gone tab; `repo_close` and `tab_activate`
//! accept a gone tab, `repo_gone` answers for one, and `fetch_status` never fails. Most
//! commands hand the work to the core, whose checks on what the interface sent (paths,
//! names, object ids) run before Git does. A write reports what it may have
//! changed with `events::repo_changed`; the exceptions are named on the command.

pub mod auto_fetch;
pub mod file_history;
pub mod flow;
pub mod github;
pub mod github_access;
pub mod github_repos;
pub mod history;
pub mod index;
pub mod misc;
pub mod priority;
pub mod pull_panel;
pub mod pulls;
pub mod read;
pub mod remote;
pub mod repo;
pub mod steps;
pub mod terminal;
pub mod worktree;

use memegit_core::{CoreError, ErrorKind};

/// Runs `f` on a blocking thread, off the async runtime's worker threads and the main
/// (interface) thread. A thread that stops before it answers is told as `message`, with
/// the stop as the detail.
pub(crate) async fn off_thread<T: Send + 'static>(
    message: &'static str,
    f: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: message.into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_that_stops_is_told_with_the_callers_sentence_and_the_stop_as_detail() {
        let stopped = tauri::async_runtime::block_on(off_thread(
            "The terminal command failed.",
            || -> Result<(), CoreError> { panic!("gone") },
        ))
        .unwrap_err();
        assert_eq!(stopped.kind, ErrorKind::Internal);
        assert_eq!(stopped.message, "The terminal command failed.");
        assert!(stopped.detail.is_some());
        assert!(stopped.log_entry.is_none());

        let answered = tauri::async_runtime::block_on(off_thread("unused", || Ok(7)));
        assert_eq!(answered.unwrap(), 7);
    }
}

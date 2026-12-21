//! Commands that belong to no single repository: the operation log.

use memegit_core::oplog::OpLogEntry;
use tauri::State;

use crate::state::AppState;

/// Every kept operation log entry, oldest first. New ones arrive as `OpLogAdded`.
#[tauri::command]
pub fn oplog_list(state: State<'_, AppState>) -> Vec<OpLogEntry> {
    state.oplog_list()
}

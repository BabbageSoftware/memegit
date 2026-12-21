//! Events the core pushes to the interface. Each event type is registered in [`all`],
//! which also puts it in the generated bindings.

use memegit_core::oplog::OpLogEntry;

/// A command was added to the operation log.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct OpLogAdded(pub OpLogEntry);

/// Every event the interface can listen to.
pub fn all() -> tauri_specta::Events {
    tauri_specta::collect_events![OpLogAdded]
}

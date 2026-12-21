//! Events the core pushes to the interface. Each event type is registered in [`all`],
//! which also puts it in the generated bindings.

/// Every event the interface can listen to.
pub fn all() -> tauri_specta::Events {
    tauri_specta::collect_events![]
}

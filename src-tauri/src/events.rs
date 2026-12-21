//! Events the core pushes to the interface. Each event type is registered in [`all`],
//! which also puts it in the generated bindings.

use serde::{Deserialize, Serialize};

use crate::state::RepoId;

/// Every event the interface can listen to.
pub fn all() -> tauri_specta::Events {
    tauri_specta::collect_events![GraphProgress]
}

/// More of a repository's commit graph is known. Sent at most 10 times a second per
/// graph; the last one for a graph has `complete: true`. `generation` numbers the graph:
/// rows read from an older generation belong to a graph since replaced.
#[derive(Serialize, Deserialize, specta::Type, tauri_specta::Event, Clone, Copy, Debug)]
pub struct GraphProgress {
    pub id: RepoId,
    pub generation: u32,
    pub known: u32,
    pub complete: bool,
}

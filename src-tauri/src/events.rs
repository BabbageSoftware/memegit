//! Events the core pushes to the interface. Each event type is registered in [`all`],
//! which also puts it in the generated bindings.

use memegit_core::oplog::OpLogEntry;
use memegit_core::prompt::PromptRequest;

/// A command was added to the operation log.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct OpLogAdded(pub OpLogEntry);

/// Git or SSH asks for a username, password or passphrase: show this prompt and
/// answer it with `prompt_answer`. Only one is shown at a time.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct PromptRequested(pub PromptRequest);

/// The prompt shown is no longer wanted (its Git command ended or it timed out):
/// close it without answering.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct PromptWithdrawn {
    /// A plain TypeScript `number`: never near 2^32.
    #[specta(type = u32)]
    pub prompt_id: u64,
}

/// Every event the interface can listen to.
pub fn all() -> tauri_specta::Events {
    tauri_specta::collect_events![OpLogAdded, PromptRequested, PromptWithdrawn]
}

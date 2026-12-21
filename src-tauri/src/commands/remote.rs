//! Talking to remotes. So far: answering the credential prompts Git and SSH raise.

use tauri::State;

use crate::state::AppState;

/// A credential prompt's id, from `PromptRequested`. A plain TypeScript `number`:
/// never near 2^32.
#[derive(serde::Deserialize, specta::Type, Clone, Copy, Debug)]
pub struct PromptId(#[specta(type = u32)] pub u64);

/// Answers the credential prompt shown; `null` cancels it, which fails its Git
/// command as `PromptRefused`. Ignored when that prompt is no longer pending.
#[tauri::command]
pub fn prompt_answer(state: State<'_, AppState>, prompt_id: PromptId, answer: Option<String>) {
    state.prompt_answer(prompt_id.0, answer);
}

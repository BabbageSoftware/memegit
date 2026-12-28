//! A repository's priority branches: the local branches the person put first, most
//! significant first. The list lives in the app's settings, never in the repository, and
//! is shared by every worktree of a repository.

use perseus_core::CoreError;
use perseus_core::watch::ChangeScope;
use tauri::AppHandle;

use super::repo::off_main;
use crate::events;
use crate::state::{AppState, RepoId};

/// Repository `id`'s priority branches, most significant first; empty when it has none.
/// Reads the app's settings in memory; runs no Git.
#[tauri::command]
pub async fn priority_branches(app: AppHandle, id: RepoId) -> Result<Vec<String>, CoreError> {
    off_main(app, move |state| state.priority_branches(id)).await
}

/// Whether `pattern` can go on a priority list: `Ok` when it can, else the reason, in a
/// fixed sentence that does not repeat it. The dialog asks this before it adds a pattern,
/// so a refusal is shown at its field; saving the list checks every entry again. Reads
/// nothing and runs no Git.
#[tauri::command]
pub async fn priority_pattern_check(pattern: String) -> Result<(), CoreError> {
    crate::state::check_priority_pattern(&pattern)
}

/// Saves `names` as repository `id`'s priority branches, most significant first, and
/// returns the list as saved (repeats dropped). An entry is a branch name or a pattern
/// (with `*` or `?`); one that is neither, a pattern `priority_pattern_check` refuses, or
/// more than 16 entries, is refused and changes nothing. When the list changed, every open tab of the
/// repository that is not gone is told its references changed, so its graph is rebuilt with the
/// list and its panel reads again; the same list again saves nothing and tells no tab. Takes no
/// write turn and files no step: the list is the app's, not the repository's.
#[tauri::command]
pub async fn priority_branches_set(
    app: AppHandle,
    id: RepoId,
    names: Vec<String>,
) -> Result<Vec<String>, CoreError> {
    let (tabs, saved) = off_main(app.clone(), move |state| {
        let tabs = state.set_priority_branches(id, names)?;
        Ok((tabs, state.priority_branches(id)?))
    })
    .await?;
    for tab in tabs {
        events::repo_changed(&app, tab, vec![ChangeScope::Refs]);
    }
    Ok(saved)
}

/// After branch `from` of repository `id` was renamed to `to` (by a rename, or by the undo
/// of one), keeps its place on the priority list under its new name. Every tab of the
/// repository but `id`, whose own change the caller reports, is told its references
/// changed. A failure to save the list is logged and fails nothing.
pub(crate) fn follow_rename(app: &AppHandle, state: &AppState, id: RepoId, from: &str, to: &str) {
    match state.rename_priority_branch(id, from, to) {
        Ok(tabs) => {
            for tab in tabs.into_iter().filter(|tab| *tab != id) {
                events::repo_changed(app, tab, vec![ChangeScope::Refs]);
            }
        }
        Err(e) => eprintln!(
            "perseus: could not keep the renamed branch's place in the priority list: {}",
            e.message
        ),
    }
}

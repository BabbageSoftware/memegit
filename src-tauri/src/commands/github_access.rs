//! Opening the page an access finding's button names (see `crate::access`; the marks reach
//! the interface as `GithubAccessChanged`), and GitPerseus's access page on GitHub. The interface sends a tab and a remote's
//! name, never an address: the page is built by the core's `GithubPage` from the mark the
//! app holds.

use perseus_core::github::web::GithubPage;
use perseus_core::{CoreError, ErrorKind};
use tauri::AppHandle;

use crate::commands::repo::off_main;
use crate::state::{AppState, RepoId};

/// Opens, in the browser, the page of the finding held for remote `remote` of tab `id`: the
/// app's access page on GitHub (an organisation that has not approved GitPerseus, a repository
/// not visible), the organisation's sign-on page, or the repository's page (read only).
/// `remote` is untrusted: only compared with the names the marks are held by. `true` when
/// a page was opened; `false`, with nothing opened, when no finding is held for it any more
/// (a run on it succeeded, the remote changed, the tab closed, the account changed): the
/// interface says so.
#[tauri::command]
pub async fn github_access_open(
    app: AppHandle,
    id: RepoId,
    remote: String,
) -> Result<bool, CoreError> {
    off_main(app, move |state| open_for(state, id, &remote)).await
}

/// Opens GitPerseus's access page on GitHub (the OAuth App's page under the person's
/// settings, where each organisation is granted or asked for access). Takes nothing.
#[tauri::command]
pub async fn github_app_access_open(app: AppHandle) -> Result<(), CoreError> {
    off_main(app, open_app_access).await
}

/// The body of [`github_access_open`].
pub(crate) fn open_for(state: &AppState, id: RepoId, remote: &str) -> Result<bool, CoreError> {
    let Some(page) = state.access().page_for(id, remote) else {
        return Ok(false);
    };
    open_page(state, &page)?;
    Ok(true)
}

/// The body of [`github_app_access_open`].
pub(crate) fn open_app_access(state: &AppState) -> Result<(), CoreError> {
    open_page(state, &GithubPage::AppAccess)
}

/// Opens `page` with the state's opener, when every part of it is checked.
fn open_page(state: &AppState, page: &GithubPage) -> Result<(), CoreError> {
    let address = page
        .checked_address()
        .ok_or_else(|| CoreError::new(ErrorKind::Internal, "This cannot be opened on GitHub."))?;
    (state.opener())(&address)
}

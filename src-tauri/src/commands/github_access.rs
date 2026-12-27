//! The access findings the interface shows (see `crate::access`): the marks of a tab, and
//! opening the page a finding's button names. The interface sends a tab and a remote's
//! name, never an address: the page is built by the core's `GithubPage` from the mark the
//! app holds.

use memegit_core::github::access::AccessNote;
use memegit_core::github::web::GithubPage;
use memegit_core::{CoreError, ErrorKind};
use tauri::AppHandle;

use crate::commands::repo::off_main;
use crate::state::{AppState, RepoId};

/// The access marks tab `id` holds now, one per remote with a finding, by remote name.
/// Empty for a tab with none (or no longer open). A read of memory only: no request.
#[tauri::command]
pub async fn github_access_marks(app: AppHandle, id: RepoId) -> Result<Vec<AccessNote>, CoreError> {
    off_main(app, move |state| Ok(state.access().marks_of(id))).await
}

/// Opens, in the browser, the page of the finding held for remote `remote` of tab `id`: the
/// app's access page on GitHub (an organisation that has not approved memegit, a repository
/// not visible), the organisation's sign-on page, or the repository's page (read only).
/// `remote` is untrusted: only compared with the names the marks are held by. Refused when
/// no finding is held for it.
#[tauri::command]
pub async fn github_access_open(
    app: AppHandle,
    id: RepoId,
    remote: String,
) -> Result<(), CoreError> {
    off_main(app, move |state| open_for(state, id, &remote)).await
}

/// Opens memegit's access page on GitHub (the OAuth App's page under the person's
/// settings, where each organisation is granted or asked for access). Takes nothing.
#[tauri::command]
pub async fn github_app_access_open(app: AppHandle) -> Result<(), CoreError> {
    off_main(app, open_app_access).await
}

/// The body of [`github_access_open`].
pub(crate) fn open_for(state: &AppState, id: RepoId, remote: &str) -> Result<(), CoreError> {
    let page = state.access().page_for(id, remote).ok_or_else(|| {
        CoreError::new(
            ErrorKind::Internal,
            "There is nothing to open on GitHub for this remote now.",
        )
    })?;
    open_page(state, &page)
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

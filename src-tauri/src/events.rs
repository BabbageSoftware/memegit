//! Events the core pushes to the interface. Each event type is registered in [`all`],
//! which also puts it in the generated bindings.

use memegit_core::Repo;
use memegit_core::graph::{GraphLen, GraphScope};
use memegit_core::oplog::OpLogEntry;
use memegit_core::prompt::PromptRequest;
use memegit_core::watch::{self, ChangeScope, Watcher};
use memegit_core::write::progress::Progress;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::auto_fetch::{AutoFetchFailed, FetchStatusChanged};
use crate::state::{AppState, GraphInputs, RepoId};

/// Something in repository `id` changed; the interface refetches the views `scopes` affect.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct RepoChanged {
    pub id: RepoId,
    pub scopes: Vec<ChangeScope>,
}

/// More of a repository's commit graph is known. Sent at most 10 times a second per
/// graph; the last one for a graph has `complete: true`. `generation` numbers the graph:
/// rows read from an older generation belong to a graph since replaced.
#[derive(Serialize, Deserialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct GraphProgress {
    pub id: RepoId,
    pub generation: u32,
    pub known: u32,
    pub complete: bool,
    /// The walk stopped at the commit limit with older history left; see `GraphLength`.
    pub truncated: bool,
    /// The scope the graph was built in.
    pub scope: GraphScope,
    /// The commit limit the graph was built with.
    pub limit: u32,
    /// `user.email` when the graph started; `None` when Git has none.
    pub email: Option<String>,
}

impl GraphProgress {
    /// Graph `generation` of repository `id`, started with `inputs`, knows `len`.
    pub fn new(id: RepoId, generation: u32, len: GraphLen, inputs: &GraphInputs) -> Self {
        GraphProgress {
            id,
            generation,
            known: len.known,
            complete: len.complete,
            truncated: len.truncated,
            scope: inputs.scope,
            limit: inputs.limit,
            email: inputs.email.clone(),
        }
    }
}

/// Repository `id`'s folder disappeared (deleted, renamed or unmounted). Its commands
/// now fail; the tab can only be closed.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct RepoGone {
    pub id: RepoId,
}

/// Repository `id`'s timeline changed: re-read it with `steps_list`.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct StepsChanged {
    pub id: RepoId,
}

/// A command was added to the operation log.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct OpLogAdded(pub OpLogEntry);

/// The address given to clone `op_id` held a password, which was not used: Git asks for
/// it through the credential prompt instead, and the new repository's stored address has
/// none. Sent before Git runs.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct ClonePasswordIgnored {
    pub op_id: String,
}

/// How far running operation `op_id` (a clone, fetch, pull or push) has got. At most
/// ten per second per operation; the last update of each command is always sent.
/// `phase` is one of the phase names Git prints, never text from the server.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct OpProgress {
    pub op_id: String,
    pub phase: String,
    pub percent: Option<u8>,
}

/// Create `op_id` of repository `id` has ended its push (or had none) and is about to
/// make its first request to GitHub: the dialog reads `Creating…` from now on. Nothing
/// else of the create is told.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct PrCreateSending {
    pub id: RepoId,
    pub op_id: String,
}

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

/// The GitHub sign-in will not answer HTTPS for repository `id` because the repository's
/// own Git settings change how it connects (never sent for a clone, which has no settings
/// of its own yet, so `id` is set). Sent before a foreground
/// fetch, pull or push to an eligible `https://github.com/…` address starts, at most once
/// per repository per app run; the run goes on as before. Carries nothing from Git or from
/// the address. The interface says: `This repository's own Git settings change how it
/// connects. memegit will not use your GitHub sign-in here.`
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct GithubSignInBlocked {
    pub id: Option<RepoId>,
    pub op_id: Option<String>,
}

/// GitHub is not connected (or the Keychain gave no token) and a foreground fetch, pull,
/// push or clone to an `https://github.com/…` address is about to start in repository `id`
/// (`None`: a clone): sent at most once per repository per app run (once for clones); the
/// run goes on as before. Carries nothing from Git or from the address. The interface says
/// `Connect to GitHub to use HTTPS without a password.` with `Connect…`.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct GithubSignInNeeded {
    pub id: Option<RepoId>,
    pub op_id: Option<String>,
}

/// The GitHub sign-in will not answer pushes for repository `id` because its hooks folder
/// holds a `pre-push` or `reference-transaction` hook, a program that runs inside a push.
/// Sent before a foreground push to an eligible `https://github.com/…` address starts, at
/// most once per repository per app run; the push goes on as before. Carries nothing from
/// Git or from the address. The interface says: `This repository runs its own program when
/// you push. memegit will not use your GitHub sign-in for pushes here.`
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct GithubSignInPushBlocked {
    pub id: Option<RepoId>,
    pub op_id: Option<String>,
}

/// Every event the interface can listen to.
pub fn all() -> tauri_specta::Events {
    tauri_specta::collect_events![
        AutoFetchFailed,
        ClonePasswordIgnored,
        FetchStatusChanged,
        GithubSignInBlocked,
        GithubSignInNeeded,
        GithubSignInPushBlocked,
        GraphProgress,
        crate::commands::pull_panel::MergeNotRecorded,
        OpLogAdded,
        OpProgress,
        PrCreateSending,
        PromptRequested,
        PromptWithdrawn,
        RepoChanged,
        RepoGone,
        StepsChanged
    ]
}

/// The one place a change to repository `id` is handled, whether the file watcher saw it
/// or a memegit write made it: write commands call this as soon as they finish, so the
/// interface refetches without waiting for the file system.
pub fn repo_changed(app: &AppHandle, id: RepoId, scopes: Vec<ChangeScope>) {
    // A reference change replaces the graph: starting a store returns at once, and a
    // burst of changes starts at most two (see `AppState::refs_changed`).
    if let Some(state) = app.try_state::<AppState>() {
        state.repo_changed(id, &scopes);
    }
    if let Err(e) = (RepoChanged { id, scopes }).emit(app) {
        eprintln!("memegit: could not send RepoChanged: {e}");
    }
}

/// Sends each progress update of operation `op_id` to the interface as [`OpProgress`].
pub fn op_progress(app: &AppHandle, op_id: &str) -> impl Fn(Progress) + Send + 'static {
    let (app, op_id) = (app.clone(), op_id.to_string());
    move |progress| {
        let event = OpProgress {
            op_id: op_id.clone(),
            phase: progress.phase,
            percent: progress.percent,
        };
        // Only fails once the window is gone.
        let _ = event.emit(&app);
    }
}

/// Repository `id`'s folder is missing: its commands fail from now on, and the interface
/// is told.
fn repo_gone(app: &AppHandle, id: RepoId) {
    if let Some(state) = app.try_state::<AppState>() {
        state.mark_gone(id);
    }
    if let Err(e) = (RepoGone { id }).emit(app) {
        eprintln!("memegit: could not send RepoGone: {e}");
    }
}

/// Starts watching a repository that was just opened in a tab, reporting through
/// [`repo_changed`] and [`RepoGone`].
pub fn watcher_for(app: AppHandle) -> impl Fn(RepoId, &Repo) -> memegit_core::Result<Watcher> {
    move |id, repo| {
        let (changed, gone) = (app.clone(), app.clone());
        watch::watch_with_gone(
            repo,
            move |scopes| repo_changed(&changed, id, scopes),
            move || repo_gone(&gone, id),
        )
    }
}

//! Events the core pushes to the interface. Each event type is registered in [`all`],
//! which also puts it in the generated bindings.
//!
//! Events go one way, and nothing here waits for one to arrive: a failed send is printed
//! to standard error or ignored.

use perseus_core::Repo;
use perseus_core::graph::{GraphLen, GraphScope};
use perseus_core::oplog::OpLogEntry;
use perseus_core::prompt::PromptRequest;
use perseus_core::watch::{self, ChangeScope, Watcher};
use perseus_core::write::progress::Progress;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::auto_fetch::{AutoFetchFailed, FetchStatusChanged};
use crate::state::{AppState, GraphInputs, RepoId};

/// Something in repository `id` changed; the interface refetches the views `scopes` affect.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct RepoChanged {
    /// The tab whose repository changed.
    pub id: RepoId,
    /// What may have changed: the working tree, the index, the references.
    pub scopes: Vec<ChangeScope>,
}

/// More of a repository's commit graph is known. Sent at most 10 times a second per
/// graph; the last one for a graph has `complete: true`. `generation` numbers the graph:
/// rows read from an older generation belong to a graph since replaced. Sent through
/// `graph_progress` in `lib.rs`, from the graph store's walk.
#[derive(Serialize, Deserialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct GraphProgress {
    /// The tab whose graph this is.
    pub id: RepoId,
    /// The graph's number; one graph replacing another has a higher one.
    pub generation: u32,
    /// How many rows are known so far.
    pub known: u32,
    /// The walk has ended: `known` is the graph's length.
    pub complete: bool,
    /// The walk stopped at the commit limit with older history left; see `GraphLength`.
    pub truncated: bool,
    /// The scope the graph was built in.
    pub scope: GraphScope,
    /// The commit limit the graph was built with.
    pub limit: u32,
    /// `limit` is the tab's limit raised for this session, above the settings' limit. Left
    /// out when false.
    #[specta(optional)]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub raised: bool,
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
            raised: inputs.raised,
            email: inputs.email.clone(),
        }
    }
}

/// Repository `id`'s folder disappeared (deleted, renamed or unmounted). Its commands
/// now fail; the tab can only be closed. Sent by `events::repo_gone` for the watcher, and by
/// `session_restore` for a tab it finds gone.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct RepoGone {
    /// The tab whose folder is gone.
    pub id: RepoId,
}

/// Repository `id`'s timeline changed: re-read it with `steps_list`. Sent from `lib.rs`
/// when the repository's write queue reports a change of its steps.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct StepsChanged {
    /// The tab whose timeline changed.
    pub id: RepoId,
}

/// A step in repository `id` moved HEAD and left the submodules at `paths` checked out at
/// another commit than the one HEAD now records, where HEAD's old commit recorded another
/// one too: GitPerseus never updates a submodule. Sent from `lib.rs`, at most once per write
/// (a rebase that stops and is then finished is two), never with an empty list. The paths are the repository's own text. The interface says, as
/// information: `Submodule PATH is not at the commit this branch records. GitPerseus does not
/// update submodules: run "git submodule update" in the terminal.`, or for several `N
/// submodules are not at the commits this branch records. …`.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct SubmodulesLeftBehind {
    /// The tab whose step left them.
    pub id: RepoId,
    /// The submodules' paths, relative to the working tree.
    pub paths: Vec<String>,
}

/// A command was added to the operation log. Sent from `lib.rs` by the operation log's
/// callback; the entry's command and output are redacted by the core as it is added.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct OpLogAdded(pub OpLogEntry);

/// The address given to clone `op_id` held a password, which was not used: Git asks for
/// it through the credential prompt instead, and the new repository's stored address has
/// none. Sent before Git runs.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct ClonePasswordIgnored {
    /// The clone's operation id, as the interface gave it to `clone`.
    pub op_id: String,
}

/// How far running operation `op_id` (a clone, fetch, pull or push) has got. At most
/// ten per second per operation; the last update of each command is always sent.
/// `phase` is one of the phase names Git prints, never text from the server.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct OpProgress {
    /// The operation's id, as the interface gave it to the command.
    pub op_id: String,
    /// The phase Git is in, as one of the core's fixed phase names.
    pub phase: String,
    /// How far the phase has got, from 0 to 100; `None` when Git only counts.
    pub percent: Option<u8>,
}

/// Create `op_id` of repository `id` has ended its push (or had none) and is about to
/// make its first request to GitHub: the dialog reads `Creating…` from now on. Nothing
/// else of the create is told.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct PrCreateSending {
    /// The tab the pull request is created from.
    pub id: RepoId,
    /// The create's operation id, as the interface gave it to `pr_create`.
    pub op_id: String,
}

/// Git or SSH asks for a username, password or passphrase: show this prompt and
/// answer it with `prompt_answer`. Only one is shown at a time. Relayed from the prompt
/// hub in `lib.rs`; the answer never travels in an event.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct PromptRequested(pub PromptRequest);

/// The prompt shown is no longer wanted (its Git command ended or it timed out):
/// close it without answering. Relayed from the prompt hub in `lib.rs`.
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
/// per working folder per app run (each worktree counts once); the run goes on as before.
/// Carries nothing from Git or from the address. Relayed from the prompt hub in `lib.rs`.
/// The interface says: `This repository's own Git settings change how it connects.
/// GitPerseus will not use your GitHub sign-in here.`
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct GithubSignInBlocked {
    /// The tab whose run raised the notice.
    pub id: Option<RepoId>,
    /// The run's operation id; `None` when the run has none.
    pub op_id: Option<String>,
}

/// GitHub is not connected (or the Keychain gave no token) and a foreground fetch, pull,
/// push or clone to an `https://github.com/…` address is about to start in repository `id`
/// (`None`: a clone): sent at most once per working folder per app run (once for clones);
/// the run goes on as before. Carries nothing from Git or from the address. The interface
/// says `Connect to GitHub to use HTTPS without a password.` with `Connect…`. Relayed from
/// the prompt hub in `lib.rs`.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct GithubSignInNeeded {
    /// The tab whose run raised the notice; `None` for a clone.
    pub id: Option<RepoId>,
    /// The run's operation id; `None` when the run has none.
    pub op_id: Option<String>,
}

/// The GitHub sign-in will not answer pushes for repository `id` because its hooks folder
/// holds a `pre-push` or `reference-transaction` hook, a program that runs inside a push.
/// Sent before a foreground push to an eligible `https://github.com/…` address starts, at
/// most once per working folder per app run; the push goes on as before. Carries nothing from
/// Git or from the address. The interface says: `This repository runs its own program when
/// you push. GitPerseus will not use your GitHub sign-in for pushes here.` Relayed from the
/// prompt hub in `lib.rs`.
#[derive(serde::Serialize, Clone, specta::Type, tauri_specta::Event)]
pub struct GithubSignInPushBlocked {
    /// The tab whose push raised the notice.
    pub id: Option<RepoId>,
    /// The push's operation id; `None` when it has none.
    pub op_id: Option<String>,
}

/// Every event the interface can listen to.
pub fn all() -> tauri_specta::Events {
    tauri_specta::collect_events![
        AutoFetchFailed,
        ClonePasswordIgnored,
        FetchStatusChanged,
        crate::access::GithubAccessChanged,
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
        StepsChanged,
        SubmodulesLeftBehind
    ]
}

/// The one place a change to repository `id` is handled, whether the file watcher saw it
/// or a GitPerseus write made it: write commands call this as soon as they finish, so the
/// interface refetches without waiting for the file system.
pub fn repo_changed(app: &AppHandle, id: RepoId, scopes: Vec<ChangeScope>) {
    // A reference change replaces the graph: starting a store returns at once, and a
    // burst of changes starts at most two (see `AppState::refs_changed`).
    if let Some(state) = app.try_state::<AppState>() {
        state.repo_changed(id, &scopes);
    }
    if let Err(e) = (RepoChanged { id, scopes }).emit(app) {
        eprintln!("perseus: could not send RepoChanged: {e}");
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
        eprintln!("perseus: could not send RepoGone: {e}");
    }
}

/// Starts watching a repository that was just opened in a tab, reporting through
/// [`repo_changed`] and [`RepoGone`].
pub fn watcher_for(app: AppHandle) -> impl Fn(RepoId, &Repo) -> perseus_core::Result<Watcher> {
    move |id, repo| {
        let (changed, gone) = (app.clone(), app.clone());
        watch::watch_with_gone(
            repo,
            move |scopes| repo_changed(&changed, id, scopes),
            move || repo_gone(&gone, id),
        )
    }
}

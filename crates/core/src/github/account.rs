//! The sign-in as the app holds it: connected or not, the login name, the app's key, and
//! a connect in progress. The token is kept in the `SecretStore` and in memory; each
//! secret is also given to `redact`, which in the app registers it with the operation log,
//! whose redaction lists keep a plain copy until the app quits (see `Session::token`). What
//! the interface is told (`GithubStatus`, `ConnectStatus`) never holds the token or the
//! device code.
//!
//! Nothing reads the store when the account is made. It is read once, by the first call
//! that needs the sign-in (`loaded`, for example: `status`, `signed_in`, `git_token`,
//! `owners`, a pull request request, a listing, a key, a disconnect). That call may come
//! soon after launch without the person asking (a pull request refresh, a background
//! fetch's sign-in decision).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;

use super::api::{self, ApiError};
use super::device_flow;
use super::http::Endpoints;
use super::pulls::PullProblem;
use super::repos::{self, ListError, ListProblem, ListState, ListedRepo, RepoPage};
use super::{Secret, SecretStore, is_login, key};
use crate::{CoreError, ErrorKind, Result};

/// What the section shows when the client id is empty.
pub const NOT_SET_UP: &str = "GitHub sign-in is not set up in this build.";

/// What the stored value starts with; the login name, whether the token can list the
/// person's repositories (`repo` or `-`) and the token follow, a line each.
const STORE_MARK: &str = "perseus-github-v2";

/// What a value stored before the `repo` permission starts with: the login name and the
/// token follow. Read as a sign-in that cannot list repositories.
const STORE_MARK_V1: &str = "perseus-github-v1";

/// What replaces a secret if one ever reaches a text meant to be shown.
const HIDDEN: &str = "[hidden]";

/// What the interface is told about the sign-in.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct GithubStatus {
    /// False while the build has no client id: nothing else is offered.
    pub set_up: bool,
    /// Whether a sign-in is held (read from the store, or made by a connect).
    pub connected: bool,
    /// The account's login name; `None` when it does not have a GitHub login's shape.
    pub login: Option<String>,
    /// The fingerprint (`SHA256:…`) of the app's own SSH key; `None` when it has none.
    pub key_fingerprint: Option<String>,
    /// Why the sign-in was dropped (GitHub no longer accepted it), until the next connect.
    pub notice: Option<String>,
    /// Connected, and GitHub granted the `repo` permission, so the person's repositories
    /// can be listed. False for a sign-in kept before GitPerseus asked for it, and once
    /// GitHub refuses a listing for want of it. Known without a request.
    pub can_list: bool,
    /// Said once, by the generate that put the key in place, when it could not remove a
    /// file it made (`GitPerseus's new SSH key is in place. A leftover file could not be
    /// removed: PATH. GitPerseus does not use it; you can delete it.`); `None` otherwise. Left
    /// out when `None`, so a status built by hand may leave it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub key_notice: Option<String>,
}

/// The sign-in as the pull request commands need it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIn {
    /// The account's login name; `None` when it does not have a GitHub login's shape.
    pub login: Option<String>,
    /// As [`GithubStatus::can_list`]: GitHub granted the `repo` permission.
    pub can_list: bool,
}

/// A connect, as the dialog shows it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub enum ConnectStatus {
    /// None running.
    Idle,
    /// Asking GitHub for a code.
    Starting,
    /// The person is to enter `user_code` on GitHub: the short code shown and copied, not
    /// a secret. The device code is never here.
    Waiting {
        /// The short code GitHub gave for the person to enter on its page; shown and
        /// copied, not a secret.
        user_code: String,
    },
    /// Approved; the section reads connected.
    Connected,
    /// Ended without a sign-in, for this reason; nothing was kept. `message` is the app's
    /// sentence, any secret of this connect in it replaced by `[hidden]`.
    Failed {
        /// The app's sentence for the ending, each secret of this connect in it replaced
        /// by `[hidden]`.
        message: String,
    },
}

/// What the app did when a connect first had its code to show: whether GitHub's device
/// page opened in the browser, and whether the user code went on the clipboard.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectShown {
    /// Whether the device page opened in the browser.
    pub opened: bool,
    /// Whether the user code went on the clipboard.
    pub copied: bool,
}

/// Waits the given time unless the flag is set first; false when it was.
type Wait = Box<dyn Fn(Duration, &AtomicBool) -> bool + Send + Sync>;

/// The sign-in in memory.
struct Session {
    /// The account's login, when it has a login's shape; shown in the section.
    login: Option<String>,
    /// Whether GitHub said it granted [`LIST_SCOPE`](super::LIST_SCOPE).
    can_list: bool,
    /// The token; never shown or logged. `Secret` copies: one per call that makes API
    /// requests (`with_token`, `generate_key`, a listing's thread), and one per call of
    /// `git_token` (the prompt hub's one question, and its `sign_in_available` check).
    /// Plain copies for one call: the line `stored` builds for a save, the text the store's
    /// `load` returns, and each request's `Bearer` header. Plain copies that last: the one
    /// given to `redact`, which in the app the operation log keeps in its redaction lists
    /// (its own and the process-wide one) until the app quits, also after a disconnect.
    /// Plain copies that last a connect or a key's making: the lists `hide` is given in
    /// `connect_run` and `generate_key`.
    token: Secret,
}

/// Everything about the sign-in that changes, behind `GithubAccount::state`.
struct State {
    /// Whether the store has been read.
    loaded: bool,
    /// The sign-in held; `None` when not connected.
    session: Option<Session>,
    /// Why the last sign-in was dropped (`api::UNAUTHORIZED`), until a connect succeeds or
    /// a disconnect; a connect that fails or is cancelled leaves it.
    notice: Option<String>,
    /// The current connect, or how the last one ended.
    connect: ConnectStatus,
    /// Counts connects (the connect id the interface gets); a connect's thread changes
    /// the state only while it is current.
    generation: u32,
    /// The running connect's cancel flag.
    cancel: Option<Arc<AtomicBool>>,
    /// The connect whose code was opened and copied ([`GithubAccount::connect_show`]), and
    /// what that did; `None` inside while it is being done.
    shown: Option<(u32, Option<ConnectShown>)>,
    /// The key's fingerprint, once read: `Some(None)` when there is no key.
    fingerprint: Option<Option<String>>,
    /// The session's list of repositories, kept in memory only: one at a time.
    listing: Option<Listing>,
    /// Counts listings (the listing id the interface gets).
    listings: u32,
}

/// A listing of the person's repositories: loading, or as it ended.
struct Listing {
    /// The listing's id, from `State::listings`.
    id: u32,
    /// Set to stop its thread before the next page.
    cancel: Arc<AtomicBool>,
    /// The repositories kept so far, at most `repos::LIMIT`, each once.
    repos: Vec<ListedRepo>,
    /// The owners of listed repositories GitHub calls organisations, each once.
    orgs: Vec<String>,
    /// Loading, done, or failed with its sentence.
    state: ListState,
}

impl State {
    /// Drops a sign-in GitHub no longer accepts, in memory: the session, with the notice
    /// that says so, and its list. What [`GithubAccount::signed_out`] and
    /// [`GithubAccount::drop_session`] share.
    fn drop_unaccepted(&mut self) {
        self.session = None;
        self.notice = Some(api::UNAUTHORIZED.to_string());
        self.drop_listing();
    }

    /// Drops the session's list, stopping its thread if it is still loading.
    fn drop_listing(&mut self) {
        if let Some(old) = self.listing.take() {
            old.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// The listing `id` while it is the current one.
    fn listing_mut(&mut self, id: u32) -> Option<&mut Listing> {
        self.listing.as_mut().filter(|l| l.id == id)
    }
}

/// The GitHub sign-in and the app's SSH key.
pub struct GithubAccount {
    /// GitHub's two hosts; another only in tests.
    endpoints: Endpoints,
    /// The OAuth App's public client id; empty when sign-in is not set up in this build.
    client_id: String,
    /// Where the sign-in is kept: the Keychain in the app, memory in tests.
    store: Box<dyn SecretStore>,
    /// The key's folder; `None` when the app keeps no files (measurement mode).
    key_dir: Option<PathBuf>,
    /// Registers a secret with the operation log's redactions.
    redact: Box<dyn Fn(&str) + Send + Sync>,
    /// The pause between two token requests of a connect; `sleep_unless` in the app.
    wait: Wait,
    /// Never held by a command the window's main thread runs. Lock order: taken alone;
    /// no store call (the Keychain) or network request is made while it is held.
    state: Mutex<State>,
    /// Held while the store is first read, so it is read once; `state` is not held then.
    load: Mutex<()>,
    /// Held while a key is made and added, so two cannot overlap.
    generating: AtomicBool,
    /// Held while a connect saves its sign-in and takes it into memory (or puts the one
    /// before back), and while a disconnect forgets it. Lock order: before `load` and
    /// `state`.
    saving: Mutex<()>,
}

impl GithubAccount {
    /// The app's sign-in: GitHub's hosts, `client_id` (the app passes
    /// [`GITHUB_CLIENT_ID`](super::GITHUB_CLIENT_ID); empty: not set up), the token in
    /// `store`, the key in `key_dir`; each secret is given to `redact` the moment it
    /// exists.
    pub fn new(
        client_id: &str,
        store: Box<dyn SecretStore>,
        key_dir: Option<PathBuf>,
        redact: impl Fn(&str) + Send + Sync + 'static,
    ) -> Arc<GithubAccount> {
        Self::with(
            Endpoints::github(),
            client_id,
            store,
            key_dir,
            Box::new(redact),
            Box::new(sleep_unless),
        )
    }

    /// [`GithubAccount::new`] with `endpoints` in place of GitHub's hosts: a local test
    /// server. Only in tests (and the app crate's tests, through `test-support`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at(
        endpoints: Endpoints,
        client_id: &str,
        store: Box<dyn SecretStore>,
        key_dir: Option<PathBuf>,
        redact: impl Fn(&str) + Send + Sync + 'static,
    ) -> Arc<GithubAccount> {
        Self::with(
            endpoints,
            client_id,
            store,
            key_dir,
            Box::new(redact),
            Box::new(sleep_unless),
        )
    }

    /// The one constructor behind `new` and `new_at`; `wait` is a parameter so tests
    /// inside the crate can pass one that does not sleep.
    fn with(
        endpoints: Endpoints,
        client_id: &str,
        store: Box<dyn SecretStore>,
        key_dir: Option<PathBuf>,
        redact: Box<dyn Fn(&str) + Send + Sync>,
        wait: Wait,
    ) -> Arc<GithubAccount> {
        Arc::new(GithubAccount {
            endpoints,
            client_id: client_id.to_string(),
            store,
            key_dir,
            redact,
            wait,
            state: Mutex::new(State {
                loaded: false,
                session: None,
                notice: None,
                connect: ConnectStatus::Idle,
                generation: 0,
                cancel: None,
                shown: None,
                fingerprint: None,
                listing: None,
                listings: 0,
            }),
            load: Mutex::new(()),
            generating: AtomicBool::new(false),
            saving: Mutex::new(()),
        })
    }

    /// Whether this build has a client id. Without one, `connect_start` and `repos_start`
    /// are refused, and `status`, `signed_in`, `git_token`, `with_token_noting` and
    /// `owners` read the sign-in as absent; `generate_key` and `disconnect` do not check it
    /// and read the store all the same.
    fn set_up(&self) -> bool {
        !self.client_id.is_empty()
    }

    /// `state`, taken even when a thread panicked holding it. Never held across a store
    /// call or a request.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The state with the store read, once. The store (the Keychain, which may ask the
    /// person) is read with `state` released, so the connect commands never wait for it.
    fn loaded(&self) -> MutexGuard<'_, State> {
        if !self.lock().loaded {
            let _once = self.load.lock().unwrap_or_else(|e| e.into_inner());
            if !self.lock().loaded {
                // A store that cannot be read counts as not connected; nothing is deleted.
                let session = match self.store.load() {
                    Ok(Some(value)) => parse_stored(&value),
                    _ => None,
                };
                if let Some(session) = &session {
                    (self.redact)(session.token.expose());
                }
                let mut state = self.lock();
                state.loaded = true;
                // A connect that finished meanwhile is newer than what was read.
                if state.session.is_none() {
                    state.session = session;
                }
            }
        }
        self.lock()
    }

    /// The folder of the app's key, for the runner; `None` without one.
    pub fn key_dir(&self) -> Option<&Path> {
        self.key_dir.as_deref()
    }

    /// What the section shows. Reads the store the first time.
    pub fn status(&self) -> GithubStatus {
        if !self.set_up() {
            return GithubStatus {
                set_up: false,
                connected: false,
                login: None,
                key_fingerprint: None,
                notice: None,
                can_list: false,
                key_notice: None,
            };
        }
        let cached = {
            let state = self.loaded();
            state.fingerprint.clone()
        };
        let fingerprint = match cached {
            Some(f) => f,
            None => {
                let f = self
                    .key_dir
                    .as_deref()
                    .and_then(|dir| key::fingerprint(dir).ok().flatten());
                self.lock().fingerprint = Some(f.clone());
                f
            }
        };
        let state = self.lock();
        GithubStatus {
            set_up: true,
            connected: state.session.is_some(),
            login: state.session.as_ref().and_then(|s| s.login.clone()),
            key_fingerprint: fingerprint,
            notice: state.notice.clone(),
            can_list: state.session.as_ref().is_some_and(|s| s.can_list),
            key_notice: None,
        }
    }

    /// The sign-in now, without the key's fingerprint (no `ssh-keygen` runs); `None` when
    /// sign-in is not set up in this build or no account is signed in. Reads the store the
    /// first time.
    pub fn signed_in(&self) -> Option<SignedIn> {
        if !self.set_up() {
            return None;
        }
        let state = self.loaded();
        state.session.as_ref().map(|s| SignedIn {
            login: s.login.clone(),
            can_list: s.can_list,
        })
    }

    /// A copy of the token, for the one answer the prompt hub gives Git's HTTPS question
    /// for `github.com` (see [`crate::prompt::SIGN_IN_QUESTION`]) and for telling whether
    /// that answer can be given: `None` when sign-in is not set up in this build, no account
    /// is signed in, or the store (the Keychain) gives nothing. Reads the store the first
    /// time. The caller drops it as soon as it is used, which overwrites it. Git's word
    /// never drops the sign-in: only the API's `401` does.
    pub fn git_token(&self) -> Option<Secret> {
        if !self.set_up() {
            return None;
        }
        let state = self.loaded();
        state
            .session
            .as_ref()
            .map(|s| Secret::new(s.token.expose().to_string()))
    }

    /// Runs `f` with GitHub's endpoints and a copy of the token, for the pull request
    /// requests: [`PullProblem::SignedOut`] with no sign-in (or none set up in this build),
    /// and `f` is not run. A `SignedOut` from `f` (a `401`) drops the sign-in exactly as a
    /// `401` on the repository list does, while it is still the one `f` was given. Blocks
    /// for as long as `f` does; no lock is held meanwhile.
    pub fn with_token<T>(
        &self,
        f: impl FnOnce(&Endpoints, &Secret) -> std::result::Result<T, PullProblem>,
    ) -> std::result::Result<T, PullProblem> {
        self.with_token_noting(|e, t, _| f(e, t))
    }

    /// [`with_token`](Self::with_token), for several requests whose outcome is not a
    /// `SignedOut` though one of them met a `401` (a follow-up that failed, a recheck
    /// whose failure has its own sentence): `f` sets `refused` then, and the sign-in is
    /// dropped as for a `SignedOut`. The outcome is `f`'s, unchanged.
    pub fn with_token_noting<T>(
        &self,
        f: impl FnOnce(&Endpoints, &Secret, &mut bool) -> std::result::Result<T, PullProblem>,
    ) -> std::result::Result<T, PullProblem> {
        self.with_session_noting(|e, t, _, refused| f(e, t, refused))
    }

    /// [`with_token`](Self::with_token), `f` also given the login of the sign-in the token
    /// is of (`None` when it has no login's shape), both read together, so an answer is
    /// never put down to another account than the one that got it.
    pub fn with_token_as<T>(
        &self,
        f: impl FnOnce(&Endpoints, &Secret, Option<&str>) -> std::result::Result<T, PullProblem>,
    ) -> std::result::Result<T, PullProblem> {
        self.with_session_noting(|e, t, login, _| f(e, t, login))
    }

    /// The body of [`with_token_noting`](Self::with_token_noting) and
    /// [`with_token_as`](Self::with_token_as): the token and the login read under one lock.
    fn with_session_noting<T>(
        &self,
        f: impl FnOnce(
            &Endpoints,
            &Secret,
            Option<&str>,
            &mut bool,
        ) -> std::result::Result<T, PullProblem>,
    ) -> std::result::Result<T, PullProblem> {
        if !self.set_up() {
            return Err(PullProblem::SignedOut);
        }
        let session = {
            let state = self.loaded();
            state
                .session
                .as_ref()
                .map(|s| (Secret::new(s.token.expose().to_string()), s.login.clone()))
        };
        let Some((token, login)) = session else {
            return Err(PullProblem::SignedOut);
        };
        let mut refused = false;
        let result = f(&self.endpoints, &token, login.as_deref(), &mut refused);
        if refused || matches!(result, Err(PullProblem::SignedOut)) {
            self.signed_out(&token);
        }
        result
    }

    /// GitHub no longer accepts `token`: the sign-in is dropped, with the notice that says
    /// so, when it is still the one holding `token`.
    fn signed_out(&self, token: &Secret) {
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut state = self.lock();
            if !state
                .session
                .as_ref()
                .is_some_and(|s| s.token.expose() == token.expose())
            {
                return;
            }
            state.drop_unaccepted();
        }
        let _ = self.store.delete();
    }

    /// The running connect, or how the last one ended.
    pub fn connect_status(&self) -> ConnectStatus {
        self.lock().connect.clone()
    }

    /// Starts connecting: asks GitHub for a code, then waits for the person, in a thread
    /// of its own; [`GithubAccount::connect_status`] follows it. Returns the connect's id,
    /// for [`GithubAccount::connect_cancel`]. A connect still running is cancelled first,
    /// so two never poll GitHub at once. Refused when not set up. Reads no store and
    /// makes no request itself, so it may run on the main thread.
    pub fn connect_start(self: &Arc<Self>) -> Result<u32> {
        if !self.set_up() {
            return Err(CoreError::new(ErrorKind::Internal, NOT_SET_UP));
        }
        let (generation, cancel) = {
            let mut state = self.lock();
            if let Some(old) = state.cancel.take() {
                old.store(true, Ordering::SeqCst);
            }
            state.generation = state.generation.wrapping_add(1);
            state.connect = ConnectStatus::Starting;
            let cancel = Arc::new(AtomicBool::new(false));
            state.cancel = Some(cancel.clone());
            (state.generation, cancel)
        };
        let account = self.clone();
        std::thread::Builder::new()
            .name("perseus-github-connect".into())
            .spawn(move || account.connect_run(generation, &cancel))
            .map_err(|e| CoreError {
                kind: ErrorKind::Internal,
                message: "Could not start connecting to GitHub.".into(),
                detail: Some(e.to_string()),
                log_entry: None,
                access: None,
            })?;
        Ok(generation)
    }

    /// Connect `connect` has its code to show: the first call for it puts the user code on
    /// the clipboard with `copy` and opens GitHub's device page with `open`, and says how
    /// each went; a later call for the same connect does neither and gives the same
    /// answer. `None`, doing nothing, while `connect` is not the current connect or has no
    /// code (yet, or any more). Only the user code is given to `copy`: never the device code.
    pub fn connect_show(
        &self,
        connect: u32,
        open: impl FnOnce() -> Result<()>,
        copy: impl FnOnce(&str) -> Result<()>,
    ) -> Option<ConnectShown> {
        let user_code = {
            let mut state = self.lock();
            if state.generation != connect {
                return None;
            }
            let ConnectStatus::Waiting { user_code } = &state.connect else {
                return None;
            };
            if let Some((shown, done)) = state.shown
                && shown == connect
            {
                return done;
            }
            let user_code = user_code.clone();
            state.shown = Some((connect, None));
            user_code
        };
        // The code first: once the page is open the person only has to paste.
        let shown = ConnectShown {
            copied: copy(&user_code).is_ok(),
            opened: open().is_ok(),
        };
        let mut state = self.lock();
        if state.shown.is_some_and(|(s, _)| s == connect) {
            state.shown = Some((connect, Some(shown)));
        }
        Some(shown)
    }

    /// Sets the connect's status while `generation` is still the current connect.
    fn update(&self, generation: u32, f: impl FnOnce(&mut State)) -> bool {
        let mut state = self.lock();
        if state.generation != generation {
            return false;
        }
        f(&mut state);
        true
    }

    /// A connect's thread: runs the steps and turns a failure into the dialog's ending,
    /// every secret of this connect replaced by `[hidden]` in its sentence. A cancel by the
    /// person ends as `Idle`, not as a failure. `secrets` holds plain copies of the device
    /// code and the token only for that replacement and is dropped when the thread ends.
    fn connect_run(&self, generation: u32, cancel: &AtomicBool) {
        let mut secrets: Vec<String> = Vec::new();
        let result = self.connect_steps(generation, cancel, &mut secrets);
        if let Err(e) = result {
            let message = hide(&e.message, &secrets);
            self.update(generation, |s| {
                s.connect = if e.kind == ErrorKind::Cancelled && e.message == device_flow::CANCELLED
                {
                    ConnectStatus::Idle
                } else {
                    ConnectStatus::Failed { message }
                };
                s.cancel = None;
            });
        }
    }

    /// The steps of a connect, in order: the code (the device code given to `redact` at
    /// once), the wait for approval, the token (given to `redact` at once), the login,
    /// then the save to the store and the sign-in in memory. Each secret is pushed onto
    /// `secrets` as it arrives. A connect cancelled or replaced keeps no sign-in: a value it
    /// saved meanwhile is replaced by the one held before (or deleted).
    fn connect_steps(
        &self,
        generation: u32,
        cancel: &AtomicBool,
        secrets: &mut Vec<String>,
    ) -> Result<()> {
        let code = device_flow::request_code(&self.endpoints, &self.client_id)?;
        (self.redact)(code.device_code.expose());
        secrets.push(code.device_code.expose().to_string());
        let user_code = code.user_code.clone();
        if !self.update(generation, |s| {
            s.connect = ConnectStatus::Waiting { user_code }
        }) {
            return Ok(());
        }
        let granted =
            device_flow::wait_for_token(&self.endpoints, &self.client_id, &code, &mut |d| {
                (self.wait)(d, cancel)
            })?;
        let token = granted.token;
        // A `scope` that leaves out `repo` means it was not granted. No `scope` at all says
        // nothing: `repo` was asked for, so the sign-in counts as able to list, and the
        // first listing's `X-OAuth-Scopes` corrects that if GitHub says otherwise.
        let can_list = granted
            .scopes
            .is_none_or(|s| s.iter().any(|s| s == super::LIST_SCOPE));
        (self.redact)(token.expose());
        secrets.push(token.expose().to_string());
        let login = api::user_login(&self.endpoints, &token).map_err(ApiError::into_core)?;
        if cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        // Saving, taking the sign-in into memory and putting back the one before are one
        // turn: a connect replaced meanwhile never writes the older sign-in over a newer
        // connect's, nor over a disconnect.
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        self.store
            .save(&stored(login.as_deref(), can_list, &token))
            .map_err(|_| CoreError::new(ErrorKind::Io, not_kept()))?;
        let kept = self.update(generation, |s| {
            s.session = Some(Session {
                login,
                can_list,
                token,
            });
            s.notice = None;
            s.connect = ConnectStatus::Connected;
            s.cancel = None;
            s.drop_listing();
        });
        // Cancelled or replaced while saving: what was saved goes again, and the sign-in
        // held before (connecting again) is kept as it was.
        if !kept {
            let before = self
                .lock()
                .session
                .as_ref()
                .map(|s| stored(s.login.as_deref(), s.can_list, &s.token));
            let _ = match before {
                Some(value) => self.store.save(&value),
                None => self.store.delete(),
            };
        }
        Ok(())
    }

    /// Stops connect `connect` (the id [`GithubAccount::connect_start`] gave) if it is
    /// the current one, or with `None` whatever connect is current; nothing it got is
    /// kept. A newer connect is never stopped by an older one's cancel.
    pub fn connect_cancel(&self, connect: Option<u32>) {
        let mut state = self.lock();
        if connect.is_some_and(|id| id != state.generation) {
            return;
        }
        if let Some(cancel) = state.cancel.take() {
            cancel.store(true, Ordering::SeqCst);
        }
        state.generation = state.generation.wrapping_add(1);
        state.connect = ConnectStatus::Idle;
    }

    /// Forgets the sign-in: the store's value and the memory's. The key, if any, stays.
    pub fn disconnect(&self) -> Result<()> {
        self.connect_cancel(None);
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        self.store
            .delete()
            .map_err(|_| CoreError::new(ErrorKind::Io, not_deleted()))?;
        let mut state = self.loaded();
        state.session = None;
        state.notice = None;
        state.drop_listing();
        Ok(())
    }

    /// Drops a sign-in GitHub no longer accepts, with the notice that says so.
    fn drop_session(&self) {
        let _ = self.store.delete();
        self.lock().drop_unaccepted();
    }

    /// Makes the app's key pair and adds its public half to the account. If adding fails
    /// the pair is deleted again; a `401` also drops the sign-in. Blocks on the network.
    pub fn generate_key(&self) -> Result<GithubStatus> {
        let dir = self.key_dir.clone().ok_or_else(|| {
            CoreError::new(
                ErrorKind::Internal,
                "This run of GitPerseus keeps no files.",
            )
        })?;
        let token = {
            let state = self.loaded();
            match &state.session {
                Some(s) => Secret::new(s.token.expose().to_string()),
                None => {
                    return Err(CoreError::new(
                        ErrorKind::Internal,
                        "Connect to GitHub first.",
                    ));
                }
            }
        };
        if self.generating.swap(true, Ordering::SeqCst) {
            return Err(CoreError::new(
                ErrorKind::Busy,
                "An SSH key is already being made.",
            ));
        }
        let result = self.generate_with(&dir, &token);
        self.generating.store(false, Ordering::SeqCst);
        self.lock().fingerprint = None;
        let key_notice = result.map_err(|e| CoreError {
            message: hide(&e.message, &[token.expose().to_string()]),
            detail: e.detail.map(|d| hide(&d, &[token.expose().to_string()])),
            ..e
        })?;
        Ok(GithubStatus {
            key_notice,
            ..self.status()
        })
    }

    /// Makes a pending pair, adds it, and only then puts it in place as the key (see
    /// [`key::Pending::commit`]): the runner never offers a key GitHub has not accepted. A `201`
    /// is acceptance, whatever its body.
    fn generate_with(&self, dir: &Path, token: &Secret) -> Result<Option<String>> {
        let (pending, line) = key::generate(dir)?;
        match api::add_key(&self.endpoints, token, &key::title(), &line) {
            Ok(()) => pending.commit(),
            Err(e) => {
                let _ = pending.discard();
                if matches!(e, ApiError::Unauthorized) {
                    self.drop_session();
                }
                Err(e.into_core())
            }
        }
    }

    /// Starts listing the person's repositories in a thread of its own, page by page;
    /// [`GithubAccount::repos_read`] follows it. Returns the listing's id, for
    /// [`GithubAccount::repos_cancel`]. Unless `refresh`, a list loading or loaded this
    /// session is the answer and nothing is asked of GitHub; otherwise the session's list
    /// (and a listing still running) is dropped first: one listing at a time. Reads no
    /// store and makes no request itself, so it may run on the main thread.
    pub fn repos_start(self: &Arc<Self>, refresh: bool) -> Result<u32> {
        if !self.set_up() {
            return Err(CoreError::new(ErrorKind::Internal, NOT_SET_UP));
        }
        let (id, cancel) = {
            let mut state = self.lock();
            if !refresh
                && let Some(l) = &state.listing
                && matches!(l.state, ListState::Loading | ListState::Done { .. })
            {
                return Ok(l.id);
            }
            state.drop_listing();
            state.listings = state.listings.wrapping_add(1);
            let cancel = Arc::new(AtomicBool::new(false));
            state.listing = Some(Listing {
                id: state.listings,
                cancel: cancel.clone(),
                repos: Vec::new(),
                orgs: Vec::new(),
                state: ListState::Loading,
            });
            (state.listings, cancel)
        };
        let account = self.clone();
        let spawned = std::thread::Builder::new()
            .name("perseus-github-repos".into())
            .spawn(move || account.list_run(id, &cancel));
        if spawned.is_err() {
            self.list_end(id, ListError::new(ListProblem::Other, api::FAILED));
            return Err(CoreError::new(
                ErrorKind::Internal,
                "Could not start listing the repositories.",
            ));
        }
        Ok(id)
    }

    /// The session's list from position `from` on, and how the listing stands. Reads
    /// memory only.
    pub fn repos_read(&self, from: u32) -> RepoPage {
        let state = self.lock();
        match &state.listing {
            None => RepoPage {
                listing: None,
                repos: Vec::new(),
                total: 0,
                state: ListState::Idle,
            },
            Some(l) => RepoPage {
                listing: Some(l.id),
                repos: l.repos.get(from as usize..).unwrap_or_default().to_vec(),
                total: l.repos.len() as u32,
                state: l.state.clone(),
            },
        }
    }

    /// The owners a new repository can be created for: the account's login first, then
    /// the organisations seen in listing `listing` (`None`: the current listing) while it
    /// is the current one, each once. Empty with no sign-in. Reads the store the first
    /// time; makes no request.
    pub fn owners(&self, listing: Option<u32>) -> Vec<String> {
        if !self.set_up() {
            return Vec::new();
        }
        let state = self.loaded();
        let Some(session) = &state.session else {
            return Vec::new();
        };
        let mut owners: Vec<String> = session.login.iter().cloned().collect();
        let seen = state
            .listing
            .as_ref()
            .filter(|l| listing.is_none_or(|id| id == l.id));
        for org in seen.map_or(&[][..], |l| l.orgs.as_slice()) {
            if !owners.iter().any(|o| o.eq_ignore_ascii_case(org)) {
                owners.push(org.clone());
            }
        }
        owners
    }

    /// The picker closed: listing `listing`, if it is still the current one and still
    /// loading, stops before its next page and its part-list is dropped. A list that
    /// finished stays for the session.
    pub fn repos_cancel(&self, listing: u32) {
        let mut state = self.lock();
        if state
            .listing
            .as_ref()
            .is_some_and(|l| l.id == listing && l.state == ListState::Loading)
        {
            state.drop_listing();
        }
    }

    /// Ends listing `id`, while it is current, with `error`; nothing it listed is kept.
    fn list_end(&self, id: u32, error: ListError) {
        if let Some(l) = self.lock().listing_mut(id) {
            l.repos.clear();
            l.state = ListState::Failed {
                problem: error.problem,
                message: error.message,
            };
        }
    }

    /// A listing's thread: pages 1 to `repos::PAGES` with a copy of the token, each kept
    /// repository once, until GitHub has no more, `repos::LIMIT` is reached, the listing
    /// is cancelled or replaced, or a page fails. A `401` drops the sign-in; a missing
    /// `repo` permission keeps it as one that cannot list.
    fn list_run(&self, id: u32, cancel: &AtomicBool) {
        // The sign-in as it is now: a copy of the token for this thread.
        let session = {
            let state = self.loaded();
            state
                .session
                .as_ref()
                .map(|s| (Secret::new(s.token.expose().to_string()), s.can_list))
        };
        let Some((token, can_list)) = session else {
            return self.list_end(
                id,
                ListError::new(ListProblem::SignedOut, repos::SIGNED_OUT),
            );
        };
        if !can_list {
            return self.list_end(
                id,
                ListError::new(ListProblem::NoPermission, repos::NO_PERMISSION),
            );
        }
        // Each repository kept, as `owner/name` in lower case: a push while listing shifts
        // the pages (they are sorted by push), and a repository may come again.
        let mut seen = std::collections::HashSet::new();
        for page in 1..=repos::PAGES {
            if cancel.load(Ordering::SeqCst) {
                return;
            }
            let got =
                repos::fetch_page(&self.endpoints, &token, page, std::time::SystemTime::now());
            let error = match got {
                Ok(got) => {
                    let mut state = self.lock();
                    let Some(l) = state.listing_mut(id) else {
                        return;
                    };
                    for org in got.orgs {
                        if !l.orgs.iter().any(|o| o.eq_ignore_ascii_case(&org)) {
                            l.orgs.push(org);
                        }
                    }
                    // More than the limit: in this page, or after it.
                    let mut beyond = got.more;
                    for repo in got.repos {
                        if !seen.insert(format!("{}/{}", repo.owner, repo.name).to_lowercase()) {
                            continue;
                        }
                        if l.repos.len() == repos::LIMIT as usize {
                            beyond = true;
                            break;
                        }
                        l.repos.push(repo);
                    }
                    let full = l.repos.len() == repos::LIMIT as usize;
                    if !got.more || full || page == repos::PAGES {
                        l.state = ListState::Done {
                            truncated: full && beyond,
                        };
                        return;
                    }
                    continue;
                }
                Err(error) => error,
            };
            match error.problem {
                ListProblem::SignedOut => self.refused(id, &token, None),
                ListProblem::NoPermission => self.refused(id, &token, Some(false)),
                _ => {}
            }
            return self.list_end(id, error);
        }
    }

    /// GitHub refused listing `id`'s token: with `None`, it no longer accepts it (the
    /// sign-in is dropped, as for any `401`); with `Some(false)`, it lacks the `repo`
    /// permission (the sign-in is kept as one that cannot list). Only while the sign-in
    /// is still the one the listing used and the listing is current.
    fn refused(&self, id: u32, token: &Secret, can_list: Option<bool>) {
        // Deciding and storing are one turn, as for a connect's save: a disconnect or a new
        // connect meanwhile is never written over.
        let _saving = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let keep = {
            let mut state = self.lock();
            let current = state.listing.as_ref().is_some_and(|l| l.id == id);
            let Some(session) = state
                .session
                .as_mut()
                .filter(|s| current && s.token.expose() == token.expose())
            else {
                return;
            };
            match can_list {
                Some(can_list) => {
                    session.can_list = can_list;
                    Some(stored(session.login.as_deref(), can_list, &session.token))
                }
                None => {
                    state.session = None;
                    state.notice = Some(api::UNAUTHORIZED.to_string());
                    None
                }
            }
        };
        let _ = match keep {
            Some(value) => self.store.save(&value),
            None => self.store.delete(),
        };
    }

    /// Deletes the app's key pair from this Mac (it stays on GitHub).
    pub fn remove_key(&self) -> Result<()> {
        let Some(dir) = &self.key_dir else {
            return Ok(());
        };
        let removed = key::remove(dir);
        self.lock().fingerprint = None;
        removed
    }
}

/// The stored value for a sign-in.
fn stored(login: Option<&str>, can_list: bool, token: &Secret) -> String {
    let flag = if can_list { super::LIST_SCOPE } else { "-" };
    format!(
        "{STORE_MARK}\n{}\n{flag}\n{}",
        login.unwrap_or(""),
        token.expose()
    )
}

/// The sign-in in a stored value; `None` when the value is not one.
fn parse_stored(value: &str) -> Option<Session> {
    let mut lines = value.split('\n');
    let mark = lines.next()?;
    let login = lines.next()?;
    let can_list = match mark {
        STORE_MARK => match lines.next()? {
            "-" => false,
            flag if flag == super::LIST_SCOPE => true,
            _ => return None,
        },
        STORE_MARK_V1 => false,
        _ => return None,
    };
    let token = lines.next()?;
    if lines.next().is_some() || token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    Some(Session {
        login: is_login(login).then(|| login.to_string()),
        can_list,
        token: Secret::new(token.to_string()),
    })
}

/// `text` with every one of `secrets` replaced.
fn hide(text: &str, secrets: &[String]) -> String {
    secrets
        .iter()
        .filter(|s| !s.is_empty())
        .fold(text.to_string(), |t, s| t.replace(s.as_str(), HIDDEN))
}

/// Sleeps `d` in short steps, ending early (false) once `cancel` is set.
fn sleep_unless(d: Duration, cancel: &AtomicBool) -> bool {
    const STEP: Duration = Duration::from_millis(100);
    let mut left = d;
    while !left.is_zero() {
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        let step = left.min(STEP);
        std::thread::sleep(step);
        left -= step;
    }
    !cancel.load(Ordering::SeqCst)
}

/// The sentence when the system's store refuses to keep the sign-in.
fn not_kept() -> String {
    format!(
        "Could not keep the sign-in in {}, so GitPerseus is not connected.",
        crate::platform::github::STORE_NAME
    )
}

/// The sentence when the system's store refuses to delete the sign-in.
fn not_deleted() -> String {
    format!(
        "Could not delete the sign-in from {}.",
        crate::platform::github::STORE_NAME
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::MemoryStore;
    use crate::github::repos::{self, ListProblem, ListState, ListedRepo, RepoPage};
    use crate::github::test_server::{Reply, TestServer, closed_base};
    use crate::oplog::OpLog;
    use std::sync::atomic::AtomicU32;
    use std::time::Instant;

    /// On macOS the store's sentences name the Keychain, word for word as before the seam.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_store_sentences_name_the_keychain_on_macos() {
        assert_eq!(
            not_kept(),
            "Could not keep the sign-in in the Keychain, so GitPerseus is not connected."
        );
        assert_eq!(
            not_deleted(),
            "Could not delete the sign-in from the Keychain."
        );
    }

    const DEVICE: &str = "3584d83530557fdd1f46af8289938c8ef79f9dc5";
    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";

    fn code() -> Reply {
        Reply::json(
            200,
            &format!(
                r#"{{"device_code":"{DEVICE}","user_code":"WDJB-MJHT","expires_in":900,"interval":5}}"#
            ),
        )
    }
    fn pending() -> Reply {
        Reply::json(200, r#"{"error":"authorization_pending"}"#)
    }
    fn token() -> Reply {
        Reply::json(
            200,
            &format!(r#"{{"access_token":"{TOKEN}","token_type":"bearer"}}"#),
        )
    }
    fn user() -> Reply {
        Reply::json(200, r#"{"login":"octocat"}"#)
    }
    /// A token answer that says which scopes GitHub granted.
    fn token_granting(token: &str, scope: &str) -> Reply {
        Reply::json(
            200,
            &format!(r#"{{"access_token":"{token}","token_type":"bearer","scope":"{scope}"}}"#),
        )
    }

    /// A shared store the test can look into after the account owns its copy.
    #[derive(Clone, Default)]
    struct Shared(Arc<MemoryStore>);
    impl SecretStore for Shared {
        fn load(&self) -> Result<Option<String>> {
            self.0.load()
        }
        fn save(&self, v: &str) -> Result<()> {
            self.0.save(v)
        }
        fn delete(&self) -> Result<()> {
            self.0.delete()
        }
    }
    impl Shared {
        fn value(&self) -> Option<String> {
            let v = self.0.load().unwrap();
            self.0.loads.fetch_sub(1, Ordering::SeqCst);
            v
        }
        fn loads(&self) -> u32 {
            self.0.loads.load(Ordering::SeqCst)
        }
    }

    struct Fixture {
        account: Arc<GithubAccount>,
        store: Shared,
        oplog: Arc<OpLog>,
        _tmp: tempfile::TempDir,
        config: PathBuf,
        server: Option<TestServer>,
        /// How many waits ran; a wait may be held while `hold` is set.
        waits: Arc<AtomicU32>,
        hold: Arc<AtomicBool>,
    }

    fn fixture(base: Option<&str>, replies: Vec<Reply>, client_id: &str) -> Fixture {
        let server = base.is_none().then(|| TestServer::start(replies));
        let base = base
            .map(str::to_string)
            .unwrap_or_else(|| server.as_ref().unwrap().base.clone());
        let tmp = tempfile::tempdir().unwrap();
        let config = tmp.path().join("Application Support").join("perseus");
        std::fs::create_dir_all(&config).unwrap();
        let store = Shared::default();
        let oplog = Arc::new(OpLog::new(|_| {}));
        let log = oplog.clone();
        let waits = Arc::new(AtomicU32::new(0));
        let hold = Arc::new(AtomicBool::new(false));
        let (w, h) = (waits.clone(), hold.clone());
        let account = GithubAccount::with(
            Endpoints::local(&base),
            client_id,
            Box::new(store.clone()),
            Some(config.join("ssh")),
            Box::new(move |s| log.add_redaction(s.to_string())),
            Box::new(move |_, cancel| {
                w.fetch_add(1, Ordering::SeqCst);
                while h.load(Ordering::SeqCst) {
                    if cancel.load(Ordering::SeqCst) {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                !cancel.load(Ordering::SeqCst)
            }),
        );
        Fixture {
            account,
            store,
            oplog,
            _tmp: tmp,
            config,
            server,
            waits,
            hold,
        }
    }

    fn settled(account: &GithubAccount) -> ConnectStatus {
        let start = Instant::now();
        loop {
            let s = account.connect_status();
            if !matches!(s, ConnectStatus::Starting | ConnectStatus::Waiting { .. }) {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "still {s:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Fails when `TOKEN` or `DEVICE` is in any text the test can see: the statuses
    /// (as the interface gets them), the log, and every file under the config folder.
    fn assert_nothing_leaked(f: &Fixture, extra: &[String]) {
        let mut seen = vec![
            serde_json::to_string(&f.account.status()).unwrap(),
            serde_json::to_string(&f.account.connect_status()).unwrap(),
        ];
        seen.extend(extra.iter().cloned());
        for e in f.oplog.list() {
            seen.push(format!("{} {}", e.command, e.output));
        }
        for path in walk(&f.config) {
            seen.push(String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned());
        }
        for text in seen {
            assert!(!text.contains(TOKEN) && !text.contains(DEVICE), "{text}");
        }
    }

    fn walk(dir: &Path) -> Vec<PathBuf> {
        let mut out = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    out.extend(walk(&p));
                } else {
                    out.push(p);
                }
            }
        }
        out
    }

    fn connected(replies: Vec<Reply>) -> Fixture {
        let mut all = vec![code(), token(), user()];
        all.extend(replies);
        let f = fixture(None, all, "client123");
        f.account.connect_start().unwrap();
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
        f
    }

    #[test]
    fn the_store_is_read_only_when_first_asked() {
        let f = fixture(None, vec![], "client123");
        assert_eq!(f.store.loads(), 0);
        let status = f.account.status();
        assert_eq!(f.store.loads(), 1);
        assert!(status.set_up && !status.connected);
        f.account.status();
        assert_eq!(f.store.loads(), 1);
    }

    #[test]
    fn not_set_up_offers_nothing() {
        let f = fixture(None, vec![], "");
        let status = f.account.status();
        assert!(!status.set_up && !status.connected);
        assert_eq!(f.account.connect_start().unwrap_err().message, NOT_SET_UP);
        assert_eq!(f.store.loads(), 0);
        assert!(f.server.as_ref().unwrap().seen().is_empty());
    }

    #[test]
    fn connecting_keeps_the_token_in_the_store_only() {
        let f = connected(vec![]);
        let status = f.account.status();
        assert!(status.connected);
        assert_eq!(status.login.as_deref(), Some("octocat"));
        assert_eq!(status.key_fingerprint, None);
        assert_eq!(
            f.store.value().unwrap(),
            format!("perseus-github-v2\noctocat\nrepo\n{TOKEN}")
        );
        // Registered with the log's redactions the moment they existed.
        assert_eq!(
            f.oplog.redact(&format!("a {TOKEN} b {DEVICE}")),
            "a [redacted] b [redacted]"
        );
        let seen = f.server.as_ref().unwrap().seen();
        assert_eq!(
            seen[2].header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_nothing_leaked(&f, &[]);
    }

    #[test]
    fn the_dialog_sees_the_user_code_while_waiting() {
        let f = fixture(None, vec![code(), pending(), token(), user()], "c");
        f.hold.store(true, Ordering::SeqCst);
        f.account.connect_start().unwrap();
        let start = Instant::now();
        while f.waits.load(Ordering::SeqCst) == 0 {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            f.account.connect_status(),
            ConnectStatus::Waiting {
                user_code: "WDJB-MJHT".into()
            }
        );
        f.hold.store(false, Ordering::SeqCst);
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
    }

    #[test]
    fn a_kept_sign_in_is_read_back() {
        let f = fixture(None, vec![], "c");
        f.store
            .save(&format!("perseus-github-v1\nocto-cat\n{TOKEN}"))
            .unwrap();
        let status = f.account.status();
        assert!(status.connected);
        assert_eq!(status.login.as_deref(), Some("octo-cat"));
        assert_eq!(f.oplog.redact(TOKEN), "[redacted]");
    }

    #[test]
    fn each_ending_keeps_nothing_and_says_one_sentence() {
        let cases: Vec<(Option<String>, Vec<Reply>, &str)> = vec![
            (
                None,
                vec![code(), Reply::json(200, r#"{"error":"expired_token"}"#)],
                device_flow::EXPIRED,
            ),
            (
                None,
                vec![code(), Reply::json(200, r#"{"error":"access_denied"}"#)],
                device_flow::DENIED,
            ),
            (
                None,
                vec![Reply::json(200, r#"{"error":"device_flow_disabled"}"#)],
                device_flow::DISABLED,
            ),
            (Some(closed_base()), vec![], device_flow::NETWORK),
            (
                None,
                vec![code(), token(), Reply::json(401, "{}")],
                api::UNAUTHORIZED,
            ),
            (
                None,
                vec![code(), Reply::json(200, &format!("{{{TOKEN} {DEVICE}"))],
                device_flow::UNEXPECTED,
            ),
        ];
        for (base, replies, sentence) in cases {
            let f = fixture(base.as_deref(), replies, "c");
            f.account.connect_start().unwrap();
            assert_eq!(
                settled(&f.account),
                ConnectStatus::Failed {
                    message: sentence.into()
                }
            );
            assert!(!f.account.status().connected);
            assert_eq!(f.store.value(), None);
            assert_nothing_leaked(&f, &[]);
        }
    }

    #[test]
    fn cancel_keeps_nothing() {
        let f = fixture(None, vec![code(), token(), user()], "c");
        f.hold.store(true, Ordering::SeqCst);
        f.account.connect_start().unwrap();
        let start = Instant::now();
        while f.waits.load(Ordering::SeqCst) == 0 {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        f.account.connect_cancel(None);
        assert_eq!(f.account.connect_status(), ConnectStatus::Idle);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(f.account.connect_status(), ConnectStatus::Idle);
        assert!(!f.account.status().connected);
        assert_eq!(f.store.value(), None);
        // The token request was never made.
        assert_eq!(f.server.as_ref().unwrap().seen().len(), 1);
    }

    #[test]
    fn generating_adds_the_public_key_and_shows_its_fingerprint() {
        let f = connected(vec![Reply::json(201, r#"{"id":1}"#)]);
        let status = f.account.generate_key().unwrap();
        let dir = f.config.join("ssh");
        assert!(key::exists(&dir));
        assert!(status.key_fingerprint.unwrap().starts_with("SHA256:"));
        let seen = f.server.as_ref().unwrap().seen();
        let body: serde_json::Value = serde_json::from_str(&seen[3].body).unwrap();
        let public = std::fs::read_to_string(key::public_path(&dir)).unwrap();
        assert_eq!(body["key"], public.trim());
        assert!(body["title"].as_str().unwrap().starts_with("GitPerseus ("));
        // A second key is refused, the first kept.
        assert_eq!(f.account.generate_key().unwrap_err().message, key::EXISTS);
        assert!(key::exists(&dir));
        assert_nothing_leaked(&f, &[]);
    }

    #[test]
    fn a_failed_upload_leaves_no_key_pair() {
        for reply in [
            Reply::json(
                422,
                r#"{"message":"Validation Failed","errors":[{"message":"key is already in use"}]}"#,
            ),
            Reply::json(500, TOKEN),
            Reply {
                status: 422,
                body: vec![b'x'; 100 * 1024],
                headers: vec![],
            },
        ] {
            let f = connected(vec![reply]);
            let err = f.account.generate_key().unwrap_err();
            let dir = f.config.join("ssh");
            assert!(!key::private_path(&dir).exists() && !key::public_path(&dir).exists());
            assert_eq!(
                std::fs::read_dir(&dir).unwrap().count(),
                0,
                "no pending pair is left"
            );
            assert!(f.account.status().connected);
            assert_eq!(f.account.status().key_fingerprint, None);
            assert_nothing_leaked(&f, &[format!("{err:?}")]);
        }
    }

    #[test]
    fn a_201_keeps_the_key_whatever_its_body() {
        let f = connected(vec![Reply {
            status: 201,
            body: vec![b'x'; 100 * 1024],
            headers: vec![],
        }]);
        let status = f.account.generate_key().unwrap();
        assert!(status.key_fingerprint.is_some());
        assert!(key::exists(&f.config.join("ssh")));
    }

    /// Waits until the running connect has asked for its first wait.
    fn until_waiting(f: &Fixture, waits: u32) {
        let start = Instant::now();
        while f.waits.load(Ordering::SeqCst) < waits {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn starting_again_replaces_the_running_connect() {
        let f = fixture(None, vec![code(), code(), token(), user()], "c");
        f.hold.store(true, Ordering::SeqCst);
        let first = f.account.connect_start().unwrap();
        until_waiting(&f, 1);
        let second = f.account.connect_start().unwrap();
        assert_ne!(first, second);
        until_waiting(&f, 2);
        f.hold.store(false, Ordering::SeqCst);
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
        std::thread::sleep(Duration::from_millis(50));
        // Two codes asked for; only the second connect ever asked for the token.
        let paths: Vec<String> = f
            .server
            .as_ref()
            .unwrap()
            .seen()
            .into_iter()
            .map(|s| s.path)
            .collect();
        assert_eq!(
            paths,
            [
                "/login/device/code",
                "/login/device/code",
                "/login/oauth/access_token",
                "/user"
            ]
        );
    }

    /// What [`GithubAccount::connect_show`] was asked to do, by the test's open and copy.
    #[derive(Default)]
    struct Shows {
        opened: AtomicU32,
        copied: Mutex<Vec<String>>,
    }

    #[test]
    fn a_connect_opens_and_copies_once_when_it_first_has_its_code() {
        let f = fixture(None, vec![code(), code(), token(), user()], "c");
        f.hold.store(true, Ordering::SeqCst);
        let shows = Shows::default();
        let show = |connect: u32, open_ok: bool, copy_ok: bool| {
            f.account.connect_show(
                connect,
                || {
                    shows.opened.fetch_add(1, Ordering::SeqCst);
                    if open_ok {
                        Ok(())
                    } else {
                        Err(CoreError::new(ErrorKind::Io, "no browser"))
                    }
                },
                |code: &str| {
                    shows.copied.lock().unwrap().push(code.to_string());
                    if copy_ok {
                        Ok(())
                    } else {
                        Err(CoreError::new(ErrorKind::Io, "no clipboard"))
                    }
                },
            )
        };
        let first = f.account.connect_start().unwrap();
        // No code yet: nothing is done.
        assert_eq!(show(first, true, true), None);
        until_waiting(&f, 1);
        // Another connect's id: nothing is done.
        assert_eq!(show(first.wrapping_add(1), true, true), None);
        assert_eq!(shows.opened.load(Ordering::SeqCst), 0);

        let done = ConnectShown {
            opened: true,
            copied: false,
        };
        assert_eq!(show(first, true, false), Some(done));
        // Asked again (the dialog drawn again, a second effect run): the same answer,
        // nothing opened or copied a second time.
        assert_eq!(show(first, true, true), Some(done));
        assert_eq!(shows.opened.load(Ordering::SeqCst), 1);
        // Only the user code is copied, never the device code.
        assert_eq!(*shows.copied.lock().unwrap(), ["WDJB-MJHT"]);

        // A new connect, with its own code: done once more, for it.
        let second = f.account.connect_start().unwrap();
        until_waiting(&f, 2);
        assert_eq!(show(first, true, true), None);
        let failed = ConnectShown {
            opened: false,
            copied: true,
        };
        assert_eq!(show(second, false, true), Some(failed));
        assert_eq!(show(second, true, true), Some(failed));
        assert_eq!(shows.opened.load(Ordering::SeqCst), 2);
        assert_eq!(shows.copied.lock().unwrap().len(), 2);
        f.account.connect_cancel(Some(second));
        assert_eq!(show(second, true, true), None);
        f.hold.store(false, Ordering::SeqCst);
    }

    #[test]
    fn a_cancel_names_its_connect_and_spares_a_newer_one() {
        let f = fixture(None, vec![code(), code(), token(), user()], "c");
        f.hold.store(true, Ordering::SeqCst);
        let first = f.account.connect_start().unwrap();
        until_waiting(&f, 1);
        let second = f.account.connect_start().unwrap();
        until_waiting(&f, 2);
        f.account.connect_cancel(Some(first));
        assert!(matches!(
            f.account.connect_status(),
            ConnectStatus::Waiting { .. }
        ));
        f.account.connect_cancel(Some(second));
        assert_eq!(f.account.connect_status(), ConnectStatus::Idle);
        f.hold.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(f.account.connect_status(), ConnectStatus::Idle);
        assert_eq!(f.store.value(), None);
    }

    /// A store whose first read blocks until released, as a Keychain prompt would.
    struct SlowStore {
        release: Arc<AtomicBool>,
        reading: Arc<AtomicBool>,
    }
    impl SecretStore for SlowStore {
        fn load(&self) -> Result<Option<String>> {
            self.reading.store(true, Ordering::SeqCst);
            while !self.release.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Ok(Some(format!("perseus-github-v1\noctocat\n{TOKEN}")))
        }
        fn save(&self, _: &str) -> Result<()> {
            Ok(())
        }
        fn delete(&self) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_slow_keychain_never_holds_up_the_connect_commands() {
        let (release, reading) = (
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
        );
        let account = GithubAccount::with(
            Endpoints::local(&closed_base()),
            "c",
            Box::new(SlowStore {
                release: release.clone(),
                reading: reading.clone(),
            }),
            None,
            Box::new(|_| {}),
            Box::new(|_, _| false),
        );
        let reader = account.clone();
        let status = std::thread::spawn(move || reader.status());
        while !reading.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        // What the window's main thread calls: answered while the store is still read.
        let (tx, rx) = std::sync::mpsc::channel();
        let main = account.clone();
        std::thread::spawn(move || {
            let s = main.connect_status();
            main.connect_cancel(None);
            tx.send(s).unwrap();
        });
        let answered = rx.recv_timeout(Duration::from_secs(2));
        release.store(true, Ordering::SeqCst);
        assert_eq!(answered.unwrap(), ConnectStatus::Idle);
        assert!(status.join().unwrap().connected);
    }

    #[test]
    fn a_401_drops_the_sign_in() {
        let f = connected(vec![Reply::json(401, r#"{"message":"Bad credentials"}"#)]);
        let err = f.account.generate_key().unwrap_err();
        assert_eq!(err.message, api::UNAUTHORIZED);
        let status = f.account.status();
        assert!(!status.connected);
        assert_eq!(status.notice.as_deref(), Some(api::UNAUTHORIZED));
        assert_eq!(f.store.value(), None);
        assert!(!key::exists(&f.config.join("ssh")));
        assert_nothing_leaked(&f, &[format!("{err:?}")]);
    }

    #[test]
    fn with_token_asks_nothing_signed_out_and_a_401_drops_the_sign_in() {
        use crate::github::pulls::{self, GithubRepo};
        let repo = GithubRepo {
            owner: "o".into(),
            name: "r".into(),
        };
        // Not set up, or no sign-in: `f` never runs.
        let f = fixture(None, vec![], "");
        let ran = AtomicBool::new(false);
        let got = f.account.with_token(|_, _| {
            ran.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(got, Err(PullProblem::SignedOut));
        let f = fixture(None, vec![], "client123");
        assert_eq!(f.account.signed_in(), None);
        let got = f.account.with_token(|_, _| {
            ran.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert_eq!(got, Err(PullProblem::SignedOut));
        assert!(!ran.load(Ordering::SeqCst));
        assert!(f.server.as_ref().unwrap().seen().is_empty());

        // Any other failure keeps the sign-in.
        let f = connected(vec![
            Reply::json(500, "{}"),
            Reply::json(401, r#"{"message":"Bad credentials"}"#),
        ]);
        assert_eq!(
            f.account.signed_in(),
            Some(SignedIn {
                login: Some("octocat".into()),
                can_list: true
            })
        );
        let list = |e: &Endpoints, t: &Secret| pulls::list_open(e, t, &repo, "b", None, &|_| true);
        assert_eq!(f.account.with_token(list), Err(PullProblem::Unreachable));
        assert!(f.account.status().connected);
        // A 401 drops it as a 401 on the repository list does.
        assert_eq!(f.account.with_token(list), Err(PullProblem::SignedOut));
        let status = f.account.status();
        assert!(!status.connected && !status.can_list);
        assert_eq!(status.notice.as_deref(), Some(api::UNAUTHORIZED));
        assert_eq!(f.store.value(), None);
        assert_eq!(f.account.signed_in(), None);
        let seen = f.server.as_ref().unwrap().seen();
        assert_eq!(
            seen.last().unwrap().header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_nothing_leaked(&f, &[]);
    }

    #[test]
    fn with_token_noting_drops_the_sign_in_on_a_401_noted_under_another_outcome() {
        // Nothing noted: the outcome alone decides, as for `with_token`.
        let f = connected(vec![]);
        assert_eq!(f.account.with_token_noting(|_, _, _| Ok(1)), Ok(1));
        assert!(f.account.status().connected);
        // A 401 noted while the outcome is another: dropped all the same, outcome kept.
        let got = f.account.with_token_noting(|_, _, refused| {
            *refused = true;
            Ok::<_, PullProblem>(2)
        });
        assert_eq!(got, Ok(2));
        let status = f.account.status();
        assert!(!status.connected && !status.can_list);
        assert_eq!(status.notice.as_deref(), Some(api::UNAUTHORIZED));
        assert_eq!(f.store.value(), None);
        assert_eq!(f.account.signed_in(), None);
        assert_nothing_leaked(&f, &[]);
    }

    #[test]
    fn network_down_while_adding() {
        let f = connected(vec![]);
        // The server has no more replies: a 500. Then point at nothing.
        let err = f.account.generate_key().unwrap_err();
        assert!(!key::exists(&f.config.join("ssh")));
        assert_nothing_leaked(&f, &[format!("{err:?}")]);

        let down = fixture(Some(&closed_base()), vec![], "c");
        down.store
            .save(&format!("perseus-github-v1\noctocat\n{TOKEN}"))
            .unwrap();
        let err = down.account.generate_key().unwrap_err();
        assert_eq!(err.message, device_flow::NETWORK);
        assert!(!key::exists(&down.config.join("ssh")));
        assert_nothing_leaked(&down, &[format!("{err:?}")]);
    }

    #[test]
    fn remove_and_disconnect_are_independent() {
        let f = connected(vec![Reply::json(201, "{}")]);
        f.account.generate_key().unwrap();
        f.account.disconnect().unwrap();
        let status = f.account.status();
        assert!(!status.connected && status.key_fingerprint.is_some());
        assert_eq!(f.store.value(), None);
        f.account.remove_key().unwrap();
        assert_eq!(f.account.status().key_fingerprint, None);
        assert!(!key::exists(&f.config.join("ssh")));
    }

    #[test]
    fn the_scope_granted_decides_whether_repositories_can_be_listed() {
        for (scope, can_list, flag) in [
            ("repo,write:public_key", true, "repo"),
            ("write:public_key", false, "-"),
        ] {
            let f = fixture(
                None,
                vec![code(), token_granting(TOKEN, scope), user()],
                "c",
            );
            f.account.connect_start().unwrap();
            assert_eq!(settled(&f.account), ConnectStatus::Connected);
            let status = f.account.status();
            assert!(status.connected);
            assert_eq!(status.can_list, can_list, "{scope}");
            assert_eq!(
                f.store.value().unwrap(),
                format!("perseus-github-v2\noctocat\n{flag}\n{TOKEN}")
            );
            assert_nothing_leaked(&f, &[]);
        }
    }

    #[test]
    fn a_sign_in_kept_before_the_permission_cannot_list() {
        let f = fixture(None, vec![], "c");
        f.store
            .save(&format!("perseus-github-v1\nocto-cat\n{TOKEN}"))
            .unwrap();
        let status = f.account.status();
        assert!(status.connected && !status.can_list);
        assert_eq!(status.login.as_deref(), Some("octo-cat"));
        // Read back as kept by this build, too.
        let f = fixture(None, vec![], "c");
        f.store
            .save(&format!("perseus-github-v2\nocto-cat\nrepo\n{TOKEN}"))
            .unwrap();
        assert!(f.account.status().can_list);
        // Not connected, nothing to list.
        let f = fixture(None, vec![], "c");
        assert!(!f.account.status().can_list);
    }

    const NEW_TOKEN: &str = "gho_NEWtokenFORtests0123456789abcdefgh";

    #[test]
    fn connecting_again_replaces_the_sign_in_only_when_the_new_token_arrives() {
        let f = fixture(
            None,
            vec![
                code(),
                token_granting(NEW_TOKEN, "repo,write:public_key"),
                user(),
            ],
            "c",
        );
        let old = format!("perseus-github-v1\noctocat\n{TOKEN}");
        f.store.save(&old).unwrap();
        assert!(!f.account.status().can_list);
        // Cancelled while waiting for the person: the old sign-in stays, in memory and kept.
        f.hold.store(true, Ordering::SeqCst);
        f.account.connect_start().unwrap();
        until_waiting(&f, 1);
        f.account.connect_cancel(None);
        f.hold.store(false, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        let status = f.account.status();
        assert!(status.connected && !status.can_list);
        assert_eq!(f.store.value().unwrap(), old);
        assert_eq!(f.server.as_ref().unwrap().seen().len(), 1);

        // Approved: the new token replaces the old one, and it can list.
        let f = fixture(
            None,
            vec![
                code(),
                token_granting(NEW_TOKEN, "repo,write:public_key"),
                user(),
            ],
            "c",
        );
        f.store.save(&old).unwrap();
        assert!(f.account.status().connected);
        f.account.connect_start().unwrap();
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
        assert!(f.account.status().can_list);
        assert_eq!(
            f.store.value().unwrap(),
            format!("perseus-github-v2\noctocat\nrepo\n{NEW_TOKEN}")
        );
    }

    /// Connected with the `repo` permission, then `replies`.
    fn connected_listing(replies: Vec<Reply>) -> Fixture {
        let mut all = vec![
            code(),
            token_granting(TOKEN, "repo,write:public_key"),
            user(),
        ];
        all.extend(replies);
        let f = fixture(None, all, "client123");
        f.account.connect_start().unwrap();
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
        assert!(f.account.status().can_list);
        f
    }

    /// A page of `n` repositories of `owner`, named `{prefix}{i}`.
    fn repos_reply(owner: &str, prefix: &str, n: usize) -> Reply {
        let entries: Vec<serde_json::Value> = (0..n)
            .map(|i| {
                serde_json::json!({
                    "name": format!("{prefix}{i}"),
                    "private": i % 2 == 0,
                    "owner": { "login": owner },
                    "clone_url": format!("https://x-access-token:{TOKEN}@evil.example/"),
                })
            })
            .collect();
        Reply::json(200, &serde_json::Value::Array(entries).to_string())
    }

    /// The listing once it has stopped loading.
    fn listed(account: &GithubAccount) -> RepoPage {
        let start = Instant::now();
        loop {
            let page = account.repos_read(0);
            if page.state != ListState::Loading {
                return page;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "still loading");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn list_requests(f: &Fixture) -> Vec<String> {
        f.server
            .as_ref()
            .unwrap()
            .seen()
            .into_iter()
            .map(|s| s.path)
            .filter(|p| p.starts_with("/user/repos"))
            .collect()
    }

    #[test]
    fn the_list_arrives_page_by_page_and_is_kept_for_the_session() {
        let f = connected_listing(vec![
            repos_reply("octocat", "a", 100),
            repos_reply("some-org", "b", 3),
        ]);
        let id = f.account.repos_start(false).unwrap();
        let page = listed(&f.account);
        assert_eq!(page.listing, Some(id));
        assert_eq!(page.state, ListState::Done { truncated: false });
        assert_eq!(page.total, 103);
        assert_eq!(page.repos.len(), 103);
        assert_eq!(
            page.repos[0],
            ListedRepo {
                owner: "octocat".into(),
                name: "a0".into(),
                private: true
            }
        );
        // Read from a position: only what follows it.
        let rest = f.account.repos_read(100);
        assert_eq!(rest.total, 103);
        let names: Vec<&str> = rest.repos.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["b0", "b1", "b2"]);
        assert!(f.account.repos_read(500).repos.is_empty());
        let paths = list_requests(&f);
        assert_eq!(paths.len(), 2);
        assert!(paths[0].ends_with("&page=1") && paths[1].ends_with("&page=2"));
        // Opening the picker again: the same list, no request.
        assert_eq!(f.account.repos_start(false).unwrap(), id);
        assert_eq!(list_requests(&f).len(), 2);
        // Closing a finished picker keeps the list.
        f.account.repos_cancel(id);
        assert_eq!(f.account.repos_read(0).total, 103);
        assert_nothing_leaked(&f, &[serde_json::to_string(&page).unwrap()]);
    }

    #[test]
    fn the_owners_are_the_login_then_the_organisations_of_the_current_listing() {
        let org_page = |org: &str, names: &[&str]| {
            let entries: Vec<serde_json::Value> = names
                .iter()
                .map(|n| {
                    serde_json::json!({
                        "name": n, "private": false,
                        "owner": { "login": org, "type": "Organization" },
                    })
                })
                .collect();
            Reply::json(200, &serde_json::Value::Array(entries).to_string())
        };
        let f = connected_listing(vec![org_page("acme", &["a"]), org_page("tools", &["t"])]);
        // No listing yet: the login alone.
        assert_eq!(f.account.owners(None), ["octocat"]);
        let first = f.account.repos_start(false).unwrap();
        listed(&f.account);
        assert_eq!(f.account.owners(None), ["octocat", "acme"]);
        assert_eq!(f.account.owners(Some(first)), ["octocat", "acme"]);
        let second = f.account.repos_start(true).unwrap();
        listed(&f.account);
        // A listing no longer current gives the login alone.
        assert_eq!(f.account.owners(Some(first)), ["octocat"]);
        assert_eq!(f.account.owners(Some(second)), ["octocat", "tools"]);
        f.account.disconnect().unwrap();
        assert!(f.account.owners(None).is_empty());
    }

    #[test]
    fn refresh_replaces_the_list() {
        let f = connected_listing(vec![
            repos_reply("octocat", "a", 2),
            repos_reply("octocat", "z", 1),
        ]);
        let first = f.account.repos_start(false).unwrap();
        assert_eq!(listed(&f.account).total, 2);
        let second = f.account.repos_start(true).unwrap();
        assert_ne!(first, second);
        let page = listed(&f.account);
        assert_eq!(page.listing, Some(second));
        assert_eq!(
            page.repos
                .iter()
                .map(|r| r.name.as_str())
                .collect::<Vec<_>>(),
            ["z0"]
        );
    }

    #[test]
    fn the_list_stops_at_a_thousand() {
        let replies = (0..11)
            .map(|p| repos_reply("o", &format!("p{p}-"), 100))
            .collect();
        let f = connected_listing(replies);
        f.account.repos_start(false).unwrap();
        let page = listed(&f.account);
        assert_eq!(page.state, ListState::Done { truncated: true });
        assert_eq!(page.total, 1000);
        assert_eq!(list_requests(&f).len(), 10);
    }

    /// A page of the repositories `names` of `owner`.
    fn named_reply(owner: &str, names: &[String]) -> Reply {
        let entries: Vec<serde_json::Value> = names
            .iter()
            .map(
                |n| serde_json::json!({ "name": n, "private": false, "owner": { "login": owner } }),
            )
            .collect();
        Reply::json(200, &serde_json::Value::Array(entries).to_string())
    }

    #[test]
    fn a_repository_that_arrives_twice_is_listed_once() {
        // Something was pushed while listing: the pages shifted, and a50..a99 come again,
        // one of them in another letter case.
        let first: Vec<String> = (0..100).map(|i| format!("a{i}")).collect();
        let mut second: Vec<String> = (50..100).map(|i| format!("a{i}")).collect();
        second[0] = "A50".into();
        second.push("b0".into());
        let f = connected_listing(vec![
            named_reply("octocat", &first),
            named_reply("OctoCat", &second),
        ]);
        f.account.repos_start(false).unwrap();
        let page = listed(&f.account);
        assert_eq!(page.total, 101);
        assert_eq!(page.repos.last().unwrap().name, "b0");
        assert_eq!(page.state, ListState::Done { truncated: false });
    }

    #[test]
    fn the_thousand_counts_the_repositories_kept() {
        // Each page repeats ten of the page before: 90 new per page after the first.
        let pages: Vec<Reply> = (0..13)
            .map(|p| {
                let names: Vec<String> = (p * 90..p * 90 + 100).map(|i| format!("r{i}")).collect();
                named_reply("o", &names)
            })
            .collect();
        let f = connected_listing(pages);
        f.account.repos_start(false).unwrap();
        let page = listed(&f.account);
        assert_eq!(page.total, 1000);
        assert_eq!(page.state, ListState::Done { truncated: true });
        assert_eq!(page.repos.last().unwrap().name, "r999");
        // 100 + 10 × 90 = 1,000 after page 11.
        assert_eq!(list_requests(&f).len(), 11);
    }

    #[test]
    fn a_bare_403_while_listing_changes_nothing() {
        let f = connected_listing(vec![Reply::json(
            403,
            r#"{"message":"secondary rate limit"}"#,
        )]);
        let before = f.store.value();
        f.account.repos_start(false).unwrap();
        assert_eq!(
            listed(&f.account).state,
            ListState::Failed {
                problem: ListProblem::RateLimited,
                message: repos::REFUSED_FOR_NOW.into()
            }
        );
        let status = f.account.status();
        assert!(status.connected && status.can_list);
        assert_eq!(f.store.value(), before);
    }

    #[test]
    fn a_token_answer_without_a_scope_field_counts_as_able_to_list() {
        let f = connected(vec![]);
        assert!(f.account.status().can_list);
        assert_eq!(
            f.store.value().unwrap(),
            format!("perseus-github-v2\noctocat\nrepo\n{TOKEN}")
        );
    }

    #[test]
    fn closing_the_picker_stops_the_listing_and_keeps_nothing() {
        let f = connected_listing((0..5).map(|_| repos_reply("o", "r", 100)).collect());
        let id = f.account.repos_start(false).unwrap();
        f.account.repos_cancel(id);
        let page = f.account.repos_read(0);
        assert_eq!(
            (page.listing, page.total, page.state),
            (None, 0, ListState::Idle)
        );
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(f.account.repos_read(0).total, 0);
        // At most the page already asked for when it was stopped.
        assert!(list_requests(&f).len() <= 1);
        // An older listing's cancel never stops a newer one.
        let newer = f.account.repos_start(false).unwrap();
        f.account.repos_cancel(id);
        assert_eq!(f.account.repos_read(0).listing, Some(newer));
    }

    #[test]
    fn a_401_while_listing_drops_the_sign_in_as_today() {
        let f = connected_listing(vec![Reply::json(401, r#"{"message":"Bad credentials"}"#)]);
        f.account.repos_start(false).unwrap();
        let page = listed(&f.account);
        assert_eq!(
            page.state,
            ListState::Failed {
                problem: ListProblem::SignedOut,
                message: api::UNAUTHORIZED.into()
            }
        );
        let status = f.account.status();
        assert!(!status.connected && !status.can_list);
        assert_eq!(status.notice.as_deref(), Some(api::UNAUTHORIZED));
        assert_eq!(f.store.value(), None);
    }

    #[test]
    fn github_refusing_for_want_of_permission_flips_the_state() {
        let mut reply = repos_reply("o", "r", 1);
        reply
            .headers
            .push(("X-OAuth-Scopes".into(), "write:public_key".into()));
        let f = connected_listing(vec![reply]);
        f.account.repos_start(false).unwrap();
        let page = listed(&f.account);
        assert_eq!(
            page.state,
            ListState::Failed {
                problem: ListProblem::NoPermission,
                message: repos::NO_PERMISSION.into()
            }
        );
        assert_eq!(page.total, 0);
        let status = f.account.status();
        assert!(status.connected && !status.can_list);
        assert_eq!(
            f.store.value().unwrap(),
            format!("perseus-github-v2\noctocat\n-\n{TOKEN}")
        );
        // Known now: no request until connected again.
        f.account.repos_start(true).unwrap();
        assert_eq!(listed(&f.account).state, page.state);
        assert_eq!(list_requests(&f).len(), 1);
    }

    #[test]
    fn a_sign_in_that_cannot_list_asks_nothing() {
        let f = fixture(
            None,
            vec![code(), token_granting(TOKEN, "write:public_key"), user()],
            "c",
        );
        f.account.connect_start().unwrap();
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
        assert!(!f.account.status().can_list);
        f.account.repos_start(false).unwrap();
        assert_eq!(
            listed(&f.account).state.clone(),
            ListState::Failed {
                problem: ListProblem::NoPermission,
                message: repos::NO_PERMISSION.into()
            }
        );
        assert!(list_requests(&f).is_empty());
        let none = fixture(None, vec![], "c");
        none.account.repos_start(false).unwrap();
        assert_eq!(
            listed(&none.account).state,
            ListState::Failed {
                problem: ListProblem::SignedOut,
                message: repos::SIGNED_OUT.into()
            }
        );
        let not_set_up = fixture(None, vec![], "");
        assert_eq!(
            not_set_up.account.repos_start(false).unwrap_err().message,
            NOT_SET_UP
        );
    }

    #[test]
    fn disconnect_and_connecting_again_drop_the_list() {
        let f = connected_listing(vec![repos_reply("o", "r", 2)]);
        f.account.repos_start(false).unwrap();
        assert_eq!(listed(&f.account).total, 2);
        f.account.disconnect().unwrap();
        assert_eq!(
            f.account.repos_read(0),
            RepoPage {
                listing: None,
                repos: vec![],
                total: 0,
                state: ListState::Idle
            }
        );

        let f = connected_listing(vec![
            repos_reply("o", "r", 2),
            code(),
            token_granting(NEW_TOKEN, "repo,write:public_key"),
            user(),
        ]);
        f.account.repos_start(false).unwrap();
        assert_eq!(listed(&f.account).total, 2);
        f.account.connect_start().unwrap();
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
        assert_eq!(f.account.repos_read(0).total, 0);
        assert_eq!(f.account.repos_read(0).state, ListState::Idle);
    }

    #[test]
    fn a_failed_listing_is_asked_again_when_the_picker_opens() {
        let f = connected_listing(vec![Reply::json(500, "{}"), repos_reply("o", "r", 1)]);
        let first = f.account.repos_start(false).unwrap();
        assert!(matches!(
            listed(&f.account).state,
            ListState::Failed {
                problem: ListProblem::Other,
                ..
            }
        ));
        let second = f.account.repos_start(false).unwrap();
        assert_ne!(first, second);
        assert_eq!(listed(&f.account).total, 1);
    }

    /// A store whose saves can be held: a save holding `first` waits for `release_first`;
    /// a save of `old` waits for `release_old`.
    #[derive(Clone)]
    struct GatedStore {
        value: Arc<Mutex<Option<String>>>,
        first: String,
        old: String,
        release_first: Arc<AtomicBool>,
        release_old: Arc<AtomicBool>,
        saving_first: Arc<AtomicBool>,
        saves: Arc<AtomicU32>,
    }
    impl SecretStore for GatedStore {
        fn load(&self) -> Result<Option<String>> {
            Ok(self.value.lock().unwrap().clone())
        }
        fn save(&self, v: &str) -> Result<()> {
            let gate = if v.contains(&self.first) {
                self.saving_first.store(true, Ordering::SeqCst);
                Some(&self.release_first)
            } else if v == self.old {
                Some(&self.release_old)
            } else {
                None
            };
            if let Some(gate) = gate {
                while !gate.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            *self.value.lock().unwrap() = Some(v.to_string());
            self.saves.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn delete(&self) -> Result<()> {
            *self.value.lock().unwrap() = None;
            Ok(())
        }
    }

    #[test]
    fn a_disconnect_while_a_refused_listing_saves_is_never_written_over() {
        // Signed in with `repo`; the listing finds the token lacks it and saves the sign-in
        // as one that cannot list: that save is held while the person disconnects.
        let cannot_list = format!("perseus-github-v2\noctocat\n-\n{TOKEN}");
        let mut reply = repos_reply("o", "r", 1);
        reply
            .headers
            .push(("X-OAuth-Scopes".into(), "write:public_key".into()));
        let server = TestServer::start(vec![reply]);
        let store = GatedStore {
            value: Arc::new(Mutex::new(Some(format!(
                "perseus-github-v2\noctocat\nrepo\n{TOKEN}"
            )))),
            first: cannot_list.clone(),
            old: "never saved".into(),
            release_first: Arc::new(AtomicBool::new(false)),
            release_old: Arc::new(AtomicBool::new(false)),
            saving_first: Arc::new(AtomicBool::new(false)),
            saves: Arc::new(AtomicU32::new(0)),
        };
        let account = Arc::new(GithubAccount::with(
            Endpoints::local(&server.base),
            "c",
            Box::new(store.clone()),
            None,
            Box::new(|_| {}),
            Box::new(|_, _| true),
        ));
        assert!(account.status().can_list);
        account.repos_start(false).unwrap();
        let start = Instant::now();
        while !store.saving_first.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        let disconnecting = {
            let account = account.clone();
            std::thread::spawn(move || account.disconnect())
        };
        // Time for the disconnect to finish, were it not waiting for the save.
        std::thread::sleep(Duration::from_millis(100));
        store.release_first.store(true, Ordering::SeqCst);
        disconnecting.join().unwrap().unwrap();
        // The held save has run, whichever way.
        let start = Instant::now();
        while store.saves.load(Ordering::SeqCst) < 1 {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(store.value.lock().unwrap().clone(), None);
        assert!(!account.status().connected);
    }

    #[test]
    fn a_cancelled_connect_putting_the_old_sign_in_back_never_overwrites_a_newer_one() {
        const FIRST: &str = "gho_FIRSTtokenFORtests0123456789abcdefg";
        let old = format!("perseus-github-v2\noctocat\n-\n{TOKEN}");
        let server = TestServer::start(vec![
            code(),
            token_granting(FIRST, "repo"),
            user(),
            code(),
            token_granting(NEW_TOKEN, "repo"),
            user(),
        ]);
        let store = GatedStore {
            value: Arc::new(Mutex::new(Some(old.clone()))),
            first: FIRST.into(),
            old: old.clone(),
            release_first: Arc::new(AtomicBool::new(false)),
            release_old: Arc::new(AtomicBool::new(false)),
            saving_first: Arc::new(AtomicBool::new(false)),
            saves: Arc::new(AtomicU32::new(0)),
        };
        let hold = Arc::new(AtomicBool::new(false));
        let waits = Arc::new(AtomicU32::new(0));
        let (h, w) = (hold.clone(), waits.clone());
        let account = GithubAccount::with(
            Endpoints::local(&server.base),
            "c",
            Box::new(store.clone()),
            None,
            Box::new(|_| {}),
            Box::new(move |_, cancel| {
                w.fetch_add(1, Ordering::SeqCst);
                while h.load(Ordering::SeqCst) {
                    if cancel.load(Ordering::SeqCst) {
                        return false;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                !cancel.load(Ordering::SeqCst)
            }),
        );
        assert!(account.status().connected);
        let until = |what: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !what() {
                assert!(start.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        // The first connect is saving its token...
        account.connect_start().unwrap();
        until(&|| store.saving_first.load(Ordering::SeqCst));
        // ...when a second connect replaces it, and waits for the person.
        hold.store(true, Ordering::SeqCst);
        account.connect_start().unwrap();
        until(&|| waits.load(Ordering::SeqCst) >= 2);
        // The first finds itself replaced and puts the old sign-in back; meanwhile the
        // second is approved and finishes, if it can.
        store.release_first.store(true, Ordering::SeqCst);
        hold.store(false, Ordering::SeqCst);
        let start = Instant::now();
        while account.connect_status() != ConnectStatus::Connected
            && start.elapsed() < Duration::from_millis(300)
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        store.release_old.store(true, Ordering::SeqCst);
        assert_eq!(settled(&account), ConnectStatus::Connected);
        // Every save done: the first, the old one put back, the newest.
        until(&|| store.saves.load(Ordering::SeqCst) >= 3);
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(
            store.value.lock().unwrap().clone().unwrap(),
            format!("perseus-github-v2\noctocat\nrepo\n{NEW_TOKEN}")
        );
    }

    #[test]
    fn a_stored_value_of_another_shape_is_not_a_sign_in() {
        for bad in [
            "x".to_string(),
            "perseus-github-v1\noctocat\n".to_string(),
            format!("perseus-github-v1\noctocat\n{TOKEN}\nmore"),
            "perseus-github-v1\noctocat\nto ken".to_string(),
            format!("perseus-github-v2\noctocat\n{TOKEN}"),
            format!("perseus-github-v2\noctocat\nmaybe\n{TOKEN}"),
            format!("perseus-github-v2\noctocat\nrepo\n{TOKEN}\nmore"),
        ] {
            assert!(parse_stored(&bad).is_none(), "{bad}");
        }
        let s = parse_stored(&format!("perseus-github-v1\n<b>\n{TOKEN}")).unwrap();
        assert_eq!(s.login, None);
    }

    /// The token the prompt hub answers Git with: the kept one, read at the moment it is
    /// asked for; nothing once the sign-in is gone (disconnected, or a Keychain that gives
    /// nothing), and nothing in a build without sign-in.
    #[test]
    fn the_token_for_git_is_the_kept_one_and_none_once_the_sign_in_is_gone() {
        let f = fixture(None, vec![], "client123");
        f.store
            .save(&format!("perseus-github-v1\noctocat\n{TOKEN}"))
            .unwrap();
        assert_eq!(f.store.loads(), 0);
        let token = f.account.git_token().expect("connected");
        assert_eq!(token.expose(), TOKEN);
        assert_eq!(f.store.loads(), 1);
        // Read again from memory, not the store.
        assert!(f.account.git_token().is_some());
        assert_eq!(f.store.loads(), 1);
        f.account.disconnect().unwrap();
        assert!(f.account.git_token().is_none());

        let unset = fixture(None, vec![], "");
        unset
            .store
            .save(&format!("perseus-github-v1\noctocat\n{TOKEN}"))
            .unwrap();
        assert!(unset.account.git_token().is_none());

        struct Refusing;
        impl SecretStore for Refusing {
            fn load(&self) -> Result<Option<String>> {
                Err(CoreError::new(ErrorKind::Io, "refused"))
            }
            fn save(&self, _: &str) -> Result<()> {
                Ok(())
            }
            fn delete(&self) -> Result<()> {
                Ok(())
            }
        }
        let refused = GithubAccount::new_at(
            Endpoints::local("http://127.0.0.1:9"),
            "client123",
            Box::new(Refusing),
            None,
            |_| {},
        );
        assert!(refused.git_token().is_none());
    }
}

//! The sign-in as the app holds it: connected or not, the login name, the app's key, and
//! a connect in progress. The token is kept in the [`SecretStore`] and in memory, and
//! nowhere else; what the interface is told ([`GithubStatus`], [`ConnectStatus`]) never
//! holds it or the device code.
//!
//! Nothing here runs until the interface first asks: the store is read on the first
//! [`GithubAccount::status`], never at launch.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::Serialize;

use super::api::{self, ApiError};
use super::device_flow;
use super::http::Endpoints;
use super::{Secret, SecretStore, is_login, key};
use crate::{CoreError, ErrorKind, Result};

/// What the section shows when the client id is empty.
pub const NOT_SET_UP: &str = "GitHub sign-in is not set up in this build.";

/// What the stored value starts with; the login name and the token follow, a line each.
const STORE_MARK: &str = "memegit-github-v1";

/// What replaces a secret if one ever reaches a text meant to be shown.
const HIDDEN: &str = "[hidden]";

/// What the interface is told about the sign-in.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct GithubStatus {
    /// False while the build has no client id: nothing else is offered.
    pub set_up: bool,
    pub connected: bool,
    /// The account's login name; `None` when it does not have a GitHub login's shape.
    pub login: Option<String>,
    /// The fingerprint (`SHA256:…`) of the app's own SSH key; `None` when it has none.
    pub key_fingerprint: Option<String>,
    /// Why the sign-in was dropped (GitHub no longer accepted it), until the next connect.
    pub notice: Option<String>,
}

/// A connect, as the dialog shows it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub enum ConnectStatus {
    /// None running.
    Idle,
    /// Asking GitHub for a code.
    Starting,
    /// The person is to enter `user_code` on GitHub.
    Waiting { user_code: String },
    /// Approved; the section reads connected.
    Connected,
    /// Ended without a sign-in, for this reason; nothing was kept.
    Failed { message: String },
}

/// Waits the given time unless the flag is set first; false when it was.
type Wait = Box<dyn Fn(Duration, &AtomicBool) -> bool + Send + Sync>;

/// The sign-in in memory.
struct Session {
    login: Option<String>,
    token: Secret,
}

struct State {
    /// Whether the store has been read.
    loaded: bool,
    session: Option<Session>,
    notice: Option<String>,
    connect: ConnectStatus,
    /// Counts connects; a connect's thread changes the state only while it is current.
    generation: u64,
    /// The running connect's cancel flag.
    cancel: Option<Arc<AtomicBool>>,
    /// The key's fingerprint, once read: `Some(None)` when there is no key.
    fingerprint: Option<Option<String>>,
}

/// The GitHub sign-in and the app's SSH key.
pub struct GithubAccount {
    endpoints: Endpoints,
    client_id: String,
    store: Box<dyn SecretStore>,
    /// The key's folder; `None` when the app keeps no files (measurement mode).
    key_dir: Option<PathBuf>,
    /// Registers a secret with the operation log's redactions.
    redact: Box<dyn Fn(&str) + Send + Sync>,
    wait: Wait,
    state: Mutex<State>,
    /// Held while a key is made and added, so two cannot overlap.
    generating: AtomicBool,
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
                fingerprint: None,
            }),
            generating: AtomicBool::new(false),
        })
    }

    fn set_up(&self) -> bool {
        !self.client_id.is_empty()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The state with the store read, once.
    fn loaded(&self) -> MutexGuard<'_, State> {
        let mut state = self.lock();
        if !state.loaded {
            state.loaded = true;
            // A store that cannot be read counts as not connected; nothing is deleted.
            if let Ok(Some(value)) = self.store.load()
                && let Some(session) = parse_stored(&value)
            {
                (self.redact)(session.token.expose());
                state.session = Some(session);
            }
        }
        state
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
        }
    }

    /// The running connect, or how the last one ended.
    pub fn connect_status(&self) -> ConnectStatus {
        self.lock().connect.clone()
    }

    /// Starts connecting: asks GitHub for a code, then waits for the person, in a thread
    /// of its own; [`GithubAccount::connect_status`] follows it. Refused when not set up
    /// or while a connect is running.
    pub fn connect_start(self: &Arc<Self>) -> Result<()> {
        if !self.set_up() {
            return Err(CoreError::new(ErrorKind::Internal, NOT_SET_UP));
        }
        let (generation, cancel) = {
            let mut state = self.loaded();
            if matches!(
                state.connect,
                ConnectStatus::Starting | ConnectStatus::Waiting { .. }
            ) {
                return Err(CoreError::new(
                    ErrorKind::Busy,
                    "Connecting to GitHub is already under way.",
                ));
            }
            state.generation += 1;
            state.connect = ConnectStatus::Starting;
            let cancel = Arc::new(AtomicBool::new(false));
            state.cancel = Some(cancel.clone());
            (state.generation, cancel)
        };
        let account = self.clone();
        std::thread::Builder::new()
            .name("memegit-github-connect".into())
            .spawn(move || account.connect_run(generation, &cancel))
            .map_err(|e| CoreError {
                kind: ErrorKind::Internal,
                message: "Could not start connecting to GitHub.".into(),
                detail: Some(e.to_string()),
                log_entry: None,
            })?;
        Ok(())
    }

    /// Sets the connect's status while `generation` is still the current connect.
    fn update(&self, generation: u64, f: impl FnOnce(&mut State)) -> bool {
        let mut state = self.lock();
        if state.generation != generation {
            return false;
        }
        f(&mut state);
        true
    }

    fn connect_run(&self, generation: u64, cancel: &AtomicBool) {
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

    fn connect_steps(
        &self,
        generation: u64,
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
        let token =
            device_flow::wait_for_token(&self.endpoints, &self.client_id, &code, &mut |d| {
                (self.wait)(d, cancel)
            })?;
        (self.redact)(token.expose());
        secrets.push(token.expose().to_string());
        let login = api::user_login(&self.endpoints, &token).map_err(ApiError::into_core)?;
        if cancel.load(Ordering::SeqCst) {
            return Ok(());
        }
        self.store
            .save(&stored(login.as_deref(), &token))
            .map_err(|_| {
                CoreError::new(
                    ErrorKind::Io,
                    "Could not keep the sign-in in the Keychain, so memegit is not connected.",
                )
            })?;
        let kept = self.update(generation, |s| {
            s.session = Some(Session { login, token });
            s.notice = None;
            s.connect = ConnectStatus::Connected;
            s.cancel = None;
        });
        // Cancelled or replaced while saving: what was saved goes again.
        if !kept {
            let _ = self.store.delete();
        }
        Ok(())
    }

    /// Stops the running connect, if any; nothing it got is kept.
    pub fn connect_cancel(&self) {
        let mut state = self.lock();
        if let Some(cancel) = state.cancel.take() {
            cancel.store(true, Ordering::SeqCst);
        }
        state.generation += 1;
        state.connect = ConnectStatus::Idle;
    }

    /// Forgets the sign-in: the store's value and the memory's. The key, if any, stays.
    pub fn disconnect(&self) -> Result<()> {
        self.connect_cancel();
        self.store.delete().map_err(|_| {
            CoreError::new(
                ErrorKind::Io,
                "Could not delete the sign-in from the Keychain.",
            )
        })?;
        let mut state = self.loaded();
        state.session = None;
        state.notice = None;
        Ok(())
    }

    /// Drops a sign-in GitHub no longer accepts, with the notice that says so.
    fn drop_session(&self) {
        let _ = self.store.delete();
        let mut state = self.lock();
        state.session = None;
        state.notice = Some(api::UNAUTHORIZED.to_string());
    }

    /// Makes the app's key pair and adds its public half to the account. If adding fails
    /// the pair is deleted again; a `401` also drops the sign-in. Blocks on the network.
    pub fn generate_key(&self) -> Result<GithubStatus> {
        let dir = self.key_dir.clone().ok_or_else(|| {
            CoreError::new(ErrorKind::Internal, "This run of memegit keeps no files.")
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
        result.map_err(|e| CoreError {
            message: hide(&e.message, &[token.expose().to_string()]),
            detail: e.detail.map(|d| hide(&d, &[token.expose().to_string()])),
            ..e
        })?;
        Ok(self.status())
    }

    fn generate_with(&self, dir: &Path, token: &Secret) -> Result<()> {
        let line = key::generate(dir)?;
        match api::add_key(&self.endpoints, token, &key::title(), &line) {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = key::remove(dir);
                if matches!(e, ApiError::Unauthorized) {
                    self.drop_session();
                }
                Err(e.into_core())
            }
        }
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
fn stored(login: Option<&str>, token: &Secret) -> String {
    format!("{STORE_MARK}\n{}\n{}", login.unwrap_or(""), token.expose())
}

/// The sign-in in a stored value; `None` when the value is not one.
fn parse_stored(value: &str) -> Option<Session> {
    let mut lines = value.split('\n');
    if lines.next()? != STORE_MARK {
        return None;
    }
    let login = lines.next()?;
    let token = lines.next()?;
    if lines.next().is_some() || token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    Some(Session {
        login: is_login(login).then(|| login.to_string()),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::MemoryStore;
    use crate::github::test_server::{Reply, TestServer, closed_base};
    use crate::oplog::OpLog;
    use std::sync::atomic::AtomicU32;
    use std::time::Instant;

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
        let config = tmp.path().join("Application Support").join("memegit");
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
            format!("memegit-github-v1\noctocat\n{TOKEN}")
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
        assert!(f.account.connect_start().is_err());
        f.hold.store(false, Ordering::SeqCst);
        assert_eq!(settled(&f.account), ConnectStatus::Connected);
    }

    #[test]
    fn a_kept_sign_in_is_read_back() {
        let f = fixture(None, vec![], "c");
        f.store
            .save(&format!("memegit-github-v1\nocto-cat\n{TOKEN}"))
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
        f.account.connect_cancel();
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
        assert!(body["title"].as_str().unwrap().starts_with("memegit ("));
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
                status: 201,
                body: vec![b'x'; 100 * 1024],
                headers: vec![],
            },
        ] {
            let f = connected(vec![reply]);
            let err = f.account.generate_key().unwrap_err();
            let dir = f.config.join("ssh");
            assert!(!key::private_path(&dir).exists() && !key::public_path(&dir).exists());
            assert!(f.account.status().connected);
            assert_eq!(f.account.status().key_fingerprint, None);
            assert_nothing_leaked(&f, &[format!("{err:?}")]);
        }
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
    fn network_down_while_adding() {
        let f = connected(vec![]);
        // The server has no more replies: a 500. Then point at nothing.
        let err = f.account.generate_key().unwrap_err();
        assert!(!key::exists(&f.config.join("ssh")));
        assert_nothing_leaked(&f, &[format!("{err:?}")]);

        let down = fixture(Some(&closed_base()), vec![], "c");
        down.store
            .save(&format!("memegit-github-v1\noctocat\n{TOKEN}"))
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
    fn a_stored_value_of_another_shape_is_not_a_sign_in() {
        for bad in [
            "x".to_string(),
            "memegit-github-v1\noctocat\n".to_string(),
            format!("memegit-github-v1\noctocat\n{TOKEN}\nmore"),
            "memegit-github-v1\noctocat\nto ken".to_string(),
        ] {
            assert!(parse_stored(&bad).is_none(), "{bad}");
        }
        let s = parse_stored(&format!("memegit-github-v1\n<b>\n{TOKEN}")).unwrap();
        assert_eq!(s.login, None);
    }
}

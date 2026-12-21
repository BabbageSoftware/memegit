//! A clone from a server that asks for credentials, through the real helper and prompt
//! hub: a cancelled prompt ends the clone as `PromptRefused`; a password pasted in the
//! address is never used, so the prompt asks for it; cancelling the operation while a
//! prompt is showing withdraws the prompt and ends it as `Cancelled`. No folder is left
//! behind in any case.

#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use common::{TestRepo, http_401_server_recording};
use memegit_core::oplog::OpLog;
use memegit_core::platform::locate_git;
use memegit_core::prompt::{PromptEvent, PromptHub, PromptRequest};
use memegit_core::write::remote_ops;
use memegit_core::write::{CancelToken, EnvSource, GitRunner};
use memegit_core::{CoreError, ErrorKind, Repo};

const HELPER: &str = env!("CARGO_BIN_EXE_memegit-askpass");
const WAIT: Duration = Duration::from_secs(20);

struct Setup {
    hub: Arc<PromptHub>,
    events: Receiver<PromptEvent>,
    runner: Arc<GitRunner>,
    oplog: Arc<OpLog>,
    port: u16,
    headers: Arc<Mutex<Vec<String>>>,
    parent: PathBuf,
    // Only for its isolated, empty Git configuration: no credential helper is set.
    _config: TestRepo,
    _dir: tempfile::TempDir,
}

fn setup() -> Setup {
    let config = TestRepo::new();
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&dir.path().join("p"), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.extend(config.isolation_env());
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = Arc::new(GitRunner::new(
        locate_git().unwrap(),
        EnvSource::fixed(env),
        oplog.clone(),
        Some(HELPER.into()),
        Some(hub.clone()),
    ));
    let (port, headers) = http_401_server_recording();
    let parent = dir.path().canonicalize().unwrap();
    Setup {
        hub,
        events,
        runner,
        oplog,
        port,
        headers,
        parent,
        _config: config,
        _dir: dir,
    }
}

impl Setup {
    fn dest(&self) -> PathBuf {
        self.parent.join("repo")
    }

    /// Starts cloning `url` into [`Setup::dest`] on a thread of its own.
    fn start_clone(&self, url: String, cancel: CancelToken) -> JoinHandle<Result<Repo, CoreError>> {
        let (runner, dest) = (self.runner.clone(), self.dest());
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(remote_ops::clone(&runner, &url, &dest, |_| {}, &cancel))
        })
    }

    fn requested(&self) -> PromptRequest {
        match self.events.recv_timeout(WAIT) {
            Ok(PromptEvent::Requested(request)) => request,
            other => panic!("expected a prompt, got {other:?}"),
        }
    }
}

#[test]
fn clone_whose_password_prompt_is_cancelled_ends_as_prompt_refused() {
    let s = setup();
    let url = format!("http://127.0.0.1:{}/team/repo.git", s.port);
    let clone = s.start_clone(url, CancelToken::new());
    let asked = s.requested();
    assert!(
        asked.text.starts_with("Username for 'http://127.0.0.1:"),
        "{}",
        asked.text
    );
    s.hub.answer(asked.prompt_id, None);
    let err = clone.join().unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::PromptRefused, "{err:?}");
    assert!(!s.dest().exists());
}

/// The password in the address is removed before Git runs: Git knows the user, asks
/// for the password through the prompt, and sends the server only what was typed.
#[test]
fn a_password_in_the_url_is_asked_for_instead_of_used() {
    const SECRET: &str = "s3cr3t-0e4b";
    let s = setup();
    let url = format!(
        "http://alice:{SECRET}%40x@y:z@127.0.0.1:{}/team/repo.git",
        s.port
    );
    let clone = s.start_clone(url, CancelToken::new());
    let asked = s.requested();
    assert!(
        asked
            .text
            .starts_with("Password for 'http://alice@127.0.0.1:"),
        "{}",
        asked.text
    );
    assert!(asked.secret);
    s.hub.answer(asked.prompt_id, Some("typed-pw".into()));
    // The server refuses the typed password too, so the clone fails as it decides.
    let err = clone.join().unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        err.message.contains("Authentication failed"),
        "{}",
        err.message
    );
    assert!(!s.dest().exists());

    let headers = s.headers.lock().unwrap().join("\n");
    assert!(headers.contains("Authorization: Basic"), "{headers}");
    let typed = "YWxpY2U6dHlwZWQtcHc="; // base64 of "alice:typed-pw"
    assert!(headers.contains(typed), "{headers}");
    // Before the prompt, curl may try the user name with an empty password.
    let empty = "YWxpY2U6"; // base64 of "alice:"
    for line in headers.lines().filter(|l| l.starts_with("Authorization")) {
        let sent = line.trim_start_matches("Authorization: Basic ");
        assert!(
            sent == typed || sent == empty,
            "only the typed password is sent: {line}"
        );
    }
    let log: String = s
        .oplog
        .list()
        .into_iter()
        .map(|e| e.command + &e.output)
        .collect();
    assert!(!log.contains(SECRET) && !log.contains("y:z"), "{log}");
    assert!(!format!("{err:?}").contains(SECRET));
}

#[test]
fn cancel_while_a_prompt_is_showing_withdraws_it_and_ends_as_cancelled() {
    let s = setup();
    let url = format!("http://127.0.0.1:{}/team/repo.git", s.port);
    let cancel = CancelToken::new();
    let clone = s.start_clone(url, cancel.clone());
    let asked = s.requested();
    assert!(s.dest().join(".git").exists(), "the clone had started");
    cancel.cancel();
    match s.events.recv_timeout(WAIT) {
        Ok(PromptEvent::Withdrawn { prompt_id }) => assert_eq!(prompt_id, asked.prompt_id),
        other => panic!("expected the prompt to be withdrawn, got {other:?}"),
    }
    let err = clone.join().unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled, "{err:?}");
    assert!(!s.dest().exists());
}

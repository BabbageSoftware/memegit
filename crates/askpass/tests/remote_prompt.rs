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
use memegit_core::prompt::{
    PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation, PromptRequest,
};
use memegit_core::write::remote_ops::{self, PullMode};
use memegit_core::write::{CancelToken, EnvSource, GitRunner, RepoWriter};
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
    // Every run here talks to the local HTTP listener below.
    env.extend([common::pair(common::ALLOW_LOCAL_HTTP)]);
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

    /// Starts cloning `url` into [`Setup::dest`] as operation `op_id`.
    fn start_clone_op(
        &self,
        url: String,
        op_id: &'static str,
    ) -> JoinHandle<Result<Repo, CoreError>> {
        let (runner, dest) = (self.runner.clone(), self.dest());
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(remote_ops::clone_with_start(
                    &runner,
                    &url,
                    &dest,
                    Some(op_id),
                    |_| {},
                    |_| {},
                    &CancelToken::new(),
                ))
        })
    }

    /// A repository whose `origin` is this setup's asking server, and a fetch of it as
    /// operation `op_id` from the queue of tab `repo_id`, started on a thread.
    fn start_fetch(
        &self,
        repo_id: u32,
        op_id: &'static str,
    ) -> (TestRepo, JoinHandle<Result<(), CoreError>>) {
        let local = TestRepo::new();
        local.commit("base");
        let url = format!("http://127.0.0.1:{}/team/repo.git", self.port);
        local.git(&["remote", "add", "origin", &url]);
        let writer = RepoWriter::new(local.repo(), self.runner.clone(), repo_id);
        let fetch = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(writer.fetch_all(Some(op_id), |_| {}, &CancelToken::new()))
        });
        (local, fetch)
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

/// The prompt of a clone names the clone, its folder, and the address without the user
/// name or the password that were pasted in it.
#[test]
fn a_clone_prompt_names_its_folder_and_an_address_with_no_user_info() {
    const SECRET: &str = "s3cr3t-77a1";
    let s = setup();
    let url = format!("http://alice:{SECRET}@127.0.0.1:{}/team/repo.git", s.port);
    let clone = s.start_clone_op(url, "op-clone");
    let asked = s.requested();
    assert_eq!(
        asked.context,
        PromptContext {
            op_id: Some("op-clone".into()),
            operation: PromptOperation::Clone,
            asker: PromptAsker::Clone {
                folder: "repo".into(),
                address: format!("http://127.0.0.1:{}/team/repo.git", s.port),
            },
        }
    );
    let shown = format!("{:?}", asked.context);
    assert!(
        !shown.contains("alice") && !shown.contains(SECRET),
        "{shown}"
    );
    s.hub.answer(asked.prompt_id, None);
    assert_eq!(
        clone.join().unwrap().unwrap_err().kind,
        ErrorKind::PromptRefused
    );
}

/// The prompt of a fetch names the tab's repository and the fetch.
#[test]
fn a_fetch_prompt_names_its_repository_and_the_fetch() {
    let s = setup();
    let (local, fetch) = s.start_fetch(7, "op-fetch");
    let asked = s.requested();
    assert_eq!(
        asked.context,
        PromptContext {
            op_id: Some("op-fetch".into()),
            operation: PromptOperation::Fetch,
            asker: PromptAsker::Repository {
                id: 7,
                name: local.repo().name(),
            },
        }
    );
    s.hub.answer(asked.prompt_id, None);
    assert_eq!(
        fetch.join().unwrap().unwrap_err().kind,
        ErrorKind::PromptRefused
    );
}

/// Two operations asking at once: each prompt carries its own operation's context, in
/// the queue and when shown.
#[test]
fn prompts_of_two_concurrent_operations_carry_their_own_contexts() {
    let s = setup();
    let (local, fetch) = s.start_fetch(4, "op-fetch");
    let clone = s.start_clone_op(
        format!("http://127.0.0.1:{}/team/other.git", s.port),
        "op-clone",
    );
    let first = s.requested();
    let deadline = std::time::Instant::now() + WAIT;
    while s.hub.pending().len() < 2 {
        assert!(std::time::Instant::now() < deadline, "both operations ask");
        std::thread::sleep(Duration::from_millis(20));
    }
    let pending = s.hub.pending();
    assert_eq!(pending[0], first);
    let fetch_ctx = PromptContext {
        op_id: Some("op-fetch".into()),
        operation: PromptOperation::Fetch,
        asker: PromptAsker::Repository {
            id: 4,
            name: local.repo().name(),
        },
    };
    let clone_ctx = PromptContext {
        op_id: Some("op-clone".into()),
        operation: PromptOperation::Clone,
        asker: PromptAsker::Clone {
            folder: "repo".into(),
            address: format!("http://127.0.0.1:{}/team/other.git", s.port),
        },
    };
    let mut contexts: Vec<&PromptContext> = pending.iter().map(|p| &p.context).collect();
    contexts.sort_by_key(|c| c.operation == PromptOperation::Clone);
    assert_eq!(contexts, [&fetch_ctx, &clone_ctx]);

    s.hub.answer(first.prompt_id, None);
    let second = s.requested();
    assert_eq!(second.prompt_id, pending[1].prompt_id);
    assert_eq!(second.context, pending[1].context);
    s.hub.answer(second.prompt_id, None);
    assert_eq!(
        fetch.join().unwrap().unwrap_err().kind,
        ErrorKind::PromptRefused
    );
    assert_eq!(
        clone.join().unwrap().unwrap_err().kind,
        ErrorKind::PromptRefused
    );
}

/// A repository whose `origin` is the asking server and whose `main` tracks it, with
/// one commit.
fn tracking_repo(s: &Setup) -> TestRepo {
    let local = TestRepo::new();
    local.commit("base");
    let url = format!("http://127.0.0.1:{}/team/repo.git", s.port);
    local.git(&["remote", "add", "origin", &url]);
    local.git(&["config", "branch.main.remote", "origin"]);
    local.git(&["config", "branch.main.merge", "refs/heads/main"]);
    local
}

fn on_thread<T: Send + 'static>(
    f: impl std::future::Future<Output = T> + Send + 'static,
) -> JoinHandle<T> {
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    })
}

/// The prompt of a pull names the tab's repository and the pull.
#[test]
fn a_pull_prompt_names_its_repository_and_the_pull() {
    let s = setup();
    let local = tracking_repo(&s);
    let writer = RepoWriter::new(local.repo(), s.runner.clone(), 5);
    let pull = on_thread(async move {
        writer
            .pull(
                Some("op-pull"),
                PullMode::FfIfPossible,
                |_| {},
                &CancelToken::new(),
            )
            .await
    });
    let asked = s.requested();
    assert_eq!(
        asked.context,
        PromptContext {
            op_id: Some("op-pull".into()),
            operation: PromptOperation::Pull,
            asker: PromptAsker::Repository {
                id: 5,
                name: local.repo().name(),
            },
        }
    );
    s.hub.answer(asked.prompt_id, None);
    assert_eq!(
        pull.join().unwrap().unwrap_err().kind,
        ErrorKind::PromptRefused
    );
}

/// The prompt of a push names the tab's repository and the push.
#[test]
fn a_push_prompt_names_its_repository_and_the_push() {
    let s = setup();
    let local = tracking_repo(&s);
    let writer = RepoWriter::new(local.repo(), s.runner.clone(), 6);
    let push = on_thread(async move {
        writer
            .push(
                Some("op-push"),
                None,
                None,
                None,
                |_| {},
                &CancelToken::new(),
            )
            .await
    });
    let asked = s.requested();
    assert_eq!(
        asked.context,
        PromptContext {
            op_id: Some("op-push".into()),
            operation: PromptOperation::Push,
            asker: PromptAsker::Repository {
                id: 6,
                name: local.repo().name(),
            },
        }
    );
    s.hub.answer(asked.prompt_id, None);
    assert_eq!(
        push.join().unwrap().unwrap_err().kind,
        ErrorKind::PromptRefused
    );
}

/// A background fetch from a server that asks for a password never asks: it fails at
/// once, and the prompt hub never hears of it.
#[test]
fn a_background_fetch_never_asks_and_fails_at_once() {
    use memegit_core::write::background_fetch::BackgroundFetch;
    let s = setup();
    let local = TestRepo::new();
    local.commit("base");
    let url = format!("http://127.0.0.1:{}/team/repo.git", s.port);
    local.git(&["remote", "add", "origin", &url]);
    let writer = RepoWriter::new(local.repo(), s.runner.clone(), 8);
    let started = std::time::Instant::now();
    let outcome =
        on_thread(async move { writer.background_fetch(None, &CancelToken::new()).await })
            .join()
            .unwrap();
    let BackgroundFetch::Failed(err) = outcome else {
        panic!("expected a failure, got {outcome:?}");
    };
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(s.hub.pending().is_empty());
    assert!(s.events.try_recv().is_err(), "the prompt hub heard nothing");
}

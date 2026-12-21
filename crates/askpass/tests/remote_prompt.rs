//! A clone from a server that asks for a password, through the real helper: when the
//! person cancels the prompt, the clone ends as `PromptRefused` and leaves no folder.

#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use common::{TestRepo, http_401_server};
use memegit_core::ErrorKind;
use memegit_core::oplog::OpLog;
use memegit_core::platform::locate_git;
use memegit_core::prompt::{PromptEvent, PromptHub};
use memegit_core::write::remote_ops;
use memegit_core::write::{CancelToken, EnvSource, GitRunner};

const HELPER: &str = env!("CARGO_BIN_EXE_memegit-askpass");
const WAIT: Duration = Duration::from_secs(20);

#[test]
fn clone_whose_password_prompt_is_cancelled_ends_as_prompt_refused() {
    // Only for its isolated, empty Git configuration: no credential helper is set.
    let config = TestRepo::new();
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&dir.path().join("p"), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.extend(config.isolation_env());
    let runner = GitRunner::new(
        locate_git().unwrap(),
        EnvSource::fixed(env),
        Arc::new(OpLog::new(|_| {})),
        Some(HELPER.into()),
        Some(hub.clone()),
    );

    let port = http_401_server();
    let url = format!("http://127.0.0.1:{port}/team/repo.git");
    let parent = dir.path().canonicalize().unwrap();
    let dest = parent.join("repo");

    let answerer = {
        let hub = hub.clone();
        std::thread::spawn(move || match events.recv_timeout(WAIT) {
            Ok(PromptEvent::Requested(request)) => {
                hub.answer(request.prompt_id, None);
                request.text
            }
            other => panic!("expected a prompt, got {other:?}"),
        })
    };
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(remote_ops::clone(
            &runner,
            &url,
            &dest,
            |_| {},
            &CancelToken::new(),
        ));

    let asked = answerer.join().unwrap();
    assert!(
        asked.starts_with("Username for 'http://127.0.0.1:"),
        "{asked}"
    );
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::PromptRefused, "{err:?}");
    assert!(!dest.exists());
}

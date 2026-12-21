//! The real helper between Git and the prompt hub: answers reach Git, refusals and
//! shutdowns end the helper with exit 1, and secrets stay out of the log.

#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use common::TestRepo;
use memegit_core::ErrorKind;
use memegit_core::oplog::OpLog;
use memegit_core::platform::locate_git;
use memegit_core::prompt::{
    PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation, PromptRequest,
};
use memegit_core::write::{CancelToken, EnvSource, GitCmd, GitRunner, RepoWriter};

const HELPER: &str = env!("CARGO_BIN_EXE_memegit-askpass");
const WAIT: Duration = Duration::from_secs(20);

const PASSWORD: &str = "pw-7f3a9c-not-in-any-log";

/// The context the tests' tokens carry: a run with no operation in repository 1.
fn context() -> PromptContext {
    PromptContext {
        op_id: None,
        operation: PromptOperation::OtherGitCommand,
        asker: PromptAsker::Repository {
            id: 1,
            name: "repo".into(),
        },
    }
}

struct Setup {
    repo: TestRepo,
    hub: Arc<PromptHub>,
    events: Receiver<PromptEvent>,
    oplog: Arc<OpLog>,
    writer: Arc<RepoWriter>,
    _dir: tempfile::TempDir,
}

fn setup() -> Setup {
    let repo = TestRepo::new();
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&dir.path().join("p"), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.extend(repo.isolation_env());
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(
        locate_git().unwrap(),
        EnvSource::fixed(env),
        oplog.clone(),
        Some(HELPER.into()),
        Some(hub.clone()),
    );
    let writer = Arc::new(RepoWriter::new(repo.repo(), Arc::new(runner), 1));
    Setup {
        repo,
        hub,
        events,
        oplog,
        writer,
        _dir: dir,
    }
}

impl Setup {
    fn requested(&self) -> PromptRequest {
        match self.events.recv_timeout(WAIT).expect("a prompt event") {
            PromptEvent::Requested(r) => r,
            other => panic!("expected a request, got {other:?}"),
        }
    }
}

/// `git credential fill` for https://example.com with no credential helper, so Git
/// asks for both the username and the password through the helper.
fn credential_fill() -> GitCmd {
    let mut cmd = GitCmd::new(["-c", "credential.helper=", "credential", "fill"]);
    cmd.stdin = Some(b"protocol=https\nhost=example.com\n\n".to_vec());
    cmd
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

/// Runs the helper directly with `env`, as Git would.
fn helper(env: &[(&str, &str)]) -> std::process::Child {
    let mut cmd = Command::new(HELPER);
    cmd.arg("Password for 'https://example.com': ")
        .env_remove("MEMEGIT_ASKPASS_SOCK")
        .env_remove("MEMEGIT_ASKPASS_TOKEN")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd.spawn().unwrap()
}

fn finished(child: std::process::Child) -> Output {
    let pid = child.id();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    rx.recv_timeout(WAIT)
        .unwrap_or_else(|_| panic!("helper {pid} did not exit"))
        .unwrap()
}

fn assert_failed_silently(out: &Output) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "stdout: {:?}", out.stdout);
    assert!(out.stderr.is_empty(), "stderr: {:?}", out.stderr);
}

#[test]
fn helper_round_trip_returns_the_answer() {
    let s = setup();
    let writer = s.writer.clone();
    let mut cmd = credential_fill();
    cmd.extra_env = s.repo.isolation_env();
    let run = std::thread::spawn(move || block_on(writer.run(cmd)));

    let user = s.requested();
    assert!(
        user.text.starts_with("Username for 'https://example.com'"),
        "{}",
        user.text
    );
    assert!(!user.secret);
    s.hub.answer(user.prompt_id, Some("alice".into()));
    let pass = s.requested();
    assert!(
        pass.text
            .starts_with("Password for 'https://alice@example.com'"),
        "{}",
        pass.text
    );
    assert!(pass.secret);
    s.hub.answer(pass.prompt_id, Some(PASSWORD.into()));

    let out = run.join().unwrap().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("username=alice\n"), "{stdout}");
    assert!(
        stdout.contains(&format!("password={PASSWORD}\n")),
        "{stdout}"
    );
}

#[test]
fn answers_are_never_written_to_the_operation_log() {
    let s = setup();
    let writer = s.writer.clone();
    let mut cmd = credential_fill();
    cmd.extra_env = s.repo.isolation_env();
    let lines = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = lines.clone();
    cmd.on_stderr_line = Some(Box::new(move |l| sink.lock().unwrap().push(l.into())));
    let run = std::thread::spawn(move || block_on(writer.run(cmd)));
    let user = s.requested();
    s.hub.answer(user.prompt_id, Some("alice".into()));
    let pass = s.requested();
    s.hub.answer(pass.prompt_id, Some(PASSWORD.into()));
    run.join().unwrap().unwrap();

    let entries = s.oplog.list();
    assert!(!entries.is_empty());
    for entry in &entries {
        assert!(!entry.command.contains(PASSWORD), "{entry:?}");
        assert!(!entry.output.contains(PASSWORD), "{entry:?}");
    }
    assert!(
        entries
            .iter()
            .any(|e| e.output.contains("password=[redacted]"))
    );
    assert!(lines.lock().unwrap().iter().all(|l| !l.contains(PASSWORD)));
    // A failing command that echoes it is redacted in the error too.
    let mut echo = GitCmd::new(["-c", &format!("x.y={PASSWORD}"), "config", "--bogus"]);
    echo.extra_env = s.repo.isolation_env();
    let err = block_on(s.writer.run(echo)).unwrap_err();
    assert!(!err.message.contains(PASSWORD) && !err.detail.unwrap_or_default().contains(PASSWORD));
}

#[test]
fn cancelled_prompt_fails_the_operation_as_prompt_refused_and_frees_the_queue() {
    let s = setup();
    let writer = s.writer.clone();
    let mut cmd = credential_fill();
    cmd.extra_env = s.repo.isolation_env();
    let run = std::thread::spawn(move || block_on(writer.run(cmd)));
    let user = s.requested();
    s.hub.answer(user.prompt_id, None);
    let err = run.join().unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::PromptRefused, "{err:?}");

    let started = Instant::now();
    let mut next = GitCmd::new(["status", "--porcelain"]);
    next.extra_env = s.repo.isolation_env();
    block_on(s.writer.run(next)).unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn cancelling_the_operation_withdraws_its_prompt() {
    let s = setup();
    let writer = s.writer.clone();
    let mut cmd = credential_fill();
    cmd.extra_env = s.repo.isolation_env();
    let cancel = CancelToken::new();
    let stop = cancel.clone();
    let run = std::thread::spawn(move || block_on(writer.run_cancellable(cmd, &stop)));
    let user = s.requested();
    cancel.cancel();
    let err = run.join().unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    match s.events.recv_timeout(WAIT).unwrap() {
        PromptEvent::Withdrawn { prompt_id } => assert_eq!(prompt_id, user.prompt_id),
        other => panic!("expected a withdrawal, got {other:?}"),
    }
}

#[test]
fn hub_shutdown_with_a_pending_prompt_unblocks_the_helper_with_exit_1() {
    let s = setup();
    let token = s.hub.issue_token(context());
    let sock = s.hub.socket_path().to_string_lossy().into_owned();
    let child = helper(&[
        ("MEMEGIT_ASKPASS_SOCK", &sock),
        ("MEMEGIT_ASKPASS_TOKEN", token.value()),
    ]);
    s.requested();
    s.hub.shutdown();
    let out = finished(child);
    assert_failed_silently(&out);
}

#[test]
fn helper_prints_only_the_answer() {
    let s = setup();
    let token = s.hub.issue_token(context());
    let sock = s.hub.socket_path().to_string_lossy().into_owned();
    let child = helper(&[
        ("MEMEGIT_ASKPASS_SOCK", &sock),
        ("MEMEGIT_ASKPASS_TOKEN", token.value()),
    ]);
    let request = s.requested();
    s.hub.answer(request.prompt_id, Some(PASSWORD.into()));
    let out = finished(child);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(out.stdout, format!("{PASSWORD}\n").as_bytes());
    assert!(out.stderr.is_empty(), "the helper writes nothing else");
}

#[test]
fn helper_exits_1_with_nothing_on_stdout_on_every_failure() {
    let s = setup();
    let token = s.hub.issue_token(context());
    let sock = s.hub.socket_path().to_string_lossy().into_owned();
    let missing = Path::new(&sock).with_file_name("missing.sock");
    let missing = missing.to_string_lossy();
    for env in [
        vec![],
        vec![("MEMEGIT_ASKPASS_SOCK", sock.as_str())],
        vec![("MEMEGIT_ASKPASS_TOKEN", token.value())],
        vec![
            ("MEMEGIT_ASKPASS_SOCK", &*missing),
            ("MEMEGIT_ASKPASS_TOKEN", token.value()),
        ],
        vec![
            ("MEMEGIT_ASKPASS_SOCK", sock.as_str()),
            ("MEMEGIT_ASKPASS_TOKEN", "nope"),
        ],
    ] {
        assert_failed_silently(&finished(helper(&env)));
    }
    assert!(s.events.recv_timeout(Duration::from_millis(300)).is_err());

    // Cancelled by the person.
    let child = helper(&[
        ("MEMEGIT_ASKPASS_SOCK", &sock),
        ("MEMEGIT_ASKPASS_TOKEN", token.value()),
    ]);
    let request = s.requested();
    s.hub.answer(request.prompt_id, None);
    assert_failed_silently(&finished(child));

    // An answer Git would misread is refused rather than printed. A new
    // operation's token: the cancelled one raises no more prompts.
    let fresh = s.hub.issue_token(context());
    let child = helper(&[
        ("MEMEGIT_ASKPASS_SOCK", &sock),
        ("MEMEGIT_ASKPASS_TOKEN", fresh.value()),
    ]);
    let request = s.requested();
    s.hub.answer(request.prompt_id, Some("two\nlines".into()));
    assert_failed_silently(&finished(child));
}

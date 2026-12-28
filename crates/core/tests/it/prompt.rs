//! The prompt hub seen from a client that speaks its protocol directly: who may
//! raise a prompt, what the interface is told, and how answers come back.

use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::Duration;

use perseus_core::ErrorKind;
use perseus_core::oplog::OpLog;
use perseus_core::platform::{locate_git, prompt_connect, prompt_listen};
use perseus_core::prompt::{
    PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation, PromptRequest, read_frame,
    write_frame,
};
use perseus_core::write::{EnvSource, GitRunner};

/// How long a test waits for something that should happen.
const WAIT: Duration = Duration::from_secs(10);
/// How long a test waits to be sure something does not happen.
const QUIET: Duration = Duration::from_millis(300);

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

struct Hub {
    hub: Arc<PromptHub>,
    events: Receiver<PromptEvent>,
    _dir: tempfile::TempDir,
}

fn hub() -> Hub {
    hub_with_timeout(perseus_core::prompt::PROMPT_TIMEOUT)
}

fn hub_with_timeout(timeout: Duration) -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start_with_timeout(&dir.path().join("p"), timeout, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    Hub {
        hub,
        events,
        _dir: dir,
    }
}

impl Hub {
    fn requested(&self) -> PromptRequest {
        match self.events.recv_timeout(WAIT).expect("a prompt event") {
            PromptEvent::Requested(r) => r,
            other => panic!("expected a request, got {other:?}"),
        }
    }

    fn withdrawn(&self) -> u64 {
        match self.events.recv_timeout(WAIT).expect("a prompt event") {
            PromptEvent::Withdrawn { prompt_id } => prompt_id,
            other => panic!("expected a withdrawal, got {other:?}"),
        }
    }

    fn assert_quiet(&self) {
        if let Ok(e) = self.events.recv_timeout(QUIET) {
            panic!("unexpected prompt event {e:?}");
        }
    }

    /// Asks on a thread of its own, as a helper would.
    fn ask(&self, token: &str, text: &str) -> JoinHandle<io::Result<Option<String>>> {
        let path = self.hub.socket_path().to_path_buf();
        let (token, text) = (token.to_string(), text.to_string());
        std::thread::spawn(move || ask(&path, token.as_bytes(), text.as_bytes()))
    }
}

/// Sends `token` and `text` as a helper does. `Some(answer)`, or `None` when the hub
/// closed the connection without one.
fn ask(path: &Path, token: &[u8], text: &[u8]) -> io::Result<Option<String>> {
    let mut stream = prompt_connect(path)?;
    stream.set_timeout(Some(WAIT))?;
    write_frame(&mut stream, token)?;
    write_frame(&mut stream, text)?;
    match read_frame(&mut stream) {
        Ok(answer) => Ok(Some(String::from_utf8(answer).unwrap())),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(None),
        Err(e) => Err(e),
    }
}

fn joined(h: JoinHandle<io::Result<Option<String>>>) -> Option<String> {
    h.join().unwrap().unwrap()
}

#[test]
fn username_prompt_is_not_secret_and_password_prompt_is() {
    let h = hub();
    let token = h.hub.issue_token(context());
    for (text, secret) in [
        ("Username for 'https://example.com': ", false),
        ("username: ", false),
        ("USERNAME for x", false),
        ("Password for 'https://alice@example.com': ", true),
        ("Enter passphrase for key '/home/a/.ssh/id_ed25519': ", true),
        (
            "The authenticity of host 'h' can't be established.\n\
             Are you sure you want to continue connecting (yes/no/[fingerprint])? ",
            false,
        ),
    ] {
        let asked = h.ask(token.value(), text);
        let request = h.requested();
        assert_eq!(request.secret, secret, "{text:?}");
        h.hub.answer(request.prompt_id, Some("reply".into()));
        assert_eq!(joined(asked).as_deref(), Some("reply"));
    }
}

#[test]
fn unknown_token_is_refused_and_no_request_is_raised() {
    let h = hub();
    let real = h.hub.issue_token(context());
    let mut wrong = real.value().to_string();
    let last = wrong.pop().unwrap();
    wrong.push(if last == '0' { '1' } else { '0' });
    for token in [
        wrong.as_bytes(),
        b"",
        &[0xff; 2000],
        &real.value().as_bytes()[..8],
    ] {
        let path = h.hub.socket_path();
        assert_eq!(ask(path, token, b"Password: ").unwrap(), None);
    }
    h.assert_quiet();
    assert!(!real.refused());
}

#[test]
fn a_token_cannot_be_used_after_its_operation_ends() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let value = token.value().to_string();
    drop(token);
    assert_eq!(joined(h.ask(&value, "Password: ")), None);
    h.assert_quiet();
}

// Unix modes; on Windows the pipe's DACL is read back in `platform/windows/pipe.rs`.
#[test]
#[cfg(unix)]
fn socket_is_owner_only() {
    let h = hub();
    let socket = h.hub.socket_path();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(socket), 0o600);
    assert_eq!(mode(socket.parent().unwrap()), 0o700);
}

// Unix modes; on Windows the repair of a looser folder is tested in `platform/windows/acl.rs`.
#[test]
#[cfg(unix)]
fn an_existing_folder_is_made_owner_only() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("p");
    std::fs::create_dir(&folder).unwrap();
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let hub = PromptHub::start(&folder, |_| {}).unwrap();
    let mode = std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    drop(hub);
}

#[test]
fn a_prompt_unanswered_for_five_minutes_is_cancelled() {
    let h = hub_with_timeout(Duration::from_millis(200));
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    assert_eq!(h.withdrawn(), request.prompt_id);
    assert_eq!(joined(asked), None);
    assert!(token.refused());
    // A late answer changes nothing.
    h.hub.answer(request.prompt_id, Some("late".into()));
    h.assert_quiet();
}

#[test]
fn prompts_are_shown_one_at_a_time() {
    let h = hub();
    let (a, b) = (h.hub.issue_token(context()), h.hub.issue_token(context()));
    let first = h.ask(a.value(), "Password for a: ");
    let request_a = h.requested();
    let second = h.ask(b.value(), "Password for b: ");
    h.assert_quiet();
    h.hub.answer(request_a.prompt_id, Some("pa".into()));
    let request_b = h.requested();
    assert_ne!(request_a.prompt_id, request_b.prompt_id);
    assert!(request_b.text.contains("for b"));
    h.hub.answer(request_b.prompt_id, Some("pb".into()));
    assert_eq!(joined(first).as_deref(), Some("pa"));
    assert_eq!(joined(second).as_deref(), Some("pb"));
}

#[test]
fn a_prompt_carries_the_context_of_its_token_and_pending_lists_waiting_prompts_oldest_first() {
    let h = hub();
    let fetch = PromptContext {
        op_id: Some("op-a".into()),
        operation: PromptOperation::Fetch,
        asker: PromptAsker::Repository {
            id: 3,
            name: "app".into(),
        },
    };
    let (a, b, c) = (
        h.hub.issue_token(fetch.clone()),
        h.hub.issue_token(context()),
        h.hub.issue_token(context()),
    );
    assert!(h.hub.pending().is_empty());
    let first = h.ask(a.value(), "Password for a: ");
    let request_a = h.requested();
    assert_eq!(request_a.context, fetch);
    let wait_for = |n: usize| {
        let deadline = std::time::Instant::now() + WAIT;
        while h.hub.pending().len() < n {
            assert!(std::time::Instant::now() < deadline, "{n} prompts wait");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // One after the other, so their order is known.
    let second = h.ask(b.value(), "Password for b: ");
    wait_for(2);
    let third = h.ask(c.value(), "Password for c: ");
    wait_for(3);
    let pending = h.hub.pending();
    assert_eq!(pending[0], request_a);
    assert!(pending[1].text.contains("for b") && pending[2].text.contains("for c"));
    assert_eq!(pending[1].context, context());
    let (id_b, id_c) = (pending[1].prompt_id, pending[2].prompt_id);

    // Answered: gone from the list.
    h.hub.answer(request_a.prompt_id, Some("pa".into()));
    assert_eq!(joined(first).as_deref(), Some("pa"));
    assert_eq!(h.requested().prompt_id, id_b);
    // Withdrawn before it was shown (its operation ended): gone, and said so.
    drop(c);
    assert_eq!(h.withdrawn(), id_c);
    assert_eq!(joined(third), None);
    let ids: Vec<u64> = h.hub.pending().iter().map(|p| p.prompt_id).collect();
    assert_eq!(ids, [id_b]);
    h.hub.answer(id_b, None);
    assert_eq!(joined(second), None);
    assert!(h.hub.pending().is_empty());
}

#[test]
fn cancelling_a_prompt_refuses_it_and_marks_the_token() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    h.hub.answer(request.prompt_id, None);
    assert_eq!(joined(asked), None);
    assert!(token.refused());
}

#[test]
fn ending_the_operation_withdraws_its_pending_prompt() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let other = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    let queued = h.ask(other.value(), "Username: ");
    h.assert_quiet();
    drop(token);
    assert_eq!(h.withdrawn(), request.prompt_id);
    assert_eq!(joined(asked), None);
    // The next prompt in line is shown at once.
    let next = h.requested();
    assert!(!next.secret);
    h.hub.answer(next.prompt_id, Some("bob".into()));
    assert_eq!(joined(queued).as_deref(), Some("bob"));
}

#[test]
fn an_answer_for_a_prompt_that_is_not_pending_is_ignored() {
    let h = hub();
    h.hub.answer(12345, Some("x".into()));
    h.hub.answer(0, None);
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    h.hub.answer(request.prompt_id + 1, Some("wrong".into()));
    h.assert_quiet();
    h.hub.answer(request.prompt_id, Some("right".into()));
    assert_eq!(joined(asked).as_deref(), Some("right"));
    assert!(!token.refused());
}

#[test]
fn prompt_text_is_capped_and_stripped_of_control_characters() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let text = format!(
        "\x1b[31mPass\x1b]0;title\x07word\x1b[0m for \u{202e}evil\u{2066}\t\u{9b}2Jx: {}",
        "a".repeat(5000)
    );
    let asked = h.ask(token.value(), &text);
    let request = h.requested();
    assert!(
        request.text.starts_with("Password for evilx: aaa"),
        "{:?}",
        &request.text[..40]
    );
    assert_eq!(request.text.chars().count(), 1000);
    assert!(request.secret);
    let bidi = [
        '\u{202a}', '\u{202b}', '\u{202c}', '\u{202d}', '\u{202e}', '\u{2066}', '\u{2067}',
        '\u{2068}', '\u{2069}', '\u{200e}', '\u{200f}', '\u{61c}',
    ];
    assert!(
        !request
            .text
            .chars()
            .any(|c| (c.is_control() && c != '\n') || bidi.contains(&c))
    );
    h.hub.answer(request.prompt_id, None);
    joined(asked);
}

#[test]
fn line_breaks_in_prompt_text_survive() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "line one\r\nline two (yes/no)? ");
    let request = h.requested();
    assert_eq!(request.text, "line one\nline two (yes/no)? ");
    assert!(!request.secret);
    h.hub.answer(request.prompt_id, None);
    joined(asked);
}

#[test]
fn oversized_or_malformed_frames_close_the_connection() {
    use std::io::{Read, Write};
    let h = hub();
    let token = h.hub.issue_token(context());
    let closed = |bytes: &[u8]| {
        let mut stream = prompt_connect(h.hub.socket_path()).unwrap();
        stream.set_timeout(Some(WAIT)).unwrap();
        // The hub may close before reading everything; a failed write is fine.
        let _ = stream.write_all(bytes);
        let mut rest = Vec::new();
        let read = stream.read_to_end(&mut rest);
        assert!(read.is_err() || rest.is_empty(), "the hub replied {rest:?}");
    };
    // A token frame announcing 64 KiB + 1 bytes.
    closed(&(64 * 1024 + 1u32).to_be_bytes());
    // A valid token, then a text frame that is too long.
    let mut msg = (token.value().len() as u32).to_be_bytes().to_vec();
    msg.extend_from_slice(token.value().as_bytes());
    msg.extend_from_slice(&u32::MAX.to_be_bytes());
    closed(&msg);
    // A frame cut short by a helper that went away.
    let mut stream = prompt_connect(h.hub.socket_path()).unwrap();
    stream.write_all(&[0, 0, 0, 9, b'a']).unwrap();
    drop(stream);
    h.assert_quiet();
    // Text that is not UTF-8 is not a reason to refuse; it is shown replaced.
    let asked = std::thread::spawn({
        let path = h.hub.socket_path().to_path_buf();
        let token = token.value().to_string();
        move || ask(&path, token.as_bytes(), b"Pass\xffword: ")
    });
    let request = h.requested();
    assert!(request.text.starts_with("Pass"));
    h.hub.answer(request.prompt_id, None);
    joined(asked);
}

// A socket path's length limit; a Windows pipe name is made by the core and does not depend on
// the folder (its twin is below).
#[test]
#[cfg(unix)]
fn start_fails_clearly_when_the_socket_path_is_too_long() {
    let dir = tempfile::tempdir().unwrap();
    let long = dir.path().join("d".repeat(120));
    let err = PromptHub::start(&long, |_| {}).err().expect("too long");
    assert_eq!(err.kind, ErrorKind::Io);
    assert!(err.message.contains("too long"), "{}", err.message);
}

// A socket file left behind; a Windows pipe name leaves nothing behind (its twin is below).
#[test]
#[cfg(unix)]
fn a_stale_socket_file_does_not_stop_the_hub() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("p");
    let first = PromptHub::start(&folder, |_| {}).unwrap();
    let socket: PathBuf = first.socket_path().to_path_buf();
    first.shutdown();
    // A crashed run leaves its socket behind, with nobody listening.
    drop(prompt_listen(&socket).unwrap());
    assert!(socket.exists());

    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&folder, move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let token = hub.issue_token(context());
    let asked = {
        let path = hub.socket_path().to_path_buf();
        let token = token.value().to_string();
        std::thread::spawn(move || ask(&path, token.as_bytes(), b"Password: "))
    };
    let PromptEvent::Requested(request) = events.recv_timeout(WAIT).unwrap() else {
        panic!("expected a request");
    };
    hub.answer(request.prompt_id, Some("ok".into()));
    assert_eq!(joined(asked).as_deref(), Some("ok"));
}

#[test]
#[cfg(windows)]
fn listening_fails_clearly_when_the_endpoint_is_not_a_local_pipe_name() {
    for name in [
        r"\\server\pipe\perseus-0123",
        r"C:\temp\askpass.sock",
        r"\\.\pipe\a.b",
    ] {
        let err = prompt_listen(&PathBuf::from(name)).err().expect(name);
        assert_eq!(err.kind, ErrorKind::Io);
        assert_eq!(err.message, "Could not listen for credential prompts.");
    }
}

#[test]
#[cfg(windows)]
fn a_pipe_name_in_use_cannot_be_listened_on_again() {
    let dir = tempfile::tempdir().unwrap();
    let hub = PromptHub::start(&dir.path().join("p"), |_| {}).unwrap();
    let err = prompt_listen(hub.socket_path()).err().expect("in use");
    assert_eq!(err.kind, ErrorKind::Io);
    assert_eq!(err.message, "Could not listen for credential prompts.");
}

#[test]
fn shutdown_answers_every_pending_prompt_with_a_refusal() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    h.requested();
    h.hub.shutdown();
    assert_eq!(joined(asked), None);
    assert!(!h.hub.socket_path().exists(), "the socket is removed");
    // Nothing is accepted after shutdown.
    assert!(ask(h.hub.socket_path(), token.value().as_bytes(), b"x").is_err());
}

#[test]
fn secret_answers_are_registered_for_redaction_before_delivery() {
    let h = hub();
    let oplog = Arc::new(OpLog::new(|_| {}));
    let env = EnvSource::fixed([("GIT_ALLOW_PROTOCOL".to_string(), "file".to_string())].into());
    let _runner = GitRunner::new(
        locate_git().unwrap(),
        env,
        oplog.clone(),
        None,
        Some(h.hub.clone()),
    );
    let token = h.hub.issue_token(context());

    let asked = h.ask(token.value(), "Username: ");
    let request = h.requested();
    h.hub.answer(request.prompt_id, Some("alice-user".into()));
    joined(asked);
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    h.hub
        .answer(request.prompt_id, Some("hunter2-secret".into()));
    joined(asked);

    let shown = oplog.redact("alice-user hunter2-secret");
    assert_eq!(shown, "alice-user [redacted]");
}

#[test]
fn tokens_are_long_random_and_distinct() {
    let h = hub();
    let a = h.hub.issue_token(context());
    let b = h.hub.issue_token(context());
    assert!(a.value().len() >= 43, "{}", a.value().len());
    assert_ne!(a.value(), b.value());
}

#[test]
fn after_a_cancel_the_same_operation_raises_no_new_prompt() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    h.hub.answer(request.prompt_id, None);
    assert_eq!(joined(asked), None);
    // SSH retries after a failed askpass: the retry is refused without a prompt.
    assert_eq!(joined(h.ask(token.value(), "Password: ")), None);
    h.assert_quiet();
}

#[test]
fn after_a_timeout_the_same_operation_raises_no_new_prompt() {
    let h = hub_with_timeout(Duration::from_millis(200));
    let token = h.hub.issue_token(context());
    let asked = h.ask(token.value(), "Password: ");
    let request = h.requested();
    assert_eq!(h.withdrawn(), request.prompt_id);
    assert_eq!(joined(asked), None);
    assert_eq!(joined(h.ask(token.value(), "Password: ")), None);
    h.assert_quiet();
}

/// Cancelling a prompt withdraws the prompts its operation has queued, so the person
/// is not asked again by the operation they just cancelled; another operation's prompt is
/// shown next.
#[test]
fn cancelling_a_prompt_withdraws_the_queued_prompts_of_the_same_operation() {
    let h = hub();
    let one = h.hub.issue_token(context());
    let other = h.hub.issue_token(context());
    let first = h.ask(one.value(), "Password: ");
    let shown = h.requested();
    let second = h.ask(one.value(), "Password again: ");
    // Queued behind the shown prompt: listed, not shown.
    let deadline = std::time::Instant::now() + WAIT;
    while h.hub.pending().len() < 2 {
        assert!(std::time::Instant::now() < deadline, "second prompt queued");
        std::thread::sleep(Duration::from_millis(10));
    }
    let queued = h.hub.pending()[1].prompt_id;
    let third = h.ask(other.value(), "Username: ");
    while h.hub.pending().len() < 3 {
        assert!(std::time::Instant::now() < deadline, "third prompt queued");
        std::thread::sleep(Duration::from_millis(10));
    }

    h.hub.answer(shown.prompt_id, None);

    assert_eq!(h.withdrawn(), queued);
    let next = h.requested();
    assert_eq!(next.text, "Username: ");
    assert_eq!(joined(first), None);
    assert_eq!(joined(second), None);
    h.hub.answer(next.prompt_id, Some("me".into()));
    assert_eq!(joined(third).as_deref(), Some("me"));
    assert!(one.refused());
    assert!(!other.refused());
}

/// A queued prompt's time to be answered starts when it is shown, not when it
/// arrived.
#[test]
fn a_queued_prompt_s_time_starts_when_it_is_shown() {
    let h = hub_with_timeout(Duration::from_millis(600));
    let one = h.hub.issue_token(context());
    let two = h.hub.issue_token(context());
    let first = h.ask(one.value(), "Password: ");
    let shown = h.requested();
    let second = h.ask(two.value(), "Username: ");
    let deadline = std::time::Instant::now() + WAIT;
    while h.hub.pending().len() < 2 {
        assert!(std::time::Instant::now() < deadline, "second prompt queued");
        std::thread::sleep(Duration::from_millis(10));
    }
    // Most of the second prompt's time passes while it waits behind the first.
    std::thread::sleep(Duration::from_millis(450));
    h.hub.answer(shown.prompt_id, Some("pw".into()));
    assert_eq!(joined(first).as_deref(), Some("pw"));
    let next = h.requested();
    let shown_at = std::time::Instant::now();
    // Still there well after its arrival plus the timeout.
    std::thread::sleep(Duration::from_millis(350));
    h.hub.answer(next.prompt_id, Some("me".into()));
    assert_eq!(joined(second).as_deref(), Some("me"));
    assert!(shown_at.elapsed() < Duration::from_millis(600));
    assert!(!two.refused());
}

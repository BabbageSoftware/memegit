//! The prompt hub answering a run marked "sign-in", seen from a client that speaks its
//! protocol directly: only the run's first question, only when it is byte for byte Git's
//! password question for `https://x-access-token@github.com`, and only while the sign-in
//! source gives a token; never a dialog, never an event, either way. Tokens here are
//! made-up strings.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use memegit_core::github::Secret;
use memegit_core::platform::prompt_connect;
use memegit_core::prompt::{
    PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation, SIGN_IN_QUESTION,
    read_frame, write_frame,
};

const WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_millis(300);

/// A made-up token: in no test does it reach anything but the client's one answer.
const TOKEN: &str = "gho_madeUpSignInToken0123456789abcdef";

fn context() -> PromptContext {
    PromptContext {
        op_id: Some("op-1".into()),
        operation: PromptOperation::Fetch,
        asker: PromptAsker::Repository {
            id: 1,
            name: "repo".into(),
        },
    }
}

struct Hub {
    hub: Arc<PromptHub>,
    events: Receiver<PromptEvent>,
    /// What the sign-in source gives; `false`: nothing (disconnected, the Keychain refused).
    connected: Arc<AtomicBool>,
    /// How many times the source was asked.
    asked: Arc<Mutex<u32>>,
    _dir: tempfile::TempDir,
}

fn hub() -> Hub {
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&dir.path().join("p"), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let connected = Arc::new(AtomicBool::new(true));
    let asked = Arc::new(Mutex::new(0));
    let (c, a) = (connected.clone(), asked.clone());
    hub.use_sign_in(move || {
        *a.lock().unwrap() += 1;
        c.load(Ordering::SeqCst)
            .then(|| Secret::new(TOKEN.to_string()))
    });
    Hub {
        hub,
        events,
        connected,
        asked,
        _dir: dir,
    }
}

impl Hub {
    /// No event at all, and nothing pending: no dialog was raised.
    fn assert_no_dialog(&self) {
        if let Ok(e) = self.events.recv_timeout(QUIET) {
            panic!("unexpected prompt event {e:?}");
        }
        assert!(self.hub.pending().is_empty());
    }

    fn asked(&self) -> u32 {
        *self.asked.lock().unwrap()
    }
}

/// Sends `token` and `text` as the helper does: `Some(answer)`, or `None` when the hub
/// closed the connection without one.
fn ask(path: &Path, token: &str, text: &[u8]) -> Option<Vec<u8>> {
    let mut stream = prompt_connect(path).unwrap();
    stream.set_timeout(Some(WAIT)).unwrap();
    write_frame(&mut stream, token.as_bytes()).unwrap();
    write_frame(&mut stream, text).unwrap();
    match read_frame(&mut stream) {
        Ok(answer) => Some(answer),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => None,
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn the_question_is_fifty_bytes_ending_in_a_space_without_a_newline() {
    assert_eq!(
        SIGN_IN_QUESTION,
        b"Password for 'https://x-access-token@github.com': "
    );
    assert_eq!(SIGN_IN_QUESTION.len(), 50);
    assert!(SIGN_IN_QUESTION.ends_with(b": "));
}

#[test]
fn the_exact_question_is_answered_once_with_the_token_and_no_dialog() {
    let h = hub();
    let token = h.hub.issue_sign_in_token(context());
    assert_eq!(h.asked(), 0, "the token is read when Git asks, not before");
    let answer = ask(h.hub.socket_path(), token.value(), SIGN_IN_QUESTION);
    assert_eq!(answer.as_deref(), Some(TOKEN.as_bytes()));
    assert_eq!(h.asked(), 1);
    assert!(!token.sign_in_refused());
    // A second question, even the exact one (a hook asking after Git): nothing.
    assert_eq!(
        ask(h.hub.socket_path(), token.value(), SIGN_IN_QUESTION),
        None
    );
    assert_eq!(h.asked(), 1, "the source is not asked again");
    assert!(token.sign_in_refused());
    assert!(!token.refused(), "not the person's cancel");
    h.assert_no_dialog();
}

#[test]
fn a_question_differing_by_one_byte_is_refused_silently() {
    let exact = SIGN_IN_QUESTION.to_vec();
    let mut variants: Vec<Vec<u8>> = vec![
        // A newline added, the trailing space gone, a capital G, a space more.
        [exact.as_slice(), b"\n"].concat(),
        exact[..exact.len() - 1].to_vec(),
        exact
            .iter()
            .map(|&b| if b == b'g' { b'G' } else { b })
            .collect(),
        [exact.as_slice(), b" "].concat(),
        // The path in the credential (`useHttpPath`), another user, another host.
        b"Password for 'https://x-access-token@github.com/o/r.git': ".to_vec(),
        b"Password for 'https://mallory@github.com': ".to_vec(),
        b"Password for 'https://x-access-token@github.com.': ".to_vec(),
        b"Username for 'https://github.com': ".to_vec(),
        // The same text once cleaned: compared raw, before any cleaning.
        [b"\x1b[0m".as_slice(), exact.as_slice()].concat(),
        [exact.as_slice(), "\u{202e}".as_bytes()].concat(),
    ];
    // Every single-byte change of the exact question.
    for at in 0..exact.len() {
        let mut changed = exact.clone();
        changed[at] ^= 0x01;
        variants.push(changed);
    }
    let h = hub();
    for text in variants {
        let token = h.hub.issue_sign_in_token(context());
        assert_eq!(
            ask(h.hub.socket_path(), token.value(), &text),
            None,
            "{:?}",
            String::from_utf8_lossy(&text)
        );
        assert!(token.sign_in_refused());
        // Its one chance is spent: the exact question after it gets nothing either.
        assert_eq!(
            ask(h.hub.socket_path(), token.value(), SIGN_IN_QUESTION),
            None
        );
    }
    assert_eq!(h.asked(), 0, "the token was never read");
    h.assert_no_dialog();
}

#[test]
fn a_question_after_the_sign_in_is_gone_is_refused_silently() {
    let h = hub();
    // Eligible when the run started; disconnected (or the Keychain refused) before Git
    // asked.
    let token = h.hub.issue_sign_in_token(context());
    h.connected.store(false, Ordering::SeqCst);
    assert_eq!(
        ask(h.hub.socket_path(), token.value(), SIGN_IN_QUESTION),
        None
    );
    assert!(token.sign_in_refused());
    h.assert_no_dialog();
}

#[test]
fn without_a_source_or_after_the_run_ends_nothing_is_answered() {
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&dir.path().join("p"), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let token = hub.issue_sign_in_token(context());
    assert_eq!(
        ask(hub.socket_path(), token.value(), SIGN_IN_QUESTION),
        None
    );
    assert!(token.sign_in_refused());
    assert!(events.recv_timeout(QUIET).is_err());

    let h = self::hub();
    let token = h.hub.issue_sign_in_token(context());
    let value = token.value().to_string();
    drop(token);
    assert_eq!(ask(h.hub.socket_path(), &value, SIGN_IN_QUESTION), None);
    assert_eq!(h.asked(), 0);
    h.assert_no_dialog();
}

#[test]
fn a_plain_token_still_asks_the_person_and_is_never_answered_with_the_token() {
    let h = hub();
    let token = h.hub.issue_token(context());
    let path = h.hub.socket_path().to_path_buf();
    let value = token.value().to_string();
    let asked = std::thread::spawn(move || ask(&path, &value, SIGN_IN_QUESTION));
    let PromptEvent::Requested(request) = h.events.recv_timeout(WAIT).unwrap() else {
        panic!("expected a request");
    };
    h.hub.answer(request.prompt_id, Some("typed".into()));
    assert_eq!(asked.join().unwrap().as_deref(), Some(b"typed".as_slice()));
    assert_eq!(h.asked(), 0);
    assert!(!token.sign_in_refused());
}

#[test]
fn two_runs_each_get_their_own_one_answer() {
    let h = hub();
    let first = h.hub.issue_sign_in_token(context());
    let second = h.hub.issue_sign_in_token(context());
    assert_eq!(
        ask(h.hub.socket_path(), first.value(), SIGN_IN_QUESTION).as_deref(),
        Some(TOKEN.as_bytes())
    );
    assert_eq!(
        ask(h.hub.socket_path(), second.value(), SIGN_IN_QUESTION).as_deref(),
        Some(TOKEN.as_bytes())
    );
    assert_eq!(
        ask(h.hub.socket_path(), first.value(), SIGN_IN_QUESTION),
        None
    );
    assert!(first.sign_in_refused() && !second.sign_in_refused());
    h.assert_no_dialog();
}

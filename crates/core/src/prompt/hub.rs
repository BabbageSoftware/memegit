//! The prompt hub: listens on the private socket, checks each helper's token, shows
//! one prompt at a time, and sends the person's answer back. A run marked "sign-in" is
//! answered by the hub alone (see the module above): never shown, never queued.

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use super::{
    PROMPT_TIMEOUT, PromptContext, PromptEvent, PromptRequest, SIGN_IN_QUESTION, SignInNotice,
    SignInSource, clean_text, is_secret,
};
use crate::oplog::OpLog;
use crate::platform::{self, PromptListener, PromptStream};
use crate::{CoreError, ErrorKind, Result};

/// The socket's name inside the hub's folder.
const SOCKET_NAME: &str = "askpass.sock";

/// How long a helper may take to send its token and prompt, and the hub to send an
/// answer, before the connection is dropped.
const IO_TIMEOUT: Duration = Duration::from_secs(10);

/// Random bytes in a token.
const TOKEN_BYTES: usize = 32;

/// Serves credential prompts for the `git` children of one app.
pub struct PromptHub {
    /// The state shared with the accept loop and every connection's thread.
    inner: Arc<Inner>,
}

/// Lets the `git` command it was issued for raise prompts, while it lives.
/// Dropping it revokes it and withdraws any prompt it has pending.
pub struct PromptToken {
    /// The hub it was issued by, so dropping the token revokes it there.
    inner: Arc<Inner>,
    /// The token's entry in the hub's list.
    key: u64,
    /// The 64 hexadecimal characters the helper presents; empty (refused everywhere) when
    /// the system random generator failed. A secret: never logged, shown or put on a
    /// command line.
    value: String,
    /// Set once a prompt of this token was cancelled, timed out, or cut by shutdown.
    refused: Arc<AtomicBool>,
    /// For a sign-in token: set when a question of its run was refused.
    sign_in: Option<Arc<SignInMark>>,
}

/// What the hub's threads share.
struct Inner {
    /// The socket's path; removed at shutdown.
    path: PathBuf,
    /// How long a shown prompt waits for the person.
    timeout: Duration,
    /// Tokens, the queue and the event sender, behind one lock. Held only briefly: never
    /// while waiting for the person, a socket or the sign-in source.
    state: Mutex<State>,
    /// Where a sign-in run's answer is read, once set (see [`PromptHub::use_sign_in`]).
    sign_in: OnceLock<SignInSource>,
    /// See [`PromptHub::expect_sign_in_question_for_tests`].
    #[cfg(feature = "test-support")]
    sign_in_question: OnceLock<Vec<u8>>,
}

/// What the hub knows of a run marked "sign-in": whether it has asked, and whether a
/// question of it was refused. Set only by the core when the token is issued.
#[derive(Default)]
struct SignInMark {
    /// The run has asked a question: only its first can be answered.
    asked: AtomicBool,
    /// A question of the run was refused (not the exact one, not the first, or no token).
    refused: AtomicBool,
    /// The run's one question was answered with the token.
    answered: AtomicBool,
}

/// The hub's changing state, behind `Inner::state`.
struct State {
    /// Set by shutdown: every token is gone and every later question is refused.
    closed: bool,
    /// The live tokens; a dropped `PromptToken` takes its entry out.
    tokens: Vec<TokenEntry>,
    /// Prompts waiting for an answer; the front one is shown.
    queue: VecDeque<Pending>,
    /// The id the next prompt gets, from 1.
    next_prompt: u64,
    /// The key the next token gets, from 1.
    next_key: u64,
    /// Where secret answers are registered before they are sent.
    logs: Vec<Arc<OpLog>>,
    /// Events, delivered in order on a thread of their own. `None` after shutdown.
    events: Option<mpsc::Sender<PromptEvent>>,
    /// The sign-in notices already raised in this app run, by kind and repository folder
    /// (`None`: clones).
    noticed: HashSet<(SignInNotice, Option<PathBuf>)>,
    /// Set when the listener can serve no one again (Windows: no new pipe instance could be
    /// made; never on Unix): the accept loop has ended, and every later run that would ask is
    /// refused with a sentence that says so.
    stopped: bool,
}

/// One live token as the hub holds it.
struct TokenEntry {
    /// The key its `PromptToken` holds.
    key: u64,
    /// The value a helper must present; compared in constant time.
    value: String,
    /// Shared with the `PromptToken`: once set, the run's later prompts are refused.
    refused: Arc<AtomicBool>,
    /// Given to every prompt raised with this token.
    context: PromptContext,
    /// `Some` for a run marked "sign-in": its questions are never shown.
    sign_in: Option<Arc<SignInMark>>,
}

/// What a helper's question meets.
enum Asked {
    /// Refused: no live token, the hub closed, or the person already cancelled.
    Refused,
    /// A sign-in run's question, answered by the hub alone.
    SignIn(Arc<SignInMark>),
    /// Queued for the person: its id and where its answer will arrive.
    Queued(u64, mpsc::Receiver<Option<String>>),
}

/// One queued prompt.
struct Pending {
    /// What the interface is shown; holds no answer.
    request: PromptRequest,
    /// The token it was asked with, so revoking the token withdraws it.
    token_key: u64,
    /// Whether the interface has been told to show it (only the front one is).
    shown: bool,
    /// When it was shown: its time to be answered counts from then.
    shown_at: Option<Instant>,
    /// Its token's refused flag, set when the person cancels, the prompt times out, or the
    /// hub shuts down.
    refused: Arc<AtomicBool>,
    /// `Some(answer)` or `None` (refused). Dropped unsent: the prompt is withdrawn.
    reply: mpsc::Sender<Option<String>>,
}

impl PromptHub {
    /// Listens on a socket in `dir` (created owner-only if missing) and calls
    /// `on_event` with each prompt to show or withdraw. Prompts not answered within
    /// [`PROMPT_TIMEOUT`] are cancelled.
    ///
    /// `Io` when the socket cannot be created, including when its path would be
    /// too long for the operating system.
    pub fn start(
        dir: &Path,
        on_event: impl Fn(PromptEvent) + Send + Sync + 'static,
    ) -> Result<Arc<PromptHub>> {
        Self::start_with_timeout(dir, PROMPT_TIMEOUT, on_event)
    }

    /// [`PromptHub::start`] with the time a prompt waits before it is cancelled.
    pub fn start_with_timeout(
        dir: &Path,
        timeout: Duration,
        on_event: impl Fn(PromptEvent) + Send + Sync + 'static,
    ) -> Result<Arc<PromptHub>> {
        let path = platform::prompt_endpoint(dir, SOCKET_NAME);
        let listener = platform::prompt_listen(&path)?;
        let (events, received) = mpsc::channel();
        spawn("perseus-prompt-events", move || {
            for event in received {
                on_event(event);
            }
        })?;
        let inner = Arc::new(Inner {
            path,
            timeout,
            state: Mutex::new(State {
                closed: false,
                tokens: Vec::new(),
                queue: VecDeque::new(),
                next_prompt: 1,
                next_key: 1,
                logs: Vec::new(),
                events: Some(events),
                noticed: HashSet::new(),
                stopped: false,
            }),
            sign_in: OnceLock::new(),
            #[cfg(feature = "test-support")]
            sign_in_question: OnceLock::new(),
        });
        let accepting = inner.clone();
        spawn("perseus-prompt-accept", move || {
            accept_loop(&accepting, listener)
        })?;
        Ok(Arc::new(PromptHub { inner }))
    }

    /// A new token for one Git operation, whose prompts carry `context`. If the system
    /// random generator fails, a token that every prompt is refused with.
    pub fn issue_token(&self, context: PromptContext) -> PromptToken {
        self.issue(context, None)
    }

    /// A new token for one Git run marked "sign-in" by the core: its first question, when
    /// it is exactly [`SIGN_IN_QUESTION`], is answered with the token the sign-in source
    /// gives at that moment; any other question, and any later one, is refused silently
    /// (see [`PromptToken::sign_in_refused`]). None of its questions is ever shown.
    pub fn issue_sign_in_token(&self, context: PromptContext) -> PromptToken {
        self.issue(context, Some(Arc::new(SignInMark::default())))
    }

    /// Makes a token of `TOKEN_BYTES` random bytes and lists it, unless the hub is closed
    /// or the random generator failed: such a token is never listed, so every question
    /// presented with it is refused.
    fn issue(&self, context: PromptContext, sign_in: Option<Arc<SignInMark>>) -> PromptToken {
        let refused = Arc::new(AtomicBool::new(false));
        let mut bytes = [0u8; TOKEN_BYTES];
        let value = match platform::random_bytes(&mut bytes) {
            Ok(()) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
            Err(_) => String::new(),
        };
        let mut state = self.inner.state();
        let key = state.next_key;
        state.next_key += 1;
        if !state.closed && !value.is_empty() {
            state.tokens.push(TokenEntry {
                key,
                value: value.clone(),
                refused: refused.clone(),
                context,
                sign_in: sign_in.clone(),
            });
        }
        PromptToken {
            inner: self.inner.clone(),
            key,
            value,
            refused,
            sign_in,
        }
    }

    /// Lets sign-in runs be answered with the token `source` gives when they ask. Later
    /// calls change nothing.
    pub fn use_sign_in(
        &self,
        source: impl Fn() -> Option<crate::github::Secret> + Send + Sync + 'static,
    ) {
        let _ = self.inner.sign_in.set(Box::new(source));
    }

    /// Test seam: sign-in runs are answered when their first question is `question` in
    /// place of [`SIGN_IN_QUESTION`], so a test can have Git ask it of a local listener
    /// (an `http://127.0.0.1` address, whose question names that address). Later calls
    /// change nothing. Not in a build of the app (only with the `test-support` feature).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn expect_sign_in_question_for_tests(&self, question: &[u8]) {
        let _ = self.inner.sign_in_question.set(question.to_vec());
    }

    /// Whether the hub can no longer take connections: its listener has failed for good
    /// (Windows only; never on Unix). Runs that would ask are then refused before they start.
    pub(crate) fn stopped(&self) -> bool {
        self.inner.state().stopped
    }

    /// Whether the sign-in source gives a token now: GitHub is connected and the Keychain
    /// gives it. The token is dropped (and overwritten) at once. False with no source.
    /// May block on the Keychain.
    pub(crate) fn sign_in_available(&self) -> bool {
        self.inner.sign_in_token().is_some()
    }

    /// Raises `notice` for the run of `context` in repository folder `place` (`None` for
    /// a clone), unless it was raised for that place before in this app run.
    pub(crate) fn notice(
        &self,
        notice: SignInNotice,
        place: Option<PathBuf>,
        context: &PromptContext,
    ) {
        let mut state = self.inner.state();
        if state.closed || !state.noticed.insert((notice, place)) {
            return;
        }
        let repo = match &context.asker {
            super::PromptAsker::Repository { id, .. } => Some(*id),
            super::PromptAsker::Clone { .. } => None,
        };
        state.emit(PromptEvent::SignIn {
            notice,
            repo,
            op_id: context.op_id.clone(),
        });
    }

    /// Answers the prompt shown, `prompt_id`; `None` cancels it. Ignored when that
    /// prompt is not the one shown (already answered, withdrawn, or unknown).
    pub fn answer(&self, prompt_id: u64, answer: Option<String>) {
        let mut state = self.inner.state();
        let shown = state
            .queue
            .front()
            .is_some_and(|p| p.shown && p.request.prompt_id == prompt_id);
        if !shown {
            drop(state);
            if let Some(answer) = answer {
                wipe(answer);
            }
            return;
        }
        let pending = state.queue.pop_front().expect("checked above");
        match answer {
            Some(answer) => {
                if pending.request.secret {
                    for log in &state.logs {
                        log.add_redaction(answer.clone());
                    }
                }
                if let Err(mpsc::SendError(Some(unsent))) = pending.reply.send(Some(answer)) {
                    wipe(unsent);
                }
            }
            None => {
                pending.refused.store(true, Ordering::SeqCst);
                let _ = pending.reply.send(None);
                // The operation gets no further prompts: those it queued go too.
                state.withdraw_queued(pending.token_key);
            }
        }
        state.show_next();
    }

    /// The prompts waiting for an answer now, oldest first; the first is the one shown.
    /// Never holds an answer. Takes only the hub's own lock.
    pub fn pending(&self) -> Vec<PromptRequest> {
        let state = self.inner.state();
        state.queue.iter().map(|p| p.request.clone()).collect()
    }

    /// Where helpers connect.
    pub fn socket_path(&self) -> &Path {
        &self.inner.path
    }

    /// Stops serving: every pending prompt is refused, nothing more is accepted,
    /// and the socket is removed. Also done when the hub is dropped.
    pub fn shutdown(&self) {
        self.inner.shutdown();
    }

    /// Registers every later secret answer with `log` before it is sent, so the log
    /// never shows it.
    pub(crate) fn attach_log(&self, log: Arc<OpLog>) {
        self.inner.state().logs.push(log);
    }
}

impl Drop for PromptHub {
    fn drop(&mut self) {
        self.inner.shutdown();
    }
}

impl PromptToken {
    /// The secret the helper presents. Never log or show it.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// True once a prompt raised with this token was cancelled, timed out, or cut
    /// short by shutdown.
    pub fn refused(&self) -> bool {
        self.refused.load(Ordering::SeqCst)
    }

    /// True once a question of this sign-in token's run was refused: not the exact one,
    /// not the first, or asked when the sign-in source gave no token. Always false for a
    /// token that is not a sign-in token.
    pub fn sign_in_refused(&self) -> bool {
        self.sign_in
            .as_ref()
            .is_some_and(|m| m.refused.load(Ordering::SeqCst))
    }

    /// True once this sign-in token's run was answered with the token. Always false for a
    /// token that is not a sign-in token.
    pub fn sign_in_answered(&self) -> bool {
        self.sign_in
            .as_ref()
            .is_some_and(|m| m.answered.load(Ordering::SeqCst))
    }
}

impl Drop for PromptToken {
    fn drop(&mut self) {
        self.inner.revoke(self.key);
    }
}

impl std::fmt::Debug for PromptToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PromptToken")
            .field("refused", &self.refused())
            .finish_non_exhaustive()
    }
}

impl Inner {
    /// The state, taken even when a thread panicked holding it.
    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the state consistent, so one left by a panic is usable.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The token the sign-in source gives now; `None` without a source.
    fn sign_in_token(&self) -> Option<crate::github::Secret> {
        self.sign_in.get().and_then(|source| source())
    }

    /// The question a sign-in run's first question must be, byte for byte:
    /// [`SIGN_IN_QUESTION`] in every build of the app.
    fn sign_in_question(&self) -> &[u8] {
        #[cfg(feature = "test-support")]
        if let Some(question) = self.sign_in_question.get() {
            return question;
        }
        SIGN_IN_QUESTION
    }

    /// Queues the prompt `text` if `token` is live and not a sign-in token. A sign-in
    /// token's question is handed back untouched, never queued or shown.
    fn enqueue(&self, token: &[u8], text: &[u8]) -> Asked {
        let mut state = self.state();
        if state.closed {
            return Asked::Refused;
        }
        // Every live token is compared, each in constant time.
        let mut found = None;
        for entry in &state.tokens {
            if constant_time_eq(entry.value.as_bytes(), token) {
                found = Some((
                    entry.key,
                    entry.refused.clone(),
                    entry.context.clone(),
                    entry.sign_in.clone(),
                ));
            }
        }
        let Some((token_key, refused, context, sign_in)) = found else {
            return Asked::Refused;
        };
        if let Some(mark) = sign_in {
            return Asked::SignIn(mark);
        }
        // Once the person cancelled (or a prompt timed out), the operation gets no
        // further prompts: SSH's retries are refused without asking again.
        if refused.load(Ordering::SeqCst) {
            return Asked::Refused;
        }
        let text = clean_text(text);
        let prompt_id = state.next_prompt;
        state.next_prompt += 1;
        let (reply, answer) = mpsc::channel();
        state.queue.push_back(Pending {
            request: PromptRequest {
                prompt_id,
                secret: is_secret(&text),
                text,
                context,
            },
            token_key,
            shown: false,
            shown_at: None,
            refused,
            reply,
        });
        state.show_next();
        Asked::Queued(prompt_id, answer)
    }

    /// Cancels prompt `prompt_id` if it has been shown for the whole timeout: nobody
    /// answered in time. A prompt not shown yet, or shown more recently, waits on.
    fn expire(&self, prompt_id: u64) -> Expiry {
        let mut state = self.state();
        let Some(index) = state
            .queue
            .iter()
            .position(|p| p.request.prompt_id == prompt_id)
        else {
            return Expiry::Gone;
        };
        let shown_for = state.queue[index].shown_at.map(|at| at.elapsed());
        match shown_for {
            None => return Expiry::NotYet(self.timeout),
            Some(shown_for) if shown_for < self.timeout => {
                return Expiry::NotYet(self.timeout - shown_for);
            }
            Some(_) => {}
        }
        let pending = state.queue.remove(index).expect("index is in range");
        pending.refused.store(true, Ordering::SeqCst);
        // Also when not shown yet: `PromptHub::pending` may have listed it.
        state.emit(PromptEvent::Withdrawn { prompt_id });
        state.withdraw_queued(pending.token_key);
        state.show_next();
        Expiry::Expired
    }

    /// Ends token `key`: it is refused from now on, and its prompts are withdrawn.
    fn revoke(&self, key: u64) {
        let mut state = self.state();
        state.tokens.retain(|t| t.key != key);
        let mut withdrawn = Vec::new();
        state.queue.retain(|p| {
            let keep = p.token_key != key;
            // Also when not shown yet: `PromptHub::pending` may have listed it.
            if !keep {
                withdrawn.push(p.request.prompt_id);
            }
            keep
        });
        for prompt_id in withdrawn {
            state.emit(PromptEvent::Withdrawn { prompt_id });
        }
        state.show_next();
    }

    /// Closes the hub once: tokens dropped, every pending prompt withdrawn and refused, the
    /// event thread left to finish, the accept loop woken and the socket removed.
    fn shutdown(&self) {
        {
            let mut state = self.state();
            if state.closed {
                return;
            }
            state.closed = true;
            state.tokens.clear();
            for pending in std::mem::take(&mut state.queue) {
                pending.refused.store(true, Ordering::SeqCst);
                // Also when not shown yet: `PromptHub::pending` may have listed it.
                state.emit(PromptEvent::Withdrawn {
                    prompt_id: pending.request.prompt_id,
                });
            }
            // The event thread ends once it has delivered what is queued.
            state.events = None;
        }
        // Wakes the accept loop so it sees the hub is closed.
        drop(platform::prompt_connect(&self.path));
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What [`Inner::expire`] did with a prompt whose wait ran out.
enum Expiry {
    /// Cancelled: shown for the whole timeout.
    Expired,
    /// Not due yet: wait this much longer.
    NotYet(Duration),
    /// No longer pending (an answer may have just arrived).
    Gone,
}

impl State {
    /// Withdraws every queued prompt of token `key`: its operation was refused (the person
    /// cancelled, or a prompt timed out) and gets no further prompts. Their helpers get
    /// no answer.
    fn withdraw_queued(&mut self, key: u64) {
        let mut withdrawn = Vec::new();
        self.queue.retain(|p| {
            let keep = p.token_key != key;
            if !keep {
                withdrawn.push(p.request.prompt_id);
            }
            keep
        });
        for prompt_id in withdrawn {
            self.emit(PromptEvent::Withdrawn { prompt_id });
        }
    }

    /// Shows the front prompt if it is not shown yet.
    fn show_next(&mut self) {
        let Some(front) = self.queue.front_mut() else {
            return;
        };
        if front.shown {
            return;
        }
        front.shown = true;
        front.shown_at = Some(Instant::now());
        let request = front.request.clone();
        self.emit(PromptEvent::Requested(request));
    }

    /// Queues `event` for the event thread, which calls the interface in order; nothing
    /// after shutdown.
    fn emit(&self, event: PromptEvent) {
        if let Some(events) = &self.events {
            let _ = events.send(event);
        }
    }
}

/// Accepts helpers until the hub closes, one thread per connection. `listener.accept`
/// gives `None` for a peer that is not this user, which is closed unanswered.
fn accept_loop(inner: &Arc<Inner>, listener: PromptListener) {
    loop {
        let accepted = listener.accept();
        if inner.state().closed {
            return;
        }
        match accepted {
            Ok(Some(stream)) => {
                let inner = inner.clone();
                // If no thread can start, the stream is dropped: the helper is refused.
                let _ = spawn("perseus-prompt-conn", move || serve(&inner, stream));
            }
            // Another user's process: closed without a word.
            Ok(None) => {}
            // The listener can serve no one again (Windows only): stop, rather than retry
            // forever; later runs are told (`PromptHub::stopped`).
            Err(e) if platform::listener_gone(&e) => {
                inner.state().stopped = true;
                return;
            }
            // Out of descriptors or similar: wait rather than spin.
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Handles one helper: reads its token and prompt, waits for the answer, sends it.
/// Any failure closes the connection with no reply.
fn serve(inner: &Inner, mut stream: PromptStream) {
    if stream.set_timeout(Some(IO_TIMEOUT)).is_err() {
        return;
    }
    let Ok(token) = super::read_frame(&mut stream) else {
        return;
    };
    let Ok(text) = super::read_frame(&mut stream) else {
        return;
    };
    let (prompt_id, answer) = match inner.enqueue(&token, &text) {
        Asked::Refused => return,
        Asked::SignIn(mark) => return answer_sign_in(inner, &mark, &text, &mut stream),
        Asked::Queued(prompt_id, answer) => (prompt_id, answer),
    };
    // The time to answer counts from when the prompt is shown (see `Inner::expire`).
    let mut wait = inner.timeout;
    let answer = loop {
        match answer.recv_timeout(wait) {
            Ok(answer) => break answer,
            Err(RecvTimeoutError::Disconnected) => break None,
            Err(RecvTimeoutError::Timeout) => match inner.expire(prompt_id) {
                Expiry::Expired => break None,
                Expiry::NotYet(left) => wait = left,
                // Answered just as the time ran out.
                Expiry::Gone => break answer.try_recv().ok().flatten(),
            },
        }
    };
    if let Some(answer) = answer {
        let _ = super::write_frame(&mut stream, answer.as_bytes());
        wipe(answer);
    }
}

/// Answers a sign-in run's question `text` (its raw bytes, before any cleaning): with the
/// token, read from the source now, when it is the run's first question and byte for byte
/// [`SIGN_IN_QUESTION`]; otherwise (and when the source gives no token) the connection is
/// closed with no reply and the run's mark says a question was refused. Nothing is shown
/// or queued, and no event is raised.
fn answer_sign_in(inner: &Inner, mark: &SignInMark, text: &[u8], stream: &mut PromptStream) {
    let first = !mark.asked.swap(true, Ordering::SeqCst);
    if !first || text != inner.sign_in_question() {
        mark.refused.store(true, Ordering::SeqCst);
        return;
    }
    let Some(token) = inner.sign_in_token() else {
        mark.refused.store(true, Ordering::SeqCst);
        return;
    };
    // Dropped at the end of this function, which overwrites it.
    match super::write_secret_frame(stream, token.expose().as_bytes()) {
        Ok(()) => mark.answered.store(true, Ordering::SeqCst),
        Err(_) => mark.refused.store(true, Ordering::SeqCst),
    }
}

/// Starts a named thread; the error says the prompt service could not start.
fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(f)
        .map(drop)
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "Could not start the credential prompt service.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })
}

/// Compares in time that depends only on the lengths, not on where they differ.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let diff = a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y));
    std::hint::black_box(diff) == 0
}

/// Overwrites a secret before its memory is freed.
fn wipe(secret: String) {
    let mut bytes = secret.into_bytes();
    bytes.fill(0);
    std::hint::black_box(&bytes);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_eq_compares_whole_values() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }

    use crate::prompt::{PromptAsker, PromptOperation};

    /// A context for a run in repository 1.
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

    #[test]
    fn a_hub_is_not_stopped_after_starting_or_after_connections() {
        let dir = tempfile::tempdir().unwrap();
        let hub = PromptHub::start(&dir.path().join("p"), |_| {}).unwrap();
        assert!(!hub.stopped());
        for _ in 0..3 {
            drop(platform::prompt_connect(hub.socket_path()).unwrap());
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(!hub.stopped());
        hub.shutdown();
        assert!(!hub.stopped());
    }

    // The accept loop's own arm (a listener gone for good) is reached only on Windows; it is
    // tested there through `listener_gone` (`platform/windows/pipe.rs`).
    #[test]
    fn a_stopped_hub_refuses_every_run_that_would_ask_with_its_sentence() {
        use crate::oplog::OpLog;
        use crate::write::{CancelToken, EnvSource, GitCmd, GitRunner};
        let dir = tempfile::tempdir().unwrap();
        let hub = PromptHub::start(&dir.path().join("p"), |_| {}).unwrap();
        hub.inner.state().stopped = true;
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(std::collections::HashMap::new()),
            Arc::new(OpLog::new(|_| {})),
            None,
            Some(hub.clone()),
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let err = runtime
            .block_on(runner.run(
                dir.path(),
                GitCmd::new(["version"]),
                context(),
                &CancelToken::new(),
            ))
            .err()
            .unwrap();
        assert_eq!(err.kind, crate::ErrorKind::Io);
        assert_eq!(
            err.message,
            "GitPerseus can no longer ask for passwords. Restart GitPerseus."
        );
    }
}

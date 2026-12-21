//! The prompt hub: listens on the private socket, checks each helper's token, shows
//! one prompt at a time, and sends the person's answer back.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use super::{PROMPT_TIMEOUT, PromptContext, PromptEvent, PromptRequest, clean_text, is_secret};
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
    inner: Arc<Inner>,
}

/// Lets the `git` command it was issued for raise prompts, while it lives.
/// Dropping it revokes it and withdraws any prompt it has pending.
pub struct PromptToken {
    inner: Arc<Inner>,
    key: u64,
    value: String,
    refused: Arc<AtomicBool>,
}

struct Inner {
    path: PathBuf,
    timeout: Duration,
    state: Mutex<State>,
}

struct State {
    closed: bool,
    tokens: Vec<TokenEntry>,
    /// Prompts waiting for an answer; the front one is shown.
    queue: VecDeque<Pending>,
    next_prompt: u64,
    next_key: u64,
    /// Where secret answers are registered before they are sent.
    logs: Vec<Arc<OpLog>>,
    /// Events, delivered in order on a thread of their own. `None` after shutdown.
    events: Option<mpsc::Sender<PromptEvent>>,
}

struct TokenEntry {
    key: u64,
    value: String,
    refused: Arc<AtomicBool>,
    /// Given to every prompt raised with this token.
    context: PromptContext,
}

struct Pending {
    request: PromptRequest,
    token_key: u64,
    shown: bool,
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
        let path = dir.join(SOCKET_NAME);
        let listener = platform::prompt_listen(&path)?;
        let (events, received) = mpsc::channel();
        spawn("memegit-prompt-events", move || {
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
            }),
        });
        let accepting = inner.clone();
        spawn("memegit-prompt-accept", move || {
            accept_loop(&accepting, listener)
        })?;
        Ok(Arc::new(PromptHub { inner }))
    }

    /// A new token for one Git operation, whose prompts carry `context`. If the system
    /// random generator fails, a token that every prompt is refused with.
    pub fn issue_token(&self, context: PromptContext) -> PromptToken {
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
            });
        }
        PromptToken {
            inner: self.inner.clone(),
            key,
            value,
            refused,
        }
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
    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the state consistent, so one left by a panic is usable.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues the prompt `text` if `token` is live; returns its id and where its
    /// answer will arrive. `None` (refused, nothing raised) otherwise.
    fn enqueue(&self, token: &[u8], text: &[u8]) -> Option<(u64, mpsc::Receiver<Option<String>>)> {
        let mut state = self.state();
        if state.closed {
            return None;
        }
        // Every live token is compared, each in constant time.
        let mut found = None;
        for entry in &state.tokens {
            if constant_time_eq(entry.value.as_bytes(), token) {
                found = Some((entry.key, entry.refused.clone(), entry.context.clone()));
            }
        }
        let (token_key, refused, context) = found?;
        // Once the person cancelled (or a prompt timed out), the operation gets no
        // further prompts: SSH's retries are refused without asking again.
        if refused.load(Ordering::SeqCst) {
            return None;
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
            refused,
            reply,
        });
        state.show_next();
        Some((prompt_id, answer))
    }

    /// Cancels prompt `prompt_id` because nobody answered in time. False when it is
    /// no longer pending (an answer may have just arrived).
    fn expire(&self, prompt_id: u64) -> bool {
        let mut state = self.state();
        let Some(index) = state
            .queue
            .iter()
            .position(|p| p.request.prompt_id == prompt_id)
        else {
            return false;
        };
        let pending = state.queue.remove(index).expect("index is in range");
        pending.refused.store(true, Ordering::SeqCst);
        // Also when not shown yet: `PromptHub::pending` may have listed it.
        state.emit(PromptEvent::Withdrawn { prompt_id });
        state.show_next();
        true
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

impl State {
    /// Shows the front prompt if it is not shown yet.
    fn show_next(&mut self) {
        let Some(front) = self.queue.front_mut() else {
            return;
        };
        if front.shown {
            return;
        }
        front.shown = true;
        let request = front.request.clone();
        self.emit(PromptEvent::Requested(request));
    }

    fn emit(&self, event: PromptEvent) {
        if let Some(events) = &self.events {
            let _ = events.send(event);
        }
    }
}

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
                let _ = spawn("memegit-prompt-conn", move || serve(&inner, stream));
            }
            // Another user's process: closed without a word.
            Ok(None) => {}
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
    let Some((prompt_id, answer)) = inner.enqueue(&token, &text) else {
        return;
    };
    let answer = match answer.recv_timeout(inner.timeout) {
        Ok(answer) => answer,
        Err(RecvTimeoutError::Disconnected) => None,
        Err(RecvTimeoutError::Timeout) => {
            if inner.expire(prompt_id) {
                None
            } else {
                // Answered just as the time ran out.
                answer.try_recv().ok().flatten()
            }
        }
    };
    if let Some(answer) = answer {
        let _ = super::write_frame(&mut stream, answer.as_bytes());
        wipe(answer);
    }
}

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
}

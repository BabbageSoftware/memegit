//! The built-in terminal: five commands, and nothing else, between the interface and a
//! tab's shell. `term_open` takes the repository's id (never a path) and starts the
//! session in that repository's root; the others act only on a session id `term_open`
//! returned, and refuse any other.
//!
//! Output goes to the interface through `on_data` as raw bytes (an `ArrayBuffer` in the
//! interface, no JSON), with flow control: the session reads at most
//! [`READ_CHUNK`](memegit_core::terminal::READ_CHUNK) bytes at a time into a queue of
//! [`QUEUE_CHUNKS`] chunks; a pump thread joins what is queued into messages of up to
//! [`MESSAGE_LIMIT`] bytes and sends one only while the bytes sent and not yet
//! acknowledged (`term_ack`, once xterm.js has processed them) stay within the session's
//! [`OUTPUT_WINDOW`]. When the window is full the pump stops taking from the queue, the
//! reader stops reading the terminal, and the shell blocks on its own writes. That bounds
//! every queue on the way (this queue, Tauri's channel store, the web view's, xterm.js's
//! write buffer) by the window. An empty message means the shell has exited; nothing
//! follows it.
//!
//! A session whose interface went away without closing it (a reloaded window) stops at
//! one window of output; it ends when its tab closes or a new session replaces it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use memegit_core::terminal::{OutputWindow, TermSession};
use memegit_core::{CoreError, ErrorKind};
use tauri::ipc::{Channel, InvokeResponseBody, IpcResponse};
use tauri::{AppHandle, Manager, State};

use crate::state::{AppState, RepoId};

/// Chunks of output waiting for the pump; the reader waits beyond this.
const QUEUE_CHUNKS: usize = 16;

/// The pump stops joining chunks into a message once it holds this many bytes.
const MESSAGE_LIMIT: usize = 64 * 1024;

/// A chunk of output waiting for the pump; `None` once the shell has exited.
type Output = Option<Vec<u8>>;

/// A message of terminal output, sent as binary: an `ArrayBuffer` in the interface.
pub struct TermBytes(Vec<u8>);

impl IpcResponse for TermBytes {
    fn body(self) -> tauri::Result<InvokeResponseBody> {
        Ok(InvokeResponseBody::Raw(self.0))
    }
}

impl specta::Type for TermBytes {
    fn definition(_: &mut specta::Types) -> specta::datatype::DataType {
        specta::datatype::DataType::Reference(specta_typescript::define("ArrayBuffer"))
    }
}

/// Starts a terminal for repository `id` in its root, `cols` × `rows` in size, with
/// the user's login shell and environment. A session the tab already has is replaced
/// and ended. Returns the new session's id. Output arrives on `on_data` as an
/// `ArrayBuffer` per message (empty: the shell exited); acknowledge it with `term_ack`.
#[tauri::command]
pub async fn term_open(
    app: AppHandle,
    id: RepoId,
    cols: u32,
    rows: u32,
    on_data: Channel<TermBytes>,
) -> Result<u32, CoreError> {
    let env = app.state::<AppState>().terminal_env()?.get().await;
    let handle = app.clone();
    blocking(move || {
        let exit_app = handle.clone();
        open_terminal(
            &handle.state::<AppState>(),
            id,
            |root, on_data, on_exit| {
                TermSession::open(
                    root,
                    &env,
                    dimension(cols),
                    dimension(rows),
                    on_data,
                    on_exit,
                )
            },
            move |bytes| on_data.send(TermBytes(bytes)).is_ok(),
            move |term| exit_app.state::<AppState>().term_exited(term),
        )
    })
    .await
}

/// What a session's output callback is given.
type OnData = Box<dyn Fn(Vec<u8>) + Send>;
/// What a session's exit callback is given.
type OnExit = Box<dyn FnOnce() + Send>;

/// [`term_open`] with the shell's start, the interface's channel and what follows the
/// shell's own exit given, so tests can run a stand-in shell.
///
/// Output goes through the pump to `send`. When the shell exits by itself, the exit
/// marker is queued after the last output and `exited` is called with the session's id
/// (`AppState::term_exited`): the pump goes on delivering, under the window, up to and
/// including the marker.
fn open_terminal(
    state: &AppState,
    id: RepoId,
    start: impl FnOnce(&std::path::Path, OnData, OnExit) -> Result<TermSession, CoreError>,
    send: impl FnMut(Vec<u8>) -> bool + Send + 'static,
    exited: impl FnOnce(u32) + Send + 'static,
) -> Result<u32, CoreError> {
    state.term_open(id, |root, term, window, exit_seen| {
        let tx = spawn_pump(window, send)?;
        let exit_tx = tx.clone();
        start(
            root,
            Box::new(move |bytes| {
                // Fails only once the pump has stopped (the session ended).
                let _ = tx.send(Some(bytes));
            }),
            Box::new(move || {
                let _ = exit_tx.send(None);
                // Before `exited` looks the session up: see `ExitSeen`.
                exit_seen.mark();
                exited(term);
            }),
        )
    })
}

/// Sends `data` to session `term` as typed input, off the async runtime's threads: it
/// waits while the terminal's input buffer is full.
///
/// False when the session has ended (its shell exited, or it was closed or replaced):
/// the input is dropped and no later input will be taken. Its output may still be on
/// its way, up to the exit marker. An error is any other failure.
#[tauri::command]
pub async fn term_write(
    state: State<'_, AppState>,
    term: u32,
    data: Vec<u8>,
) -> Result<bool, CoreError> {
    let Ok(session) = state.term(term) else {
        return Ok(false);
    };
    blocking(move || session.write(&data)).await
}

/// Sets session `term`'s size in columns and rows. False when the session has ended, as
/// for [`term_write`].
#[tauri::command]
pub async fn term_resize(
    state: State<'_, AppState>,
    term: u32,
    cols: u32,
    rows: u32,
) -> Result<bool, CoreError> {
    let Ok(session) = state.term(term) else {
        return Ok(false);
    };
    // Off the async runtime's threads: a failed resize looks for up to a moment
    // whether the shell has exited.
    blocking(move || session.resize(dimension(cols), dimension(rows))).await
}

/// The interface has finished processing `bytes` more bytes of session `term`'s output,
/// so as much more may be sent. More than is outstanding counts as all of it.
#[tauri::command]
pub async fn term_ack(state: State<'_, AppState>, term: u32, bytes: u32) -> Result<(), CoreError> {
    state.term_ack(term, bytes)
}

/// Ends session `term` and everything its shell started.
#[tauri::command]
pub async fn term_close(state: State<'_, AppState>, term: u32) -> Result<(), CoreError> {
    state.term_close(term)
}

/// Starts the pump thread for a session's output; returns the queue the session's
/// callbacks feed.
fn spawn_pump(
    window: Arc<OutputWindow>,
    send: impl FnMut(Vec<u8>) -> bool + Send + 'static,
) -> Result<SyncSender<Output>, CoreError> {
    let (tx, rx) = sync_channel::<Output>(QUEUE_CHUNKS);
    std::thread::Builder::new()
        .name("memegit-term-pump".into())
        .spawn(move || pump(rx, &window, send))
        .map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: "The terminal could not start sending its output.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
        })?;
    Ok(tx)
}

/// A size from the interface, as the terminal takes it: at least 1.
fn dimension(n: u32) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX).max(1)
}

/// Runs `f` on the blocking thread pool.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, CoreError> + Send + 'static,
) -> Result<T, CoreError> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "The terminal command failed.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
        })?
}

/// Sends what arrives on `rx` through `send`, joining queued chunks into messages of up
/// to [`MESSAGE_LIMIT`] bytes (plus at most one chunk), each only once it fits in
/// `window`. The pump ends on `None` (the shell exited), after everything before it; on
/// the queue closing or the window closing (the core ended the session: closed, replaced,
/// its tab gone); and on `send` failing (the interface is gone). Every end but the last
/// sends the empty exit marker, once, so the interface always learns the session ended.
fn pump(rx: Receiver<Output>, window: &OutputWindow, mut send: impl FnMut(Vec<u8>) -> bool) {
    while let Ok(first) = rx.recv() {
        let Some(mut message) = first else {
            break;
        };
        let mut exited = false;
        while message.len() < MESSAGE_LIMIT {
            match rx.try_recv() {
                Ok(Some(more)) => message.extend_from_slice(&more),
                Ok(None) => {
                    exited = true;
                    break;
                }
                Err(_) => break,
            }
        }
        if !window.take(message.len()) {
            break;
        }
        if !send(message) {
            return;
        }
        if exited {
            break;
        }
    }
    send(Vec::new());
}

#[cfg(test)]
mod tests {
    use super::*;
    use memegit_core::terminal::{OUTPUT_WINDOW, READ_CHUNK};
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn queue() -> (SyncSender<Output>, Receiver<Output>) {
        sync_channel(QUEUE_CHUNKS)
    }

    /// Polls `done` until it holds; false if it still does not after ten seconds.
    fn within(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        true
    }

    #[test]
    fn the_pump_joins_queued_chunks_and_ends_with_the_exit_marker() {
        let (tx, rx) = queue();
        for chunk in [b"ab".to_vec(), b"cd".to_vec(), b"ef".to_vec()] {
            tx.send(Some(chunk)).unwrap();
        }
        tx.send(None).unwrap();
        let mut sent = Vec::new();
        pump(rx, &OutputWindow::new(OUTPUT_WINDOW), |m| {
            sent.push(m);
            true
        });
        assert_eq!(sent, [b"abcdef".to_vec(), Vec::new()]);
    }

    #[test]
    fn the_pump_bounds_each_message() {
        let (tx, rx) = queue();
        let filler = std::thread::spawn(move || {
            for _ in 0..12 {
                tx.send(Some(vec![b'y'; READ_CHUNK])).unwrap();
            }
        });
        let mut sizes = Vec::new();
        pump(rx, &OutputWindow::new(usize::MAX), |m| {
            sizes.push(m.len());
            true
        });
        filler.join().unwrap();
        assert_eq!(sizes.iter().sum::<usize>(), 12 * READ_CHUNK);
        assert!(
            sizes.iter().all(|n| *n < MESSAGE_LIMIT + READ_CHUNK),
            "{sizes:?}"
        );
    }

    #[test]
    fn the_pump_stops_when_the_window_is_gone() {
        let (tx, rx) = queue();
        tx.send(Some(b"x".to_vec())).unwrap();
        let mut calls = 0;
        pump(rx, &OutputWindow::new(OUTPUT_WINDOW), |_| {
            calls += 1;
            false
        });
        assert_eq!(calls, 1);
        assert!(tx.send(Some(b"y".to_vec())).is_err(), "the queue is closed");
    }

    #[test]
    fn without_acknowledgements_a_flood_stops_at_one_window_and_resumes_on_ack() {
        let _watchdog = watchdog(Duration::from_secs(60), "a_flood_stops_at_one_window");
        let dir = tempfile::tempdir().unwrap();
        let window = Arc::new(OutputWindow::new(OUTPUT_WINDOW));
        let sent = Arc::new(AtomicUsize::new(0));
        let counted = sent.clone();
        let tx = spawn_pump(window.clone(), move |m| {
            counted.fetch_add(m.len(), Ordering::SeqCst);
            true
        })
        .unwrap();
        let read = Arc::new(AtomicUsize::new(0));
        let reading = read.clone();
        let env = HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]);
        // A stand-in that writes without end.
        let session = TermSession::open_shell(
            Path::new("/usr/bin/yes"),
            &[],
            dir.path(),
            &env,
            80,
            24,
            move |bytes| {
                reading.fetch_add(bytes.len(), Ordering::SeqCst);
                let _ = tx.send(Some(bytes));
            },
            || {},
        )
        .unwrap();
        let guard = Ends(&window);

        // Sent stops at the window; read stops once the queue behind it is full.
        let read_bound = OUTPUT_WINDOW + (QUEUE_CHUNKS + 2) * READ_CHUNK + MESSAGE_LIMIT;
        assert!(
            within(|| sent.load(Ordering::SeqCst) > OUTPUT_WINDOW - MESSAGE_LIMIT - READ_CHUNK),
            "the flood never filled the window"
        );
        let settled = |n: &AtomicUsize| {
            let mut last = n.load(Ordering::SeqCst);
            within(|| {
                std::thread::sleep(Duration::from_millis(200));
                let now = n.load(Ordering::SeqCst);
                std::mem::replace(&mut last, now) == now
            })
        };
        assert!(
            settled(&sent) && settled(&read),
            "output kept flowing without acks"
        );
        assert!(sent.load(Ordering::SeqCst) <= OUTPUT_WINDOW);
        assert!(window.outstanding() <= OUTPUT_WINDOW);
        let stalled_read = read.load(Ordering::SeqCst);
        assert!(
            stalled_read <= read_bound,
            "read {stalled_read} with no acks"
        );

        // Acknowledging what was sent lets as much more through.
        window.ack(OUTPUT_WINDOW);
        assert!(
            within(|| sent.load(Ordering::SeqCst) > OUTPUT_WINDOW),
            "acknowledging did not resume the flow"
        );
        assert!(within(|| read.load(Ordering::SeqCst) > stalled_read));
        drop(session);
        drop(guard);
    }

    /// Closes the window when the test ends, so a waiting pump thread ends too.
    struct Ends<'a>(&'a OutputWindow);
    impl Drop for Ends<'_> {
        fn drop(&mut self) {
            self.0.close();
        }
    }

    #[test]
    fn a_closed_window_ends_a_waiting_pump() {
        let window = Arc::new(OutputWindow::new(4));
        let (tx, rx) = queue();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let record = sent.clone();
        let w = window.clone();
        let pump = std::thread::spawn(move || {
            pump(rx, &w, |m| {
                record.lock().unwrap().push(m);
                true
            })
        });
        tx.send(Some(b"abcd".to_vec())).unwrap();
        assert!(within(|| sent.lock().unwrap().len() == 1));
        tx.send(Some(b"efgh".to_vec())).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(sent.lock().unwrap().len(), 1, "sent beyond the window");
        window.close();
        assert!(within(|| pump.is_finished()), "the pump waited on");
    }

    /// Aborts the test binary if the test holding it is still running after `limit`.
    struct Watchdog(#[allow(dead_code)] std::sync::mpsc::Sender<()>);

    fn watchdog(limit: Duration, test: &'static str) -> Watchdog {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(limit) {
                eprintln!("watchdog: {test} still running after {limit:?}; aborting");
                std::process::abort();
            }
        });
        Watchdog(tx)
    }

    /// Bytes the stand-in writes: just over one window, so it exits while the window is
    /// full and the rest of its output waits in the queues behind it.
    const PAST_WINDOW: usize = OUTPUT_WINDOW + 2048;

    /// What [`open_exiting`] records.
    struct Exiting {
        state: Arc<AppState>,
        term: u32,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
        exits: Arc<AtomicUsize>,
        /// Dropped with the pump's `send`: strong count 1 once the pump has stopped.
        pump_alive: Arc<()>,
        _dir: tempfile::TempDir,
    }

    impl Exiting {
        fn sent_bytes(&self) -> usize {
            self.sent.lock().unwrap().iter().map(Vec::len).sum()
        }
        fn marker_seen(&self) -> bool {
            self.sent.lock().unwrap().last().is_some_and(Vec::is_empty)
        }
    }

    impl Drop for Exiting {
        fn drop(&mut self) {
            self.state.end_all_terminals();
        }
    }

    /// Opens a terminal, through the real wiring, on a stand-in that writes
    /// [`PAST_WINDOW`] bytes then exits; nothing is acknowledged.
    /// A state with one tab open on a fresh repository in a temp folder.
    fn one_tab() -> (tempfile::TempDir, Arc<AppState>, RepoId) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir_all(&root).unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let state = Arc::new(AppState::new(
            dir.path().join("config"),
            memegit_core::platform::locate_git(),
        ));
        let id = state.open(&root).unwrap().id;
        (dir, state, id)
    }

    fn open_exiting() -> Exiting {
        let (dir, state, id) = one_tab();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let exits = Arc::new(AtomicUsize::new(0));
        let pump_alive = Arc::new(());
        let (record, alive) = (sent.clone(), pump_alive.clone());
        let (counted, exit_state) = (exits.clone(), state.clone());
        let env = HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]);
        let script = format!("head -c {PAST_WINDOW} /dev/zero | tr '\\0' a");
        let term = open_terminal(
            &state,
            id,
            |root, on_data, on_exit| {
                TermSession::open_shell(
                    Path::new("/bin/sh"),
                    &["-c", &script],
                    root,
                    &env,
                    80,
                    24,
                    on_data,
                    on_exit,
                )
            },
            move |m| {
                let _keep = &alive;
                record.lock().unwrap().push(m);
                true
            },
            move |term| {
                counted.fetch_add(1, Ordering::SeqCst);
                exit_state.term_exited(term);
            },
        )
        .unwrap();
        Exiting {
            state,
            term,
            sent,
            exits,
            pump_alive,
            _dir: dir,
        }
    }

    #[test]
    fn output_that_fills_the_window_then_exits_arrives_whole_then_the_marker() {
        let _watchdog = watchdog(Duration::from_secs(60), "fills_the_window_then_exits");
        let t = open_exiting();
        assert!(
            within(|| t.exits.load(Ordering::SeqCst) == 1),
            "the shell's exit was not seen while the window was full"
        );
        assert!(!t.marker_seen(), "the marker overtook the output");
        assert!(t.sent_bytes() < PAST_WINDOW, "the window held nothing back");
        assert!(
            t.state.term(t.term).is_ok(),
            "an exited session stays until it is closed"
        );

        // The interface acknowledges again: the rest, then the marker, arrive.
        let mut acked = 0;
        assert!(
            within(|| {
                let sent = t.sent_bytes();
                let _ = t.state.term_ack(t.term, (sent - acked) as u32);
                acked = sent;
                t.marker_seen()
            }),
            "the exit marker never arrived; {} of {PAST_WINDOW} bytes did",
            t.sent_bytes()
        );
        let sent = t.sent.lock().unwrap().clone();
        let (marker, output) = sent.split_last().unwrap();
        assert!(marker.is_empty());
        assert!(
            output.iter().all(|m| !m.is_empty()),
            "only the last message is empty"
        );
        let joined = output.concat();
        assert_eq!(joined.len(), PAST_WINDOW);
        assert!(joined.iter().all(|&b| b == b'a'));
        assert!(
            within(|| Arc::strong_count(&t.pump_alive) == 1),
            "the pump went on"
        );
        assert_eq!(
            t.exits.load(Ordering::SeqCst),
            1,
            "on_exit ran more than once"
        );
    }

    #[test]
    fn an_exited_session_whose_interface_stopped_acknowledging_is_freed_by_closing_it() {
        let _watchdog = watchdog(Duration::from_secs(60), "exited_session_freed_by_close");
        let t = open_exiting();
        assert!(within(|| t.exits.load(Ordering::SeqCst) == 1));
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            Arc::strong_count(&t.pump_alive) > 1,
            "the pump should wait on the window"
        );
        t.state.term_close(t.term).unwrap();
        assert!(
            within(|| Arc::strong_count(&t.pump_alive) == 1),
            "closing the session left its pump waiting"
        );
        assert!(t.state.term(t.term).is_err());
        assert_eq!(t.exits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn ending_every_terminal_frees_a_flooding_session_that_is_never_acknowledged() {
        let _watchdog = watchdog(Duration::from_secs(60), "ending_every_terminal");
        let t = open_exiting();
        assert!(within(|| t.exits.load(Ordering::SeqCst) == 1));
        let started = Instant::now();
        t.state.end_all_terminals();
        assert!(started.elapsed() < Duration::from_secs(1), "ending waited");
        assert!(within(|| Arc::strong_count(&t.pump_alive) == 1));
        assert!(t.state.term(t.term).is_err());
    }

    /// A gate threads wait at until it is opened.
    #[derive(Clone, Default)]
    struct Gate(Arc<(Mutex<bool>, std::sync::Condvar)>);

    impl Gate {
        fn open(&self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
        fn wait(&self) {
            let mut open = self.0.0.lock().unwrap();
            while !*open {
                open = self.0.1.wait(open).unwrap();
            }
        }
    }

    /// Which comes first for a shell that exits at once.
    #[derive(Clone, Copy)]
    enum First {
        /// The exit callback runs (finding nothing registered), then the registration.
        ExitCallback,
        /// The shell has exited, but the registration comes before its output and exit
        /// are passed on.
        Registration,
    }

    /// Opens, through the real wiring, a stand-in that prints its last words and exits
    /// at once, forcing `first`; returns what reached the interface once the marker did.
    fn exits_at_once(first: First) {
        let _watchdog = watchdog(Duration::from_secs(60), "a shell that exits at once");
        let (dir, state, id) = one_tab();
        let pid_file = dir.path().join("shell.pid");
        let script = format!(
            "echo $$ > '{}'; echo last-words; exit 3",
            pid_file.display()
        );
        let env = HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]);
        let sent = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let exits = Arc::new(AtomicUsize::new(0));
        let gate = Gate::default();
        let (record, counted, exit_state) = (sent.clone(), exits.clone(), state.clone());
        let (exit_ran_tx, exit_ran) = std::sync::mpsc::channel::<()>();
        let delivery_gate = gate.clone();
        let term = open_terminal(
            &state,
            id,
            |root, on_data, on_exit| {
                let (data_gate, exit_gate) = (delivery_gate.clone(), delivery_gate);
                let gated = matches!(first, First::Registration);
                let session = TermSession::open_shell(
                    Path::new("/bin/sh"),
                    &["-c", &script],
                    root,
                    &env,
                    80,
                    24,
                    move |bytes| {
                        if gated {
                            data_gate.wait();
                        }
                        on_data(bytes);
                    },
                    move || {
                        if gated {
                            exit_gate.wait();
                        }
                        on_exit();
                        let _ = exit_ran_tx.send(());
                    },
                )?;
                match first {
                    First::ExitCallback => exit_ran
                        .recv_timeout(Duration::from_secs(10))
                        .expect("the exit callback never ran"),
                    First::Registration => {
                        let deadline = Instant::now() + Duration::from_secs(10);
                        while !session.exited() {
                            assert!(Instant::now() < deadline, "the shell never exited");
                            std::thread::sleep(Duration::from_millis(10));
                        }
                    }
                }
                Ok(session)
            },
            move |m| {
                record.lock().unwrap().push(m);
                true
            },
            move |term| {
                counted.fetch_add(1, Ordering::SeqCst);
                exit_state.term_exited(term);
            },
        )
        .unwrap();
        gate.open();
        let marker_seen = || sent.lock().unwrap().last().is_some_and(Vec::is_empty);
        assert!(within(marker_seen), "the exit marker never arrived");
        let sent = sent.lock().unwrap().clone();
        let (marker, output) = sent.split_last().unwrap();
        assert!(marker.is_empty());
        let output = String::from_utf8_lossy(&output.concat()).into_owned();
        assert!(
            output.contains("last-words"),
            "its last output was lost: {output:?}"
        );
        assert!(!output.is_empty() && sent.iter().filter(|m| m.is_empty()).count() == 1);
        assert_eq!(
            exits.load(Ordering::SeqCst),
            1,
            "on_exit ran more than once"
        );
        // Ended (input is dropped, not an error) and reaped.
        let session = state.term(term).expect("dropped before the tab closed");
        assert!(
            !session.write(b"x").unwrap(),
            "the exited session took input"
        );
        let shell: u32 = std::fs::read_to_string(&pid_file)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        assert!(
            within(|| {
                let out = std::process::Command::new("ps")
                    .args(["-o", "ppid=", "-p", &shell.to_string()])
                    .output()
                    .unwrap();
                String::from_utf8_lossy(&out.stdout).trim() != std::process::id().to_string()
            }),
            "the exited shell was never reaped"
        );
        state.end_all_terminals();
    }

    #[test]
    fn a_shell_that_exits_at_once_delivers_its_last_output_when_its_exit_is_seen_first() {
        exits_at_once(First::ExitCallback);
    }

    #[test]
    fn a_shell_that_exits_at_once_delivers_its_last_output_when_registered_first() {
        exits_at_once(First::Registration);
    }

    /// Opens, through the real wiring, a stand-in that waits for input and prints
    /// nothing; returns what reaches the interface.
    fn open_idle(state: &AppState, id: RepoId) -> (u32, Arc<Mutex<Vec<Vec<u8>>>>) {
        let sent = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let record = sent.clone();
        let env = HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())]);
        let term = open_terminal(
            state,
            id,
            |root, on_data, on_exit| {
                TermSession::open_shell(
                    Path::new("/bin/cat"),
                    &[],
                    root,
                    &env,
                    80,
                    24,
                    on_data,
                    on_exit,
                )
            },
            move |m| {
                record.lock().unwrap().push(m);
                true
            },
            |_| {},
        )
        .unwrap();
        (term, sent)
    }

    #[test]
    fn a_session_the_core_ends_sends_the_exit_marker_once() {
        let _watchdog = watchdog(Duration::from_secs(60), "the core ends a session");
        let (_dir, state, id) = one_tab();
        let markers = |sent: &Mutex<Vec<Vec<u8>>>| {
            sent.lock().unwrap().iter().filter(|m| m.is_empty()).count()
        };
        // Closed.
        let (term, closed) = open_idle(&state, id);
        state.term_close(term).unwrap();
        assert!(within(|| markers(&closed) == 1), "no marker after a close");
        // Replaced by a new session for the same tab.
        let (_, replaced) = open_idle(&state, id);
        let (_, newer) = open_idle(&state, id);
        assert!(
            within(|| markers(&replaced) == 1),
            "no marker after a replace"
        );
        // Every terminal ended (the tab gone, the app's exit).
        state.end_all_terminals();
        assert!(
            within(|| markers(&newer) == 1),
            "no marker after the end of all"
        );
        std::thread::sleep(Duration::from_millis(200));
        for sent in [&closed, &replaced, &newer] {
            assert_eq!(markers(sent), 1, "the marker went out more than once");
        }
    }

    #[test]
    fn sizes_from_the_interface_are_clamped() {
        assert_eq!(dimension(0), 1);
        assert_eq!(dimension(80), 80);
        assert_eq!(dimension(u32::MAX), u16::MAX);
    }
}

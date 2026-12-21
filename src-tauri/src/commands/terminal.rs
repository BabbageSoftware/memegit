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

use memegit_core::terminal::{OUTPUT_WINDOW, OutputWindow, TermSession};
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
        let state = handle.state::<AppState>();
        state.term_open(id, |root, term, window| {
            let tx = spawn_pump(window, move |bytes| on_data.send(TermBytes(bytes)).is_ok())?;
            let exit_tx = tx.clone();
            let exit_app = handle.clone();
            TermSession::open(
                root,
                &env,
                dimension(cols),
                dimension(rows),
                move |bytes| {
                    // Fails only once the pump has stopped (the session ended).
                    let _ = tx.send(Some(bytes));
                },
                move || {
                    let _ = exit_tx.send(None);
                    // Ends what the shell left running; already gone if it was replaced.
                    let _ = exit_app.state::<AppState>().term_close(term);
                },
            )
        })
    })
    .await
}

/// Sends `data` to session `term` as typed input, off the async runtime's threads: it
/// waits while the terminal's input buffer is full.
#[tauri::command]
pub async fn term_write(
    state: State<'_, AppState>,
    term: u32,
    data: Vec<u8>,
) -> Result<(), CoreError> {
    let session = state.term(term)?;
    blocking(move || session.write(&data)).await
}

/// Sets session `term`'s size in columns and rows.
#[tauri::command]
pub async fn term_resize(
    state: State<'_, AppState>,
    term: u32,
    cols: u32,
    rows: u32,
) -> Result<(), CoreError> {
    state.term(term)?.resize(dimension(cols), dimension(rows))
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

/// A new output window for a session.
pub(crate) fn output_window() -> Arc<OutputWindow> {
    Arc::new(OutputWindow::new(OUTPUT_WINDOW))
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
        })?
}

/// Sends what arrives on `rx` through `send`, joining queued chunks into messages of up
/// to [`MESSAGE_LIMIT`] bytes (plus at most one chunk), each only once it fits in
/// `window`. `None` (the shell exited) is sent as an empty message, after everything
/// before it, and ends the pump; so do the queue closing, the window closing (the
/// session ended), and `send` failing (the window is gone).
fn pump(rx: Receiver<Output>, window: &OutputWindow, mut send: impl FnMut(Vec<u8>) -> bool) {
    while let Ok(first) = rx.recv() {
        let Some(mut message) = first else {
            send(Vec::new());
            return;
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
        if !window.take(message.len()) || !send(message) {
            return;
        }
        if exited {
            send(Vec::new());
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memegit_core::terminal::READ_CHUNK;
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
        let dir = tempfile::tempdir().unwrap();
        let window = output_window();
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

    #[test]
    fn sizes_from_the_interface_are_clamped() {
        assert_eq!(dimension(0), 1);
        assert_eq!(dimension(80), 80);
        assert_eq!(dimension(u32::MAX), u16::MAX);
    }
}

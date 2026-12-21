//! The built-in terminal: four commands, and nothing else, between the interface and a
//! tab's shell. `term_open` takes the repository's id (never a path) and starts the
//! session in that repository's root; the others act only on a session id `term_open`
//! returned, and refuse any other.
//!
//! Output goes to the interface through `on_data`, bounded all the way: the session
//! reads at most [`READ_CHUNK`](memegit_core::terminal::READ_CHUNK) bytes at a time into a queue of [`QUEUE_CHUNKS`]
//! chunks; when the queue is full the reader waits, so the shell's writes block (the
//! back-pressure is the shell's own). A pump thread joins what is queued into messages
//! of up to [`MESSAGE_LIMIT`] bytes and sends at most [`RATE`] bytes a second, so a
//! flood (`yes`, a large `cat`) reaches the window at a pace it parses and draws without
//! falling behind. An empty message means the shell has exited; nothing follows it.

use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use memegit_core::terminal::TermSession;
use memegit_core::{CoreError, ErrorKind};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, State};

use crate::state::{AppState, RepoId};

/// Chunks of output waiting for the pump; the reader waits beyond this.
const QUEUE_CHUNKS: usize = 16;

/// The pump stops joining chunks into a message once it holds this many bytes.
const MESSAGE_LIMIT: usize = 64 * 1024;

/// The most output sent to the window per second.
const RATE: usize = 4 * 1024 * 1024;

/// A chunk of output waiting for the pump; `None` once the shell has exited.
type Output = Option<Vec<u8>>;

/// Starts a terminal for repository `id` in its root, `cols` × `rows` in size, with
/// the user's login shell and environment. A session the tab already has is replaced
/// and ended. Returns the new session's id.
#[tauri::command]
pub async fn term_open(
    app: AppHandle,
    id: RepoId,
    cols: u32,
    rows: u32,
    on_data: Channel<Vec<u8>>,
) -> Result<u32, CoreError> {
    let env = app.state::<AppState>().terminal_env()?.get().await;
    let handle = app.clone();
    blocking(move || {
        let state = handle.state::<AppState>();
        state.term_open(id, |root, term| {
            let (tx, rx) = sync_channel::<Output>(QUEUE_CHUNKS);
            std::thread::Builder::new()
                .name("memegit-term-pump".into())
                .spawn(move || pump(rx, RATE, |message| on_data.send(message).is_ok()))
                .map_err(|e| CoreError {
                    kind: ErrorKind::Io,
                    message: "The terminal could not start sending its output.".into(),
                    detail: Some(e.to_string()),
                })?;
            let exit_tx = tx.clone();
            let exit_app = handle.clone();
            TermSession::open(
                root,
                &env,
                dimension(cols),
                dimension(rows),
                move |bytes| {
                    // Fails only once the pump has stopped (the window is gone).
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

/// Ends session `term` and everything its shell started.
#[tauri::command]
pub async fn term_close(state: State<'_, AppState>, term: u32) -> Result<(), CoreError> {
    state.term_close(term)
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
/// to [`MESSAGE_LIMIT`] bytes (plus at most one chunk) and pacing them to `rate` bytes
/// a second. `None` (the shell exited) is sent as an empty message, after everything
/// before it, and ends the pump; so does the queue closing, or `send` failing.
fn pump(rx: Receiver<Output>, rate: usize, mut send: impl FnMut(Vec<u8>) -> bool) {
    let mut free_at = Instant::now();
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
        let now = Instant::now();
        if free_at > now {
            std::thread::sleep(free_at - now);
        }
        free_at = free_at.max(now) + Duration::from_secs_f64(message.len() as f64 / rate as f64);
        if !send(message) {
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
    use std::sync::mpsc::SyncSender;

    fn queue() -> (SyncSender<Output>, Receiver<Output>) {
        sync_channel(QUEUE_CHUNKS)
    }

    #[test]
    fn the_pump_joins_queued_chunks_and_ends_with_the_exit_marker() {
        let (tx, rx) = queue();
        for chunk in [b"ab".to_vec(), b"cd".to_vec(), b"ef".to_vec()] {
            tx.send(Some(chunk)).unwrap();
        }
        tx.send(None).unwrap();
        let mut sent = Vec::new();
        pump(rx, RATE, |m| {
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
        pump(rx, usize::MAX, |m| {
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
    fn the_pump_paces_output_to_its_rate() {
        let (tx, rx) = queue();
        for _ in 0..3 {
            tx.send(Some(vec![b'y'; MESSAGE_LIMIT])).unwrap();
        }
        drop(tx);
        let started = Instant::now();
        let mut sent = 0;
        // 1 MiB/s: the second message may go after 62.5 ms, the third after 125 ms.
        pump(rx, 1024 * 1024, |m| {
            sent += m.len();
            true
        });
        assert_eq!(sent, 3 * MESSAGE_LIMIT);
        assert!(
            started.elapsed() >= Duration::from_millis(120),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn the_pump_stops_when_the_window_is_gone() {
        let (tx, rx) = queue();
        tx.send(Some(b"x".to_vec())).unwrap();
        let mut calls = 0;
        pump(rx, RATE, |_| {
            calls += 1;
            false
        });
        assert_eq!(calls, 1);
        assert!(tx.send(Some(b"y".to_vec())).is_err(), "the queue is closed");
    }

    #[test]
    fn sizes_from_the_interface_are_clamped() {
        assert_eq!(dimension(0), 1);
        assert_eq!(dimension(80), 80);
        assert_eq!(dimension(u32::MAX), u16::MAX);
    }
}

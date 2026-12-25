//! The built-in terminal (§7.6): a shell in a pseudo-terminal, its output handed to a
//! callback in chunks, its input and size set by the caller.
//!
//! Two threads per session. The reader reads the output, at most [`READ_CHUNK`] bytes at
//! a time, and hands each chunk over through a queue of [`HANDOFF_CHUNKS`]; the delivery
//! thread passes them, in order, to `on_data`, then calls `on_exit` if the shell exited
//! by itself. A slow `on_data` fills the queue and the reader waits, so the shell waits
//! (its writes block): nothing here queues without bound.
//!
//! Ending a session (drop, [`TermSession::end`], or the app's exit hook, which ends every
//! shell still running through [`platform::TermProcess`]) ends the shell's whole session
//! of processes, jobs included. From then on the reader never waits for `on_data`: it
//! reads and drops the output until the shell has been reaped (a killed process that
//! holds the terminal may finish exiting only once its output has been read), so ending
//! never depends on the consumer. The reader stops draining [`DISCARD_LIMIT`] after the
//! session ended even if the shell is still not reaped; that is the only limit enforced
//! here: reaping itself (`wait4`) has none. A shell that exited by itself while its
//! session stays open is drained with no limit and no timer, so the jobs it left never
//! stall on a full terminal; the delivery thread has ended by then. `on_data` should still
//! return once the session has ended; the delivery thread passes nothing more to it and
//! ends when it does.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, PtySize};

use crate::platform::{self, PtyReader, PtyWake, PtyWaker, PtyWriter, TermProcess};
use crate::{CoreError, ErrorKind, Result};

/// The most output handed to `on_data` at once.
pub const READ_CHUNK: usize = 16 * 1024;

/// The longest the reader waits for output before looking up: to stop once the session
/// has ended, and to notice a shell that exited while a job it left holds the terminal
/// open. It also checks whether the shell has exited after every read.
const POLL: Duration = Duration::from_millis(100);

/// After the shell exits, how many more reads of output already written are passed on
/// before `on_exit`; bounded, so a job left flooding the terminal cannot hold it off.
const DRAIN_READS: usize = 16;

/// Chunks read and not yet passed to `on_data`; the reader waits beyond this.
pub const HANDOFF_CHUNKS: usize = 4;

/// While the hand-off queue is full, how often the reader looks whether the session has
/// ended.
const HANDOFF_WAIT: Duration = Duration::from_millis(5);

/// After the session ends, the longest the reader goes on draining output so the shell's
/// processes can finish exiting: past the ending's grace period and kill, with room.
/// Counted from the session's end, never from a shell's own exit.
pub const DISCARD_LIMIT: Duration = Duration::from_secs(5);

/// How long each wait for output lasts while draining.
const DISCARD_POLL: Duration = Duration::from_millis(20);

/// After input or a resize fails, how long to look whether the shell has exited: the
/// kernel takes the terminal from the shell as it exits (calls on it then fail), a
/// moment before the exit can be seen.
const GONE_WITHIN: Duration = Duration::from_millis(250);

/// What the terminal is, for programs run in it.
const TERM: &str = "xterm-256color";

/// A shell running in a pseudo-terminal. Dropping it ends the shell and everything it
/// started.
pub struct TermSession {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: Mutex<PtyWriter>,
    process: TermProcess,
    /// Set once the session has been ended; the reader stops at its next look.
    ended: Arc<AtomicBool>,
    /// Wakes the reader when the session ends while it waits with no time limit.
    waker: PtyWaker,
}

impl TermSession {
    /// Starts the user's login shell ([`platform::default_shell`], with `-l`) in `cwd`
    /// with `env` plus `TERM=xterm-256color`, in a terminal of `cols` × `rows`.
    ///
    /// `on_data` receives the output, in order, in chunks of at most [`READ_CHUNK`]
    /// bytes, never empty; `on_exit` is called once after the last chunk if the shell
    /// exits by itself and the session was not ended before all its output was passed
    /// on. Both run on the session's delivery thread and are dropped when it ends, which
    /// is once the reader has ended and `on_data` has returned. `on_data` may wait (that
    /// holds the shell back), but should return once the session has ended.
    pub fn open(
        cwd: &Path,
        env: &HashMap<String, String>,
        cols: u16,
        rows: u16,
        on_data: impl Fn(Vec<u8>) + Send + 'static,
        on_exit: impl FnOnce() + Send + 'static,
    ) -> Result<TermSession> {
        let shell = platform::default_shell();
        Self::open_shell(&shell, &["-l"], cwd, env, cols, rows, on_data, on_exit)
    }

    /// [`TermSession::open`] with the shell and its arguments given, so tests never run
    /// the user's own shell or startup files.
    #[expect(clippy::too_many_arguments, reason = "open's arguments plus the shell")]
    pub fn open_shell(
        shell: &Path,
        args: &[&str],
        cwd: &Path,
        env: &HashMap<String, String>,
        cols: u16,
        rows: u16,
        on_data: impl Fn(Vec<u8>) + Send + 'static,
        on_exit: impl FnOnce() + Send + 'static,
    ) -> Result<TermSession> {
        if !cwd.is_dir() {
            return Err(CoreError {
                kind: ErrorKind::Io,
                message: "The terminal cannot start: the repository folder is missing.".into(),
                detail: Some(cwd.display().to_string()),
                log_entry: None,
            });
        }
        let failed = |what: &str, e: &dyn std::fmt::Display| CoreError {
            kind: ErrorKind::Io,
            message: format!("The terminal could not {what}."),
            detail: Some(e.to_string()),
            log_entry: None,
        };
        let pair = portable_pty::native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| failed("open a pseudo-terminal", &e))?;
        let mut cmd = CommandBuilder::new(shell);
        cmd.args(args);
        cmd.cwd(cwd);
        // Only what is given: never the app's own environment. The values are never
        // logged or put in an error (they can hold tokens).
        cmd.env_clear();
        for (key, value) in env {
            cmd.env(key, value);
        }
        cmd.env("TERM", TERM);
        let child = pair.slave.spawn_command(cmd).map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: format!(
                "The terminal could not start the shell {}.",
                shell.display()
            ),
            detail: Some(e.to_string()),
            log_entry: None,
        })?;
        // Only the shell holds the terminal's other side, so its end is seen.
        drop(pair.slave);
        let process = match TermProcess::adopt(child) {
            Some(process) => process,
            None => {
                return Err(CoreError::new(
                    ErrorKind::Io,
                    "The terminal's shell has no process id.",
                ));
            }
        };
        let streams = platform::pty_reader(&*pair.master).and_then(|r| {
            let w = platform::pty_writer(&*pair.master)?;
            Ok((r, w, platform::pty_wake()?))
        });
        let (reader, writer, (waker, wake)) = match streams {
            Ok(streams) => streams,
            Err(e) => {
                process.end();
                return Err(failed("open its input and output", &e));
            }
        };
        let ended = Arc::new(AtomicBool::new(false));
        let stop = Stop {
            ended: ended.clone(),
            process: process.clone(),
        };
        let (tx, rx) = std::sync::mpsc::sync_channel(HANDOFF_CHUNKS);
        let deliver_stop = stop.clone();
        let delivery = std::thread::Builder::new()
            .name("memegit-term-deliver".into())
            .spawn(move || deliver(rx, &deliver_stop, on_data, on_exit));
        if let Err(e) = delivery {
            process.end();
            return Err(failed("start passing on its output", &e));
        }
        let watch = Reader {
            reader,
            stop,
            tx: Some(tx),
            wake,
        };
        let started = std::thread::Builder::new()
            .name("memegit-term-read".into())
            .spawn(move || watch.run());
        if let Err(e) = started {
            process.end();
            return Err(failed("start reading its output", &e));
        }
        Ok(TermSession {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            process,
            ended,
            waker,
        })
    }

    /// Sends `data` to the shell as typed input. Waits while the terminal's input buffer
    /// is full; ending the session ends the wait.
    ///
    /// `Ok(false)` once the session has ended, or when the write fails because the
    /// shell is gone (it exited by itself, and the session is not ended yet): the input
    /// is dropped, and so will all later input be. That is not a failure: it happens to
    /// input typed as the shell exits. An error is a failure while the shell runs.
    pub fn write(&self, data: &[u8]) -> Result<bool> {
        if self.has_ended() {
            return Ok(false);
        }
        // Bound first, so the writer is free again while `shell_gone` looks.
        let written = lock(&self.writer).write_all(data);
        match written {
            Ok(()) => Ok(true),
            Err(_) if self.shell_gone() => Ok(false),
            Err(e) => Err(CoreError {
                kind: ErrorKind::Io,
                message: "Could not send input to the terminal.".into(),
                detail: Some(e.to_string()),
                log_entry: None,
            }),
        }
    }

    /// Sets the terminal's size; the shell and the program in front get `SIGWINCH`.
    /// `Ok(false)` once the session has ended or the shell is gone, as for
    /// [`TermSession::write`].
    pub fn resize(&self, cols: u16, rows: u16) -> Result<bool> {
        if self.has_ended() {
            return Ok(false);
        }
        // Bound first, so the terminal is free again while `shell_gone` looks.
        let resized = lock(&self.master).resize(size(cols, rows));
        match resized {
            Ok(()) => Ok(true),
            Err(_) if self.shell_gone() => Ok(false),
            Err(e) => Err(CoreError {
                kind: ErrorKind::Io,
                message: "Could not resize the terminal.".into(),
                detail: Some(e.to_string()),
                log_entry: None,
            }),
        }
    }

    /// True once the shell has exited by itself (the session may still hold it unreaped
    /// until it is ended).
    pub fn exited(&self) -> bool {
        self.process.exited()
    }

    /// Ends the session now: the shell and everything it started are ended (see
    /// [`TermProcess::end`]) and the reader stops. Later calls do nothing; dropping
    /// the session calls this.
    pub fn end(&self) {
        if !self.ended.swap(true, Ordering::SeqCst) {
            self.process.end();
            self.waker.wake();
        }
    }

    /// After a call on the terminal failed: true if the session has ended or the shell
    /// has exited, looking for up to [`GONE_WITHIN`] (the terminal fails a moment before
    /// the shell's exit can be seen). Never reaps and never waits on the
    /// shell's lock. A shell still running after that is not gone, so the failure is
    /// a real one; a shell that exits within it ended the input anyway.
    fn shell_gone(&self) -> bool {
        let deadline = std::time::Instant::now() + GONE_WITHIN;
        loop {
            if self.has_ended() || self.exited() {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

impl Drop for TermSession {
    fn drop(&mut self) {
        self.end();
    }
}

/// When a session's threads stop passing output on: once the session has been ended by
/// any path (its own end, or the exit hook ending its shell).
#[derive(Clone)]
struct Stop {
    ended: Arc<AtomicBool>,
    process: TermProcess,
}

impl Stop {
    fn now(&self) -> bool {
        self.ended.load(Ordering::SeqCst) || self.process.ending()
    }
}

/// What the reader hands to the delivery thread.
enum Handoff {
    Data(Vec<u8>),
    /// The shell exited by itself; nothing follows.
    Exit,
}

/// The session's delivery thread: passes the output on, then `on_exit`, unless the session
/// ends first (then it passes nothing more on).
fn deliver(
    rx: std::sync::mpsc::Receiver<Handoff>,
    stop: &Stop,
    on_data: impl Fn(Vec<u8>),
    on_exit: impl FnOnce(),
) {
    let mut on_exit = Some(on_exit);
    for item in rx {
        if stop.now() {
            continue; // drained and dropped until the reader ends
        }
        match item {
            Handoff::Data(bytes) => on_data(bytes),
            Handoff::Exit => {
                if let Some(on_exit) = on_exit.take() {
                    on_exit();
                }
            }
        }
    }
}

/// The session's reader thread.
struct Reader {
    reader: PtyReader,
    stop: Stop,
    /// `None` once nothing more is handed over: the delivery thread then ends.
    tx: Option<std::sync::mpsc::SyncSender<Handoff>>,
    /// Woken when the session ends, for a wait with no time limit.
    wake: PtyWake,
}

impl Reader {
    /// Hands output over until the session ends or the shell exits (then hands over what
    /// it had written and the exit); then drops what is still written until the shell
    /// has been reaped.
    fn run(mut self) {
        let mut buf = vec![0u8; READ_CHUNK];
        while !self.stop.now() {
            let read = self.reader.read_within(&mut buf, POLL);
            let more = match read {
                Ok(Some(0)) => false,
                Ok(Some(n)) => self.hand(Handoff::Data(buf[..n].to_vec())),
                Ok(None) => true,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => true,
                // The terminal hung up: nothing holds its other side any more.
                Err(_) => false,
            };
            if self.stop.now() {
                break;
            }
            // Asked after every read, not only when output pauses: a job the shell left
            // may keep printing after the shell exits.
            if !more || self.stop.process.exited() {
                for _ in 0..DRAIN_READS {
                    match self.reader.read_within(&mut buf, Duration::ZERO) {
                        Ok(Some(n)) if n > 0 => {
                            if !self.hand(Handoff::Data(buf[..n].to_vec())) {
                                break;
                            }
                        }
                        _ => break,
                    }
                }
                self.hand(Handoff::Exit);
                break;
            }
        }
        // The delivery thread passes on what it holds and ends, dropping the callbacks,
        // while the reader may go on draining for as long as the session stays open.
        self.tx = None;
        self.discard_until_reaped(&mut buf);
    }

    /// Hands `item` to the delivery thread, waiting while its queue is full. False once
    /// the session has ended (the item is dropped) or the delivery thread is gone.
    fn hand(&self, mut item: Handoff) -> bool {
        let Some(tx) = &self.tx else {
            return false;
        };
        loop {
            match tx.try_send(item) {
                Ok(()) => return true,
                Err(std::sync::mpsc::TrySendError::Full(back)) => {
                    if self.stop.now() {
                        return false;
                    }
                    item = back;
                    std::thread::sleep(HANDOFF_WAIT);
                }
                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return false,
            }
        }
    }

    /// Reads and drops what the shell's processes still write until the shell has been
    /// reaped, or for at most [`DISCARD_LIMIT`] after the session ended. A killed process
    /// that holds the terminal finishes exiting only once its output has been read;
    /// without this the shell could never be reaped. While the session stays open (its
    /// shell exited by itself), there is no limit: a job the shell left must not stall.
    fn discard_until_reaped(&mut self, buf: &mut [u8]) {
        let mut deadline = None;
        while !self.stop.process.reaped() {
            let read = if self.stop.now() {
                let due =
                    *deadline.get_or_insert_with(|| std::time::Instant::now() + DISCARD_LIMIT);
                if std::time::Instant::now() >= due {
                    return;
                }
                self.reader.read_within(buf, DISCARD_POLL)
            } else {
                // No timer while the session stays open: output, the terminal's hang-up or
                // the session's end wakes the reader, so an idle tab stays idle.
                self.reader.read_or_woken(buf, &self.wake)
            };
            match read {
                Ok(Some(0)) => return,
                Err(e) if e.kind() != std::io::ErrorKind::Interrupted => return,
                _ => {}
            }
        }
    }
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

/// Locks `mutex`, also after a thread panicked holding it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The usual size of an [`OutputWindow`]: output sent and not yet acknowledged.
pub const OUTPUT_WINDOW: usize = 1024 * 1024;

/// Flow control between a session's output and whoever displays it: at most `size`
/// bytes may be sent and not yet acknowledged. A sender that would go beyond waits for
/// acknowledgements (and so, through the session's reader, does the shell), which bounds
/// every queue on the way to the display by the window.
pub struct OutputWindow {
    size: usize,
    state: Mutex<WindowState>,
    room: Condvar,
}

#[derive(Default)]
struct WindowState {
    outstanding: usize,
    closed: bool,
}

impl OutputWindow {
    pub fn new(size: usize) -> OutputWindow {
        OutputWindow {
            size,
            state: Mutex::new(WindowState::default()),
            room: Condvar::new(),
        }
    }

    /// Waits until `n` more bytes fit in the window, then counts them as sent. A
    /// message larger than the window goes alone, once nothing is outstanding. False
    /// (nothing counted) once the window is closed.
    pub fn take(&self, n: usize) -> bool {
        let mut state = lock(&self.state);
        while !state.closed && state.outstanding > 0 && state.outstanding + n > self.size {
            state = self.room.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        if state.closed {
            return false;
        }
        state.outstanding += n;
        true
    }

    /// `n` bytes have been displayed. Clamped to what is outstanding: an acknowledgement
    /// never opens the window beyond its size.
    pub fn ack(&self, n: usize) {
        let mut state = lock(&self.state);
        state.outstanding -= n.min(state.outstanding);
        self.room.notify_all();
    }

    /// Bytes sent and not yet acknowledged.
    pub fn outstanding(&self) -> usize {
        lock(&self.state).outstanding
    }

    /// Ends the flow: a waiting sender returns at once, and nothing more is sent.
    pub fn close(&self) {
        lock(&self.state).closed = true;
        self.room.notify_all();
    }
}

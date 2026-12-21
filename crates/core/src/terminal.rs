//! The built-in terminal (§7.6): a shell in a pseudo-terminal, its output handed to a
//! callback in chunks, its input and size set by the caller.
//!
//! One thread per session reads the output, at most [`READ_CHUNK`] bytes at a time, and
//! hands each chunk to `on_data` before reading the next: a slow `on_data` makes the
//! shell wait (the terminal's own buffer fills and its writes block), so nothing here
//! queues output. The thread ends when the session ends or the shell exits, closing its
//! descriptor; it never outlives the session by more than [`POLL`].
//!
//! Ending a session (drop or [`TermSession::end`]) ends the shell's whole session of
//! processes, jobs included, through [`platform::TermProcess`]; the app's exit hook does
//! the same for a session still open when the app exits.

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use portable_pty::{CommandBuilder, MasterPty, PtySize};

use crate::platform::{self, PtyReader, PtyWriter, TermProcess};
use crate::{CoreError, ErrorKind, Result};

/// The most output handed to `on_data` at once.
pub const READ_CHUNK: usize = 16 * 1024;

/// How often the reader looks up from waiting for output: to stop once the session has
/// ended, and to notice a shell that exited while a job it left holds the terminal open.
const POLL: Duration = Duration::from_millis(100);

/// After the shell exits, how many more reads of output already written are passed on
/// before `on_exit`; bounded, so a job left flooding the terminal cannot hold it off.
const DRAIN_READS: usize = 16;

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
}

impl TermSession {
    /// Starts the user's login shell ([`platform::default_shell`], with `-l`) in `cwd`
    /// with `env` plus `TERM=xterm-256color`, in a terminal of `cols` × `rows`.
    ///
    /// `on_data` receives the output, in order, in chunks of at most [`READ_CHUNK`]
    /// bytes, never empty; `on_exit` is called once after the last chunk if the shell
    /// exits by itself (not when the session is ended). Both run on the session's
    /// reader thread and are dropped when it ends.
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
            });
        }
        let failed = |what: &str, e: &dyn std::fmt::Display| CoreError {
            kind: ErrorKind::Io,
            message: format!("The terminal could not {what}."),
            detail: Some(e.to_string()),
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
        let streams = platform::pty_reader(&*pair.master)
            .and_then(|r| platform::pty_writer(&*pair.master).map(|w| (r, w)));
        let (reader, writer) = match streams {
            Ok(streams) => streams,
            Err(e) => {
                process.end();
                return Err(failed("open its input and output", &e));
            }
        };
        let ended = Arc::new(AtomicBool::new(false));
        let watch = Reader {
            reader,
            process: process.clone(),
            ended: ended.clone(),
        };
        let started = std::thread::Builder::new()
            .name("memegit-term-read".into())
            .spawn(move || watch.run(on_data, on_exit));
        if let Err(e) = started {
            process.end();
            return Err(failed("start reading its output", &e));
        }
        Ok(TermSession {
            master: Mutex::new(pair.master),
            writer: Mutex::new(writer),
            process,
            ended,
        })
    }

    /// Sends `data` to the shell as typed input. Waits while the terminal's input buffer
    /// is full; ending the session ends the wait.
    pub fn write(&self, data: &[u8]) -> Result<()> {
        self.check_open()?;
        lock(&self.writer).write_all(data).map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: "Could not send input to the terminal.".into(),
            detail: Some(e.to_string()),
        })
    }

    /// Sets the terminal's size; the shell and the program in front get `SIGWINCH`.
    pub fn resize(&self, cols: u16, rows: u16) -> Result<()> {
        self.check_open()?;
        lock(&self.master)
            .resize(size(cols, rows))
            .map_err(|e| CoreError {
                kind: ErrorKind::Io,
                message: "Could not resize the terminal.".into(),
                detail: Some(e.to_string()),
            })
    }

    /// Ends the session now: the shell and everything it started are ended (see
    /// [`TermProcess::end`]) and the reader stops. Later calls do nothing; dropping
    /// the session calls this.
    pub fn end(&self) {
        if !self.ended.swap(true, Ordering::SeqCst) {
            self.process.end();
        }
    }

    fn check_open(&self) -> Result<()> {
        if self.ended.load(Ordering::SeqCst) {
            return Err(CoreError::new(ErrorKind::Io, "This terminal has ended."));
        }
        Ok(())
    }
}

impl Drop for TermSession {
    fn drop(&mut self) {
        self.end();
    }
}

/// The session's reader thread.
struct Reader {
    reader: PtyReader,
    process: TermProcess,
    ended: Arc<AtomicBool>,
}

impl Reader {
    /// Passes output to `on_data` until the session ends (then returns at once) or the
    /// shell exits (then passes on what it had written and calls `on_exit`).
    fn run(mut self, on_data: impl Fn(Vec<u8>), on_exit: impl FnOnce()) {
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            if self.ended.load(Ordering::SeqCst) {
                return;
            }
            match self.reader.read_within(&mut buf, POLL) {
                Ok(Some(0)) => break,
                Ok(Some(n)) => on_data(buf[..n].to_vec()),
                // A job the shell left may hold the terminal open after the shell exits.
                Ok(None) if self.process.exited() => {
                    for _ in 0..DRAIN_READS {
                        match self.reader.read_within(&mut buf, Duration::ZERO) {
                            Ok(Some(n)) if n > 0 => on_data(buf[..n].to_vec()),
                            _ => break,
                        }
                    }
                    break;
                }
                Ok(None) => {}
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                // The terminal hung up: nothing holds its other side any more.
                Err(_) => break,
            }
        }
        if !self.ended.load(Ordering::SeqCst) {
            on_exit();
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

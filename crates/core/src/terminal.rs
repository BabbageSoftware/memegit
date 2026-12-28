//! The built-in terminal: a shell in a pseudo-terminal, its output handed to a
//! callback in chunks, its input and size set by the caller.
//!
//! Three threads per session. The reader reads the output, at most [`READ_CHUNK`] bytes
//! at a time, and hands each chunk over through a queue of [`HANDOFF_CHUNKS`]; the
//! delivery thread passes them, in order, to `on_data`, then calls `on_exit` if the shell
//! exited by itself. A slow `on_data` fills the queue and the reader waits, so the shell
//! waits (its writes block): nothing here queues without bound. The third only waits for
//! the shell to exit and then wakes the reader, so an idle tab wakes on no timer: the
//! reader sleeps until output, the terminal's hang-up, the shell's exit or the session's
//! end.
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

/// After the shell exits, how many more reads of output already written are passed on
/// before `on_exit`; bounded, so a job left flooding the terminal cannot hold it off.
const DRAIN_READS: usize = 16;

/// Chunks read and not yet passed to `on_data`; the reader waits beyond this.
pub const HANDOFF_CHUNKS: usize = 4;

/// While the hand-off queue is full and the delivery thread takes nothing, how often the
/// reader looks whether the app's exit hook has begun ending the shell (which wakes
/// nobody). The delivery thread taking a chunk and the session's end wake it at once.
const HANDOFF_WAIT: Duration = Duration::from_millis(100);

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
    /// The terminal's master side, locked only to resize it; taken out only by the drop,
    /// which closes it through [`platform::drop_master`].
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    /// The shell's input; locked for one whole write, so two inputs never interleave.
    writer: Mutex<PtyWriter>,
    /// The shell's process, which ending the session ends with everything it started.
    process: TermProcess,
    /// Set once the session has been ended; the reader stops at its next look.
    ended: Arc<AtomicBool>,
    /// Wakes the reader when the session ends while it waits with no time limit.
    waker: Arc<PtyWaker>,
    /// Wakes the reader when the session ends while it waits for room in the hand-off
    /// queue.
    room: Arc<Room>,
    /// Set by the exit watch once the shell has exited.
    exit: Arc<ExitSeen>,
}

/// Whether the session's exit watch saw the shell exit. Set before the watch wakes the
/// reader, so the reader always sees it: [`TermProcess::exited`] alone can answer false
/// for a moment while another thread holds the child (it does not wait for it), and the
/// watch wakes the reader only once.
#[derive(Default)]
struct ExitSeen {
    /// Set by the exit watch, before it wakes the reader.
    seen: AtomicBool,
    /// Tests only: the reader then ignores [`TermProcess::exited`], as when another
    /// thread holds the child at each look.
    #[cfg(test)]
    blind: AtomicBool,
}

impl ExitSeen {
    /// The shell has exited by itself: the exit watch saw it, or the process says so.
    fn shell_exited(&self, process: &TermProcess) -> bool {
        #[cfg(test)]
        if self.blind.load(Ordering::SeqCst) {
            return self.seen.load(Ordering::SeqCst);
        }
        self.seen.load(Ordering::SeqCst) || process.exited()
    }
}

impl TermSession {
    /// Starts the user's login shell ([`platform::terminal_shell`], with its arguments) in `cwd`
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
        let shell = platform::terminal_shell();
        // The system's arguments are plain words (`-l` on Unix).
        let args: Vec<std::borrow::Cow<'_, str>> =
            shell.args.iter().map(|a| a.to_string_lossy()).collect();
        let args: Vec<&str> = args.iter().map(|a| a.as_ref()).collect();
        Self::open_shell(
            &shell.program,
            &args,
            cwd,
            env,
            cols,
            rows,
            on_data,
            on_exit,
        )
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
                access: None,
            });
        }
        let failed = |what: &str, e: &dyn std::fmt::Display| CoreError {
            kind: ErrorKind::Io,
            message: format!("The terminal could not {what}."),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        };
        let pair = portable_pty::native_pty_system()
            .openpty(size(cols, rows))
            .map_err(|e| failed("open a pseudo-terminal", &e))?;
        // The master first, the slave second: dropped in reverse, the slave goes first, as
        // `PtyPair`'s own drop does. Every early return closes the master through
        // `platform::drop_master` (in place on Unix).
        let master = Closing(Some(pair.master));
        let slave = pair.slave;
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
        let child = slave.spawn_command(cmd).map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: format!(
                "The terminal could not start the shell {}.",
                shell.display()
            ),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?;
        // Only the shell holds the terminal's other side, so its end is seen.
        drop(slave);
        let process = match TermProcess::adopt(child) {
            Some(process) => process,
            None => {
                return Err(CoreError::new(
                    ErrorKind::Io,
                    "The terminal's shell has no process id.",
                ));
            }
        };
        let streams = platform::pty_reader(master.get()).and_then(|r| {
            let w = platform::pty_writer(master.get())?;
            Ok((r, w, platform::pty_wake()?))
        });
        let (reader, writer, (waker, wake)) = match streams {
            Ok(streams) => streams,
            Err(e) => {
                process.end();
                return Err(failed("open its input and output", &e));
            }
        };
        let waker = Arc::new(waker);
        let ended = Arc::new(AtomicBool::new(false));
        let room = Arc::new(Room::default());
        let exit = Arc::new(ExitSeen::default());
        let stop = Stop {
            ended: ended.clone(),
            process: process.clone(),
            room: room.clone(),
            exit: exit.clone(),
        };
        let (tx, rx) = std::sync::mpsc::sync_channel(HANDOFF_CHUNKS);
        let deliver_stop = stop.clone();
        let delivery = std::thread::Builder::new()
            .name("perseus-term-deliver".into())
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
            .name("perseus-term-read".into())
            .spawn(move || watch.run());
        if let Err(e) = started {
            process.end();
            return Err(failed("start reading its output", &e));
        }
        // The shell's exit wakes the reader: a job it left may hold the terminal open, so
        // no hang-up comes, and the reader waits on no timer.
        let (exit_process, exit_waker, exit_seen) = (process.clone(), waker.clone(), exit.clone());
        let exit_watch = std::thread::Builder::new()
            .name("perseus-term-exit".into())
            .spawn(move || {
                exit_process.wait_exited();
                // Before the wake: the reader looks at it once woken.
                exit_seen.seen.store(true, Ordering::SeqCst);
                exit_waker.wake();
            });
        if let Err(e) = exit_watch {
            process.end();
            waker.wake();
            return Err(failed("start watching its shell", &e));
        }
        Ok(TermSession {
            master: Mutex::new(master.take()),
            writer: Mutex::new(writer),
            process,
            ended,
            waker,
            room,
            exit,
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
                access: None,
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
        let resized = match lock(&self.master).as_ref() {
            Some(master) => master.resize(size(cols, rows)),
            None => return Ok(false),
        };
        match resized {
            Ok(()) => Ok(true),
            Err(_) if self.shell_gone() => Ok(false),
            Err(e) => Err(CoreError {
                kind: ErrorKind::Io,
                message: "Could not resize the terminal.".into(),
                detail: Some(e.to_string()),
                log_entry: None,
                access: None,
            }),
        }
    }

    /// True once the shell has exited by itself (the session may still hold it unreaped
    /// until it is ended).
    pub fn exited(&self) -> bool {
        self.exit.shell_exited(&self.process)
    }

    /// Ends the session now: the shell and everything it started are ended (see
    /// [`TermProcess::end`]) and the reader stops. Later calls do nothing; dropping
    /// the session calls this.
    pub fn end(&self) {
        if !self.ended.swap(true, Ordering::SeqCst) {
            self.process.end();
            self.waker.wake();
            self.room.changed();
        }
    }

    /// Tests only: from now on the reader learns of the shell's exit from the exit watch
    /// alone, never from `TermProcess::exited`.
    #[cfg(all(test, unix))]
    fn blind_to_process_exited(&self) {
        self.exit.blind.store(true, Ordering::SeqCst);
    }

    /// How many times the reader has woken so far: each wait for output that returned,
    /// and each wait for room in the hand-off queue that returned.
    #[cfg(all(test, unix))]
    fn reader_wakes(&self) -> usize {
        self.room.wakes.load(Ordering::SeqCst)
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

    /// True once this session has been ended through `TermSession::end` or its drop (not
    /// the exit hook: `Stop::now` sees that too).
    fn has_ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

impl Drop for TermSession {
    /// Ends the session, then closes the terminal ([`platform::drop_master`]: in place on
    /// Unix, as the field's own drop did; on Windows off this thread).
    fn drop(&mut self) {
        self.end();
        let master = self
            .master
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(master) = master {
            platform::drop_master(master);
        }
    }
}

/// A terminal's master side while [`TermSession::open_shell`] sets the session up: if it
/// returns early, the drop closes the terminal through [`platform::drop_master`] (in place
/// on Unix; on Windows off the calling thread).
struct Closing(Option<Box<dyn MasterPty + Send>>);

impl Closing {
    /// The master side. Present until [`Closing::take`], which consumes the guard.
    fn get(&self) -> &dyn MasterPty {
        match &self.0 {
            Some(master) => &**master,
            None => unreachable!("the master is taken only by `take`, which consumes the guard"),
        }
    }

    /// The master side, for the session to keep; the guard then closes nothing.
    fn take(mut self) -> Option<Box<dyn MasterPty + Send>> {
        self.0.take()
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(master) = self.0.take() {
            platform::drop_master(master);
        }
    }
}

/// When a session's threads stop passing output on: once the session has been ended by
/// any path (its own end, or the exit hook ending its shell).
#[derive(Clone)]
struct Stop {
    /// The session's own `ended` flag, shared with `TermSession`.
    ended: Arc<AtomicBool>,
    /// The shell, whose `ending` says the exit hook (or the session) began ending it.
    process: TermProcess,
    /// Room in the hand-off queue, and the session's end, as the reader waits for them.
    room: Arc<Room>,
    /// Whether the exit watch saw the shell exit.
    exit: Arc<ExitSeen>,
}

impl Stop {
    /// True once the session has been ended or its shell is being ended. Two atomic loads:
    /// cheap enough to ask after every read.
    fn now(&self) -> bool {
        self.ended.load(Ordering::SeqCst) || self.process.ending()
    }
}

/// What a reader waiting for room in the full hand-off queue waits on: a count of the
/// chunks the delivery thread has taken, bumped (and the reader woken) at each take and
/// at the session's end. No wake is lost: the reader reads the count before it tries the
/// queue and waits only while the count is still that.
#[derive(Default)]
struct Room {
    /// Hand-offs taken by the delivery thread (output or the exit), plus one for the
    /// session's end.
    taken: Mutex<u64>,
    /// Notified at each change of `taken`.
    change: Condvar,
    /// The reader's wakes, for tests that count them.
    #[cfg(test)]
    wakes: std::sync::atomic::AtomicUsize,
}

impl Room {
    /// The count now.
    fn seen(&self) -> u64 {
        *lock(&self.taken)
    }

    /// The delivery thread took a chunk, or the session ended: wakes a waiting reader.
    fn changed(&self) {
        *lock(&self.taken) += 1;
        self.change.notify_all();
    }

    /// Waits until the count is past `seen`, or [`HANDOFF_WAIT`] has gone by. False
    /// once `stop` says the session has ended.
    fn wait_past(&self, seen: u64, stop: &Stop) -> bool {
        let taken = lock(&self.taken);
        if *taken == seen && !stop.now() {
            let _ = self
                .change
                .wait_timeout_while(taken, HANDOFF_WAIT, |t| *t == seen && !stop.now());
            self.woke();
        }
        !stop.now()
    }

    /// Counts a wake of the reader (tests only).
    fn woke(&self) {
        #[cfg(test)]
        self.wakes.fetch_add(1, Ordering::SeqCst);
    }
}

/// What the reader hands to the delivery thread.
enum Handoff {
    /// One read of output: never empty, at most `READ_CHUNK` bytes.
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
        // Room in the queue: a reader waiting for it goes on.
        stop.room.changed();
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
    /// The terminal's output, read on this thread only.
    reader: PtyReader,
    /// When to stop handing output over, shared with the delivery thread.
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
            // No timer: output, the terminal's hang-up, the shell's exit (the exit watch)
            // or the session's end (`TermSession::end`) wakes the reader.
            let read = self.reader.read_or_woken(&mut buf, &self.wake);
            self.stop.room.woke();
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
            if !more || self.stop.exit.shell_exited(&self.stop.process) {
                // Each read waits [`platform::EXIT_DRAIN_WAIT`] at most (zero on Unix; on
                // Windows the pseudo console paints the last output after the exit), so the
                // drain waits at most `DRAIN_READS` times that in all.
                for _ in 0..DRAIN_READS {
                    match self.reader.read_within(&mut buf, platform::EXIT_DRAIN_WAIT) {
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
            let seen = self.stop.room.seen();
            match tx.try_send(item) {
                Ok(()) => return true,
                Err(std::sync::mpsc::TrySendError::Full(back)) => {
                    item = back;
                    if !self.stop.room.wait_past(seen, &self.stop) {
                        return false;
                    }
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

/// A terminal size of `cols` × `rows`, each at least 1 (a zero size is never sent).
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
    /// The most bytes sent and not yet acknowledged, except for one message larger than
    /// this, which goes alone.
    size: usize,
    /// What is outstanding, and whether the window is closed.
    state: Mutex<WindowState>,
    /// Notified at each acknowledgement and at the close, for a waiting sender.
    room: Condvar,
}

/// An `OutputWindow`'s state, under its lock.
#[derive(Default)]
struct WindowState {
    /// Bytes sent and not yet acknowledged.
    outstanding: usize,
    /// Set by `close`: nothing more is sent, and a waiting sender returns.
    closed: bool,
}

impl OutputWindow {
    /// An open window of `size` bytes with nothing outstanding; `OUTPUT_WINDOW` is the
    /// usual size.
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

// Unix only: each test runs a Unix program (`/bin/sh`, `/bin/cat`, `/usr/bin/yes`).
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Instant;

    fn env() -> HashMap<String, String> {
        HashMap::from([("PATH".to_string(), "/usr/bin:/bin".to_string())])
    }

    /// Polls `done` until it holds; false if it still does not after ten seconds.
    fn within(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// An idle tab: a shell that prints nothing and waits for input wakes its reader on
    /// no timer.
    #[test]
    fn an_idle_session_wakes_its_reader_on_no_timer() {
        let dir = tempfile::tempdir().unwrap();
        let session = TermSession::open_shell(
            Path::new("/bin/cat"),
            &[],
            dir.path(),
            &env(),
            80,
            24,
            |_| {},
            || {},
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let before = session.reader_wakes();
        std::thread::sleep(Duration::from_secs(1));
        let woke = session.reader_wakes() - before;
        assert_eq!(woke, 0, "the idle reader woke {woke} times in a second");
        // Input still comes back (the terminal echoes it), and its end still ends it.
        assert!(session.write(b"x\n").unwrap());
        assert!(within(|| session.reader_wakes() > before));
    }

    /// A consumer that holds the output back: the reader waits for room without waking
    /// every few milliseconds, and ending the session ends the wait at once.
    #[test]
    fn a_reader_waiting_for_room_wakes_rarely_and_ends_with_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let session = TermSession::open_shell(
            Path::new("/usr/bin/yes"),
            &[],
            dir.path(),
            &env(),
            80,
            24,
            move |_| {
                // Holds the first chunk until released: the queue fills behind it.
                let _ = lock(&release_rx).recv();
            },
            || {},
        )
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let before = session.reader_wakes();
        std::thread::sleep(Duration::from_secs(1));
        let woke = session.reader_wakes() - before;
        // The fallback look for the exit hook: about ten a second, never two hundred.
        assert!(
            woke <= 15,
            "the waiting reader woke {woke} times in a second"
        );
        let process = session.process.clone();
        session.end();
        drop(release_tx);
        assert!(
            within(|| process.reaped()),
            "the ended session's shell was not reaped"
        );
    }

    /// A shell that exits while a job it left holds the terminal open: its exit is still
    /// seen, though no hang-up comes and no timer runs.
    #[test]
    fn a_shell_that_exits_while_its_job_holds_the_terminal_is_seen_to_exit() {
        let dir = tempfile::tempdir().unwrap();
        let exits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = exits.clone();
        let session = TermSession::open_shell(
            Path::new("/bin/sh"),
            &["-c", "sleep 30 & echo started; exit 0"],
            dir.path(),
            &env(),
            80,
            24,
            |_| {},
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap();
        let started = Instant::now();
        assert!(
            within(|| exits.load(Ordering::SeqCst) == 1),
            "the exit was missed"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
        session.end();
    }

    /// The reader does not depend on `TermProcess::exited` answering true at the one
    /// moment it is woken (it answers false while another thread holds the child): the
    /// exit watch's own record is enough.
    #[test]
    fn an_exit_is_seen_even_when_the_process_cannot_be_asked_at_that_moment() {
        let dir = tempfile::tempdir().unwrap();
        let exits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = exits.clone();
        let session = TermSession::open_shell(
            Path::new("/bin/sh"),
            &["-c", "sleep 30 & sleep 0.5; exit 0"],
            dir.path(),
            &env(),
            80,
            24,
            |_| {},
            move || {
                counted.fetch_add(1, Ordering::SeqCst);
            },
        )
        .unwrap();
        session.blind_to_process_exited();
        assert!(
            within(|| exits.load(Ordering::SeqCst) == 1),
            "the exit was missed"
        );
        assert!(session.exited());
        session.end();
    }
}

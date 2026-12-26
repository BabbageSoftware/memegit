//! Windows: the terminal's output and input, and the wake that ends a wait for output.
//!
//! The design. `portable-pty`'s pseudo console (ConPTY) gives the output as the read end of
//! an anonymous pipe (`MasterPty::try_clone_reader`), which can only be read blocking: there
//! is no descriptor to poll beside a wake pipe, as Unix does. So:
//!
//! - A pump thread, started with the reader ([`pty_reader_fd`]), does the blocking reads and
//!   puts each chunk in a single slot, then waits until the slot has been emptied before it
//!   stores the next one. A manual-reset event, `ready`, is set exactly while the slot holds bytes or the
//!   end (the pipe closed, or a read failed); the slot, `ready` and the end change only
//!   under one lock, so `ready` is never set with nothing to take nor clear with something
//!   to take.
//! - The waker is an auto-reset event: [`wake`] sets it and never blocks; a wait that
//!   returns for it clears it, so one wake ends one wait (now, or the next one).
//! - [`PtyFd::read_or_woken`] waits on both events with no time limit
//!   (`WaitForMultipleObjects`, the wake first, so a wake wins as on Unix) and then takes
//!   from the slot; [`PtyFd::read_within`] waits on `ready` alone, with the time given. No
//!   wait ever ends on a timer of its own.
//!
//! No byte is lost: the pump stores a chunk only when the slot is empty, and a read takes
//! bytes out of it under the lock, leaving what does not fit `buf` for the next read; the
//! end is reported only once the slot is empty. Nothing hangs on close: a wake ends a
//! waiting read at once whatever the pump is doing; a closed pipe sets `ready` with the
//! end, and every later read answers `Ok(Some(0))` (after one `Err` if a read failed). The
//! pump itself ends when the pipe closes, which happens when the terminal's master side is
//! dropped (`ClosePseudoConsole`). Once its reader is dropped, the pump goes on reading and
//! dropping whatever still comes until then, never waiting for room: closing a pseudo
//! console can wait until its output has been read, and nothing else reads it then. At most
//! two chunks are held (the slot's and the one read ahead), so nothing queues without bound;
//! a consumer that stops reading holds the shell back, as a full terminal does on Unix.
//!
//! The pump starts when the reader is made, not at its first read: the output is then
//! drained from the start, even if the reader is dropped unread (a session ended at once),
//! so closing the pseudo console never waits on output nobody reads. There is one reader per
//! terminal: two pumps would split the output between them.
//!
//! The input ([`pty_writer_fd`]) is the write end of ConPTY's input pipe
//! (`MasterPty::take_writer`), which `portable-pty` hands out once per terminal. Closing it
//! writes nothing: `portable-pty`'s Windows writer is the plain pipe handle, closed on drop.

use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};

/// The most the pump reads at once.
const PUMP_CHUNK: usize = 16 * 1024;

/// What `WaitForMultipleObjects` answers in [`PtyFd::read_or_woken`] when the wake ended the
/// wait (the wake is the first handle).
const WOKEN: u32 = WAIT_OBJECT_0;

/// What `WaitForMultipleObjects` answers in [`PtyFd::read_or_woken`] when output (or the
/// end) is ready (the second handle).
const READY: u32 = WAIT_OBJECT_0 + 1;

/// After the shell has exited, how long each read of what it left waits
/// ([`crate::platform::EXIT_DRAIN_WAIT`]): the pseudo console paints the shell's last output a
/// moment after the exit, and the pump may hold a chunk between its read and the slot.
pub(in crate::platform) const EXIT_DRAIN_WAIT: Duration = Duration::from_millis(100);

/// Closes a terminal ([`crate::platform::drop_master`]) on a thread of its own: before
/// Windows 11 24H2, `ClosePseudoConsole` can wait until the pseudo console's output has been
/// read, and no caller may wait on that, the main thread at exit least of all. The process
/// ends without waiting for the thread (`std::process::exit` joins nothing). If no thread can
/// be started, the master is dropped here (the closure that held it is dropped).
pub(in crate::platform) fn drop_master(master: Box<dyn portable_pty::MasterPty + Send>) {
    let _ = std::thread::Builder::new()
        .name("memegit-term-close".into())
        .spawn(move || drop(master));
}

/// A handle on a terminal: its output (read through a pump thread) or its input.
pub(in crate::platform) struct PtyFd {
    /// The output, until the pump takes it; `None` for the writer.
    output: Option<Box<dyn Read + Send>>,
    /// What the pump fills; `None` for the writer.
    slot: Option<Arc<Slot>>,
    /// The input; `None` for the reader.
    input: Option<Box<dyn Write + Send>>,
}

/// The handle that reads `master`'s output. Its pump starts now, so the output is drained
/// from now until the pseudo console closes, whether or not anything reads.
pub(in crate::platform) fn pty_reader_fd(
    master: &dyn portable_pty::MasterPty,
) -> io::Result<PtyFd> {
    let output = master
        .try_clone_reader()
        .map_err(|e| io::Error::other(e.to_string()))?;
    let mut fd = PtyFd {
        output: Some(output),
        slot: None,
        input: None,
    };
    fd.slot()?;
    Ok(fd)
}

/// The handle that writes `master`'s input; `portable-pty` gives the input once per
/// terminal, so a second call fails.
pub(in crate::platform) fn pty_writer_fd(
    master: &dyn portable_pty::MasterPty,
) -> io::Result<PtyFd> {
    let input = master
        .take_writer()
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(PtyFd {
        output: None,
        slot: None,
        input: Some(input),
    })
}

/// The slot the pump fills and a read empties.
struct Slot {
    /// The bytes, the end, and whether the reader is gone.
    state: Mutex<State>,
    /// Notified when a read empties the slot or the reader goes: the pump waits on it.
    room: Condvar,
    /// Manual-reset event, set exactly while the slot holds bytes or the end.
    ready: OwnedHandle,
}

/// What [`Slot::state`] holds.
#[derive(Default)]
struct State {
    /// The chunk read last; `bytes[taken..]` is still to be read.
    bytes: Vec<u8>,
    /// How much of `bytes` has been read.
    taken: usize,
    /// The pipe has closed (or a read failed): nothing more comes.
    closed: bool,
    /// The failure that closed it, until a read reports it.
    error: Option<io::Error>,
    /// The handle that reads is gone: the pump drops what it reads.
    reader_gone: bool,
}

impl Slot {
    /// Sets `ready`. Called under the state's lock.
    fn signal(&self) {
        // SAFETY: an open event handle we own.
        unsafe { SetEvent(self.ready.as_raw_handle()) };
    }

    /// Takes what the slot holds into `buf`: `Some(Ok(n))` with bytes, `Some(Ok(0))` at the
    /// end, `Some(Err)` once for a failed read, `None` when there is nothing yet. Clears
    /// `ready` and wakes the pump when it empties the slot before the end.
    fn take(&self, buf: &mut [u8]) -> Option<io::Result<usize>> {
        let mut state = lock(&self.state);
        let left = state.bytes.len() - state.taken;
        if left > 0 {
            let n = left.min(buf.len());
            let from = state.taken;
            buf[..n].copy_from_slice(&state.bytes[from..from + n]);
            state.taken += n;
            if state.taken == state.bytes.len() {
                // The pump sets the end only once the slot is empty, so it is not set yet.
                // SAFETY: an open event handle we own.
                unsafe { ResetEvent(self.ready.as_raw_handle()) };
                self.room.notify_all();
            }
            return Some(Ok(n));
        }
        if let Some(error) = state.error.take() {
            return Some(Err(error));
        }
        state.closed.then_some(Ok(0))
    }
}

/// The pump thread: reads `output` until it closes, storing each chunk in `slot` once the
/// slot is empty; once the reader is gone, reads and drops until the pipe closes.
fn pump(mut output: Box<dyn Read + Send>, slot: &Slot) {
    let mut chunk = vec![0u8; PUMP_CHUNK];
    loop {
        let read = output.read(&mut chunk);
        let mut state = lock(&slot.state);
        while state.taken < state.bytes.len() && !state.reader_gone {
            state = slot
                .room
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        match read {
            Ok(0) => {
                state.closed = true;
                slot.signal();
                return;
            }
            Ok(n) => {
                if !state.reader_gone {
                    state.bytes.clear();
                    state.bytes.extend_from_slice(&chunk[..n]);
                    state.taken = 0;
                    slot.signal();
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => {
                state.error = Some(e);
                state.closed = true;
                slot.signal();
                return;
            }
        }
    }
}

impl PtyFd {
    /// The slot, starting the pump on the first call ([`pty_reader_fd`] makes it). An error
    /// when the pump cannot be started (the output is then lost to this handle).
    fn slot(&mut self) -> io::Result<Arc<Slot>> {
        if let Some(slot) = &self.slot {
            return Ok(slot.clone());
        }
        let output = self
            .output
            .take()
            .ok_or_else(|| io::Error::other("the terminal's output cannot be read"))?;
        let slot = Arc::new(Slot {
            state: Mutex::new(State::default()),
            room: Condvar::new(),
            ready: new_event(true)?,
        });
        let pumped = slot.clone();
        std::thread::Builder::new()
            .name("memegit-term-pump".into())
            .spawn(move || pump(output, &pumped))?;
        self.slot = Some(slot.clone());
        Ok(slot)
    }

    /// Waits up to `wait` for output and reads it into `buf`; `Ok(None)` if none came.
    /// `Ok(Some(0))` or an error once the terminal's output has closed.
    pub(in crate::platform) fn read_within(
        &mut self,
        buf: &mut [u8],
        wait: Duration,
    ) -> io::Result<Option<usize>> {
        let slot = self.slot()?;
        // INFINITE itself would mean no limit.
        let ms: u32 = u32::try_from(wait.as_millis())
            .unwrap_or(u32::MAX)
            .min(INFINITE - 1);
        // SAFETY: an open event handle we own, alive for the call.
        match unsafe { WaitForSingleObject(slot.ready.as_raw_handle(), ms) } {
            WAIT_OBJECT_0 => slot.take(buf).transpose(),
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    /// Waits for output with no time limit and reads it into `buf`, or returns `Ok(None)`
    /// once `wake` has been woken (the wake is used up). A wake that came before the wait,
    /// or with output, wins. `Ok(Some(0))` or an error once the terminal's output has
    /// closed.
    pub(in crate::platform) fn read_or_woken(
        &mut self,
        buf: &mut [u8],
        wake: &Wake,
    ) -> io::Result<Option<usize>> {
        let slot = self.slot()?;
        let handles: [HANDLE; 2] = [wake.0.as_raw_handle(), slot.ready.as_raw_handle()];
        loop {
            // SAFETY: two open event handles, kept alive by `wake` and `slot` for the call.
            match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } {
                WOKEN => return Ok(None),
                READY => match slot.take(buf).transpose() {
                    // `ready` is set only with something to take; looked at again anyway.
                    Ok(None) => continue,
                    taken => return taken,
                },
                _ => return Err(io::Error::last_os_error()),
            }
        }
    }
}

impl Drop for PtyFd {
    /// Tells the pump the reader is gone: it drops what still comes, never waiting.
    fn drop(&mut self) {
        if let Some(slot) = &self.slot {
            lock(&slot.state).reader_gone = true;
            slot.room.notify_all();
        }
    }
}

impl Write for PtyFd {
    /// Writes to the terminal's input; waits while ConPTY's input pipe is full.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match &mut self.input {
            Some(input) => input.write(buf),
            None => Err(io::Error::other(
                "this handle reads the terminal; it cannot write",
            )),
        }
    }

    /// Flushes the terminal's input (the pipe keeps no buffer of ours).
    fn flush(&mut self) -> io::Result<()> {
        match &mut self.input {
            Some(input) => input.flush(),
            None => Ok(()),
        }
    }
}

/// What [`crate::platform::PtyWaker`] holds: the wake event, to set.
pub(in crate::platform) struct Waker(Arc<OwnedHandle>);

/// What [`crate::platform::PtyWake`] holds: the same wake event, to wait on.
pub(in crate::platform) struct Wake(Arc<OwnedHandle>);

/// Wakes the reader waiting on `waker`'s event once (now, or at its next wait). Never
/// blocks.
pub(in crate::platform) fn wake(waker: &Waker) {
    // SAFETY: an open event handle we own.
    unsafe { SetEvent(waker.0.as_raw_handle()) };
}

/// A wake event, auto-reset and not set, as what a reader waits on beside its terminal
/// ([`PtyFd::read_or_woken`]) and what wakes it. Not inherited by children.
pub(in crate::platform) fn wake_pipe() -> io::Result<(Wake, Waker)> {
    let event = Arc::new(new_event(false)?);
    Ok((Wake(event.clone()), Waker(event)))
}

/// A new event, not set, not inheritable: manual-reset or auto-reset.
fn new_event(manual_reset: bool) -> io::Result<OwnedHandle> {
    // SAFETY: no security attributes (not inherited) and no name: both may be null.
    let made: HANDLE = unsafe {
        CreateEventW(
            std::ptr::null(),
            i32::from(manual_reset),
            0,
            std::ptr::null(),
        )
    };
    if made.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `made` was just returned by the system, open, and nothing else owns it.
    Ok(unsafe { OwnedHandle::from_raw_handle(made) })
}

/// Locks `mutex`, also after a thread panicked holding it: the data stays valid.
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(all(test, windows))]
mod tests {
    use std::io::{self, Read, Write};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::{PtyFd, Wake};

    /// Runs `call` on a thread of its own and fails the test unless it returns within 10 s,
    /// so a wait with no limit of its own can never hang the suite.
    fn bounded<T: Send + 'static>(call: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(call());
        });
        rx.recv_timeout(Duration::from_secs(10))
            .expect("the call did not return within 10 s")
    }

    /// One `read_or_woken` on `reader`, bounded: the reader and the wake back, the answer,
    /// and the bytes read.
    fn read_or_woken(
        mut reader: PtyFd,
        wake: Wake,
    ) -> (PtyFd, Wake, io::Result<Option<usize>>, Vec<u8>) {
        bounded(move || {
            let mut buf = [0u8; 16];
            let got = reader.read_or_woken(&mut buf, &wake);
            let bytes = match &got {
                Ok(Some(n)) => buf[..*n].to_vec(),
                _ => Vec::new(),
            };
            (reader, wake, got, bytes)
        })
    }

    /// Output fed through a channel: each message is one read; a dropped sender closes it.
    struct Feed(mpsc::Receiver<Vec<u8>>);

    impl Read for Feed {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.0.recv() {
                Ok(bytes) => {
                    let n = bytes.len().min(buf.len());
                    buf[..n].copy_from_slice(&bytes[..n]);
                    Ok(n)
                }
                Err(_) => Ok(0),
            }
        }
    }

    /// A reader on fed output, its pump started as [`super::pty_reader_fd`] starts it, and
    /// the sender that feeds it.
    fn fed() -> (PtyFd, mpsc::Sender<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        let mut fd = PtyFd {
            output: Some(Box::new(Feed(rx))),
            slot: None,
            input: None,
        };
        fd.slot().unwrap();
        (fd, tx)
    }

    /// Whether `needle` occurs in `haystack`.
    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    /// The reader's wait has no timer: it returns for output or for a wake, never on its
    /// own; a wake is used up; a closed output reads as 0.
    #[test]
    fn read_or_woken_waits_without_a_timer_until_output_or_a_wake() {
        let (reader, feed) = fed();
        let (wake, waker) = super::wake_pipe().unwrap();

        let waking = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            super::wake(&waker);
            waker
        });
        let started = Instant::now();
        let (reader, wake, got, _) = read_or_woken(reader, wake);
        assert!(matches!(got, Ok(None)));
        assert!(started.elapsed() >= Duration::from_millis(350));
        let _waker = waking.join().unwrap();

        feed.send(b"hi".to_vec()).unwrap();
        let (reader, wake, got, bytes) = read_or_woken(reader, wake);
        assert!(matches!(got, Ok(Some(2))));
        assert_eq!(bytes, b"hi");
        drop(feed);
        let (mut reader, _wake, got, _) = read_or_woken(reader, wake);
        assert!(matches!(got, Ok(Some(0))));
        let mut buf = [0u8; 16];
        assert!(matches!(
            reader.read_within(&mut buf, Duration::ZERO),
            Ok(Some(0))
        ));
    }

    /// A chunk larger than the caller's buffer is read in parts, in order, nothing lost;
    /// a wait with a limit and nothing to read answers `None`.
    #[test]
    fn a_large_chunk_is_read_in_parts_and_a_timed_wait_ends() {
        let (mut reader, feed) = fed();
        let mut buf = [0u8; 4];
        assert!(matches!(
            reader.read_within(&mut buf, Duration::from_millis(50)),
            Ok(None)
        ));
        feed.send(b"0123456789".to_vec()).unwrap();
        feed.send(b"ab".to_vec()).unwrap();
        let mut got = Vec::new();
        while got.len() < 12 {
            match reader
                .read_within(&mut buf, Duration::from_secs(5))
                .unwrap()
            {
                Some(n) => {
                    assert!(n > 0);
                    got.extend_from_slice(&buf[..n]);
                }
                None => panic!("the output stopped"),
            }
        }
        assert_eq!(got, b"0123456789ab");
    }

    /// A wake ends a read that is blocked with nothing to read, its pump blocked in a read
    /// of its own.
    #[test]
    fn a_wake_ends_a_blocked_read() {
        let (reader, feed) = fed();
        let (wake, waker) = super::wake_pipe().unwrap();
        let waking = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            super::wake(&waker);
        });
        let (reader, _wake, got, _) = read_or_woken(reader, wake);
        assert!(matches!(got, Ok(None)));
        waking.join().unwrap();
        drop(reader);
        drop(feed);
    }

    /// A real pseudo console: a shell that prints and exits; its output arrives, and the
    /// read ends once the terminal is closed (ConPTY keeps its output open after the shell
    /// exits, until its master side is dropped). The input is given once.
    #[test]
    fn a_shell_that_prints_and_exits_is_read_and_the_read_ends_on_close() {
        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .unwrap();
        let mut cmd = portable_pty::CommandBuilder::new("cmd.exe");
        cmd.args(["/d", "/c", "echo memegit-pty-test"]);
        let child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);
        let mut reader = super::pty_reader_fd(&*pair.master).unwrap();
        let mut writer = super::pty_writer_fd(&*pair.master).unwrap();
        assert!(super::pty_writer_fd(&*pair.master).is_err());

        let (mut seen, mut answered, mut buf) = (Vec::new(), false, [0u8; 4096]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !contains(&seen, b"memegit-pty-test") {
            assert!(Instant::now() < deadline, "no output: {seen:?}");
            if let Some(n) = reader
                .read_within(&mut buf, Duration::from_millis(200))
                .unwrap()
            {
                assert!(n > 0, "closed before the output came");
                seen.extend_from_slice(&buf[..n]);
            }
            // The pseudo console asks where the cursor is and waits for the answer.
            if !answered && contains(&seen, b"\x1b[6n") {
                writer.write_all(b"\x1b[1;1R").unwrap();
                answered = true;
            }
        }
        // The shell exits by itself; its handle is kept until the end of the test.
        let _child = bounded(move || {
            let mut child = child;
            let _ = child.wait();
            child
        });

        // Closing the pseudo console may wait for its output to be read: on a thread of
        // its own, while this one reads.
        super::drop_master(pair.master);
        let deadline = Instant::now() + Duration::from_secs(20);
        let ended = loop {
            if Instant::now() >= deadline {
                break false;
            }
            match reader.read_within(&mut buf, Duration::from_millis(200)) {
                Ok(Some(0)) | Err(_) => break true,
                Ok(_) => {}
            }
        };
        // The pump drains whatever still comes once the reader is gone.
        drop(reader);
        drop(writer);
        assert!(ended, "the read never ended");
    }
}

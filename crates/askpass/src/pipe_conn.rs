//! One connection on a prompt pipe, on Windows, and the user checks around it. Shared, by
//! path, by the helper (`transport.rs`, the client) and by the core
//! (`platform/windows/pipe.rs`, the server, and the hub's own wake-up connection), so both ends
//! read, write, time out and check users with the same code. Uses only the standard library
//! and `windows-sys`.
//!
//! Every read and write is overlapped I/O on a handle opened for it: the call starts, then
//! waits on the connection's event for at most its time limit, and an operation still running
//! then is cancelled and waited for, so no read or write can wait forever and no buffer is left
//! in the kernel's hands.

use std::ffi::{OsStr, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE, LocalFree, WAIT_EVENT, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    EqualSid, GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE, OPEN_EXISTING, READ_CONTROL, ReadFile,
    SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};
use windows_sys::core::BOOL;

/// How long [`connect`] keeps trying while every instance of the pipe is busy.
const BUSY_WAIT: Duration = Duration::from_secs(1);

/// How long [`connect`] waits between two tries while the pipe is busy.
const BUSY_RETRY: Duration = Duration::from_millis(20);

/// One end of a prompt pipe, opened for overlapped I/O: `Read` and `Write`, with time limits.
pub(crate) struct Stream {
    /// The pipe handle (either end), opened with `FILE_FLAG_OVERLAPPED`.
    pipe: OwnedHandle,
    /// A manual-reset event that each overlapped operation on `pipe` signals when it ends.
    event: OwnedHandle,
    /// How long one read may wait, in milliseconds; `INFINITE` for no limit.
    read_ms: AtomicU32,
    /// How long one write may wait, in milliseconds; `INFINITE` for no limit.
    write_ms: AtomicU32,
}

impl Stream {
    /// Wraps `pipe`, a pipe handle opened with `FILE_FLAG_OVERLAPPED`, with a new event and no
    /// time limits.
    pub(crate) fn new(pipe: OwnedHandle) -> io::Result<Stream> {
        // SAFETY: no security attributes and no name; a manual-reset event, not signalled.
        let event: HANDLE = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `event` is a new handle that nothing else owns.
        let event: OwnedHandle = unsafe { OwnedHandle::from_raw_handle(event) };
        Ok(Stream {
            pipe,
            event,
            read_ms: AtomicU32::new(INFINITE),
            write_ms: AtomicU32::new(INFINITE),
        })
    }

    /// The pipe handle, for calls that ask about the pipe; it stays owned by the stream.
    pub(crate) fn handle(&self) -> HANDLE {
        self.pipe.as_raw_handle()
    }

    /// Limits how long any one read may wait; `None` waits forever. A zero limit is refused,
    /// as a socket refuses it.
    pub(crate) fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.read_ms.store(wait_millis(timeout)?, Ordering::Relaxed);
        Ok(())
    }

    /// Limits how long any one write may wait; `None` waits forever. A zero limit is refused,
    /// as a socket refuses it.
    pub(crate) fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.write_ms
            .store(wait_millis(timeout)?, Ordering::Relaxed);
        Ok(())
    }

    /// Runs one overlapped operation on the pipe and waits for it at most `ms` milliseconds
    /// (`INFINITE`: no limit). `start` makes the call with the pipe handle and an `OVERLAPPED`
    /// that names the stream's event, and returns what the call returned, with nothing else
    /// after it (the error is read right after). The number of bytes moved; the call's own
    /// error when it failed at once (other than `ERROR_IO_PENDING`) or when it ended in an
    /// error; `TimedOut` when time ran out, after the operation is cancelled and has ended.
    ///
    /// Whatever `start` hands the kernel (a buffer) must stay valid until this returns: it
    /// returns only once the operation has ended. `&mut self`: one operation at a time per
    /// stream, since every operation signals the same event (a second thread woken by another
    /// operation's end could return while its own was still running).
    pub(crate) fn overlapped(
        &mut self,
        ms: u32,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> BOOL,
    ) -> io::Result<u32> {
        let pipe: HANDLE = self.pipe.as_raw_handle();
        let event: HANDLE = self.event.as_raw_handle();
        // SAFETY: OVERLAPPED is plain data; all-zero is the value an operation starts from.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let started: BOOL = start(pipe, &raw mut overlapped);
        if started == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                // Not started: nothing is pending on `overlapped`.
                return Err(error);
            }
            // SAFETY: waits on our own event handle.
            let waited: WAIT_EVENT = unsafe { WaitForSingleObject(event, ms) };
            if waited != WAIT_OBJECT_0 {
                let error = if waited == WAIT_TIMEOUT {
                    io::Error::new(io::ErrorKind::TimedOut, "the pipe did not answer in time")
                } else {
                    io::Error::last_os_error()
                };
                // SAFETY: cancels only the operation started on `overlapped`, which is live.
                // Raw pointers only: no reference to `overlapped` while the kernel may write it.
                unsafe { CancelIoEx(pipe, &raw const overlapped) };
                let mut moved: u32 = 0;
                // SAFETY: waits until the operation has ended (cancelled, or done just before
                // the cancel), so neither `overlapped` nor the buffer is used after this.
                let done: BOOL =
                    unsafe { GetOverlappedResult(pipe, &raw const overlapped, &mut moved, 1) };
                if done != 0 {
                    return Ok(moved);
                }
                return Err(error);
            }
        }
        let mut moved: u32 = 0;
        // SAFETY: the operation has ended (at once, or its event is signalled); only reads
        // `overlapped`.
        let done: BOOL = unsafe { GetOverlappedResult(pipe, &raw const overlapped, &mut moved, 0) };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(moved)
    }
}

impl io::Read for Stream {
    /// Reads what the other end has sent, waiting at most the read limit; `Ok(0)` once the
    /// other end has closed the pipe.
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len: u32 = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let data: *mut u8 = buf.as_mut_ptr();
        let ms: u32 = self.read_ms.load(Ordering::Relaxed);
        // SAFETY: `buf` outlives the operation (`overlapped` returns only once it has ended),
        // and `len` is at most its length.
        let read = self.overlapped(ms, |pipe, overlapped| unsafe {
            ReadFile(pipe, data, len, std::ptr::null_mut(), overlapped)
        });
        match read {
            Ok(n) => Ok(n as usize),
            Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(0),
            Err(e) => Err(e),
        }
    }
}

impl io::Write for Stream {
    /// Writes into the pipe, waiting at most the write limit.
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let len: u32 = u32::try_from(buf.len()).unwrap_or(u32::MAX);
        let data: *const u8 = buf.as_ptr();
        let ms: u32 = self.write_ms.load(Ordering::Relaxed);
        // SAFETY: `buf` outlives the operation (`overlapped` returns only once it has ended),
        // and `len` is at most its length.
        let written = self.overlapped(ms, |pipe, overlapped| unsafe {
            WriteFile(pipe, data, len, std::ptr::null_mut(), overlapped)
        });
        written.map(|n| n as usize)
    }

    /// Nothing to do: a write is in the pipe once it returns (as on a socket). Not
    /// `FlushFileBuffers`, which would wait until the other end has read everything.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// `INFINITE` for no limit; else the limit in milliseconds, rounded up, at most just under
/// `INFINITE`. A zero limit is `InvalidInput`.
fn wait_millis(timeout: Option<Duration>) -> io::Result<u32> {
    let Some(timeout) = timeout else {
        return Ok(INFINITE);
    };
    if timeout.is_zero() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cannot set a 0 duration timeout",
        ));
    }
    let millis: u128 = timeout.as_nanos().div_ceil(1_000_000);
    Ok(u32::try_from(millis).unwrap_or(INFINITE).min(INFINITE - 1))
}

/// Opens the prompt pipe `name` as a client and returns the connection once the process
/// serving it is known to run as this user; nothing is sent before that.
///
/// - `name` must pass [`super::pipe_name::is_local_pipe_name`] (`InvalidInput` otherwise): a
///   pipe on this computer, never `\\server\pipe\…`.
/// - Opened with `SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION`: the server may learn who
///   connected, never act as this user.
/// - While every instance is busy, tries again every [`BUSY_RETRY`] for up to [`BUSY_WAIT`].
/// - The pipe object's owner must be this user's SID (the server makes it so with `O:<sid>`;
///   another user cannot create an object owned by our SID), then, as a second line, the
///   server's process (`GetNamedPipeServerProcessId`) must run as this user. The owner check
///   is what holds when the name has lapsed (the app is gone while a Git run lives) and another
///   user has created a pipe of that name, counting on a process id reused by one of ours.
///   `PermissionDenied` otherwise.
pub(crate) fn connect(name: &str) -> io::Result<Stream> {
    if !super::pipe_name::is_local_pipe_name(name) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a local prompt pipe name",
        ));
    }
    let wide_name: Vec<u16> = wide(OsStr::new(name))?;
    let deadline = Instant::now() + BUSY_WAIT;
    let handle: HANDLE = loop {
        // SAFETY: `wide_name` is NUL-terminated and outlives the call; no security attributes
        // and no template.
        let handle: HANDLE = unsafe {
            CreateFileW(
                wide_name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE | READ_CONTROL,
                FILE_SHARE_NONE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if handle != INVALID_HANDLE_VALUE {
            break handle;
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_PIPE_BUSY as i32) || Instant::now() >= deadline {
            return Err(error);
        }
        std::thread::sleep(BUSY_RETRY);
    };
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    let pipe: OwnedHandle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let stream = Stream::new(pipe)?;
    if !owned_by_this_user(stream.handle()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the prompt pipe is owned by another user",
        ));
    }
    let mut server: u32 = 0;
    // SAFETY: the handle is a live pipe handle; writes one integer we own.
    if unsafe { GetNamedPipeServerProcessId(stream.handle(), &mut server) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if !process_is_this_user(server) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the prompt pipe is served by another user",
        ));
    }
    Ok(stream)
}

/// True when the object open as `handle` (opened with `READ_CONTROL`) is owned by this
/// process's user. `SE_KERNEL_OBJECT`: a query on the handle alone (`GetSecurityInfo` supports
/// every kernel object type with it, a pipe end included), with none of `SE_FILE_OBJECT`'s
/// file-system handling. False when the owner cannot be read.
fn owned_by_this_user(handle: HANDLE) -> bool {
    let Ok(me) = UserSid::of_this_process() else {
        return false;
    };
    let mut owner: PSID = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `handle` is live for the call; writes two pointers, the descriptor ours to free,
    // the owner into it. No group, DACL or SACL asked for.
    let code: u32 = unsafe {
        GetSecurityInfo(
            handle,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    if code != 0 {
        return false;
    }
    // SAFETY: `owner` points into `descriptor`, live until it is freed below.
    let same: bool = !owner.is_null() && unsafe { EqualSid(owner, me.as_psid()) } != 0;
    // SAFETY: allocated by GetSecurityInfo, for LocalFree; not used after.
    unsafe { LocalFree(descriptor) };
    same
}

/// True when process `pid` runs as this process's user: both tokens' user SIDs are equal.
/// False when either cannot be read (the process is gone, or not ours to query).
pub(crate) fn process_is_this_user(pid: u32) -> bool {
    let Ok(me) = UserSid::of_this_process() else {
        return false;
    };
    let Ok(them) = UserSid::of_process(pid) else {
        return false;
    };
    me.equals(&them)
}

/// The user SID of a process's token (`GetTokenInformation(TokenUser)`), held in the buffer
/// the call filled: a `TOKEN_USER` whose SID pointer points into the same buffer. A heap
/// buffer, so moving the value keeps that pointer valid.
pub(crate) struct UserSid {
    /// The `TOKEN_USER` and the SID after it, in 8-byte words for the struct's alignment.
    buf: Vec<u64>,
}

impl UserSid {
    /// The user this process runs as, from its own token (never from a name).
    pub(crate) fn of_this_process() -> io::Result<UserSid> {
        // SAFETY: plain call; the pseudo-handle it returns needs no closing.
        let process: HANDLE = unsafe { GetCurrentProcess() };
        Self::of(process)
    }

    /// The user process `pid` runs as, from its token.
    pub(crate) fn of_process(pid: u32) -> io::Result<UserSid> {
        // SAFETY: plain call; asks only for the right to query.
        let process: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `process` is a new handle that nothing else owns.
        let process: OwnedHandle = unsafe { OwnedHandle::from_raw_handle(process) };
        Self::of(process.as_raw_handle())
    }

    /// The user SID of the token of `process`, a handle with query rights.
    fn of(process: HANDLE) -> io::Result<UserSid> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: `process` is valid for the call; writes one handle we then own.
        if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `token` is a new handle that nothing else owns.
        let token: OwnedHandle = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut needed: u32 = 0;
        // SAFETY: asks only for the size (no buffer); fails with ERROR_INSUFFICIENT_BUFFER
        // and writes the size into `needed`.
        unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                std::ptr::null_mut(),
                0,
                &mut needed,
            )
        };
        if needed == 0 {
            return Err(io::Error::last_os_error());
        }
        let words: usize = (needed as usize).div_ceil(8);
        let mut buf: Vec<u64> = vec![0u64; words];
        let size: u32 =
            u32::try_from(words * 8).map_err(|_| io::Error::other("token too large"))?;
        // SAFETY: `buf` holds `size` writable bytes, aligned for TOKEN_USER.
        let ok: BOOL = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buf.as_mut_ptr().cast::<c_void>(),
                size,
                &mut needed,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(UserSid { buf })
    }

    /// The SID, valid while `self` lives.
    pub(crate) fn as_psid(&self) -> PSID {
        // SAFETY: `buf` holds the TOKEN_USER that GetTokenInformation wrote, suitably aligned.
        let user: &TOKEN_USER = unsafe { &*self.buf.as_ptr().cast::<TOKEN_USER>() };
        user.User.Sid
    }

    /// True when both are the same SID (`EqualSid`).
    pub(crate) fn equals(&self, other: &UserSid) -> bool {
        // SAFETY: both SIDs are valid while `self` and `other` live.
        unsafe { EqualSid(self.as_psid(), other.as_psid()) != 0 }
    }
}

/// `text` as a NUL-terminated UTF-16 string for a Windows call; `InvalidInput` when it holds a
/// NUL, which would end the string early and name something else.
pub(crate) fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
    let units: Vec<u16> = text.encode_wide().collect();
    if units.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a name with a NUL character",
        ));
    }
    Ok(units.into_iter().chain(Some(0)).collect())
}

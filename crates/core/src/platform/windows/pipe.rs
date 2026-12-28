//! The credential prompt's transport on Windows (port-spec 2.11): a named pipe on this
//! computer, in place of the Unix socket. What keeps other users out:
//!
//! - the pipe's DACL ([`PrivateDescriptor::for_object`]): protected, one entry, this user's
//!   SID from the process token;
//! - `PIPE_REJECT_REMOTE_CLIENTS`, and a name the helper and the core accept only in the form
//!   `\\.\pipe\…` (`pipe_name.rs`);
//! - `FILE_FLAG_FIRST_PIPE_INSTANCE` on the first instance, so the name cannot be one someone
//!   else already holds;
//! - the client's process token user SID compared with ours ([`peer_is_same_user`]), as the
//!   socket's peer uid is on Unix; another user's connection is closed without a word;
//! - a client (the helper, or the hub waking itself) checks the server's process user before it
//!   sends anything, and opens the pipe for identification only (`pipe_conn.rs`).
//!
//! The connection and those user checks live in `crates/askpass/src/pipe_conn.rs`, included
//! here by path, so the helper and the core run the same code. Reads and writes there are
//! overlapped I/O with a time limit; [`Listener::accept`] waits without one, and the hub wakes
//! it at shutdown by connecting to itself, as on Unix.
//!
//! Why that wake cannot miss: `accept` waits only while an instance of ours is listening (an
//! instance exists from `listen` on, and the next one is made before `accept` returns). The
//! hub's connection reaches that instance; if another client takes it first, `accept` returns
//! for that client and the hub's loop sees it is closed. Once no new instance can be made,
//! `accept` fails at once on every call and never waits again (see [`Next::Failed`]). A later
//! start uses a new random name, so nothing left here can stand in its way.
//!
//! The visibility of the items `platform/mod.rs` reaches through `windows/mod.rs` is
//! `pub(in crate::platform)` (the frame re-exports them one level up); helpers used only in
//! `windows/` are `pub(super)`. The included files' items are `pub(crate)`, valid in both crates
//! that include them.

#[path = "../../../../askpass/src/pipe_conn.rs"]
mod pipe_conn;
#[path = "../../../../askpass/src/pipe_name.rs"]
mod pipe_name;

use std::ffi::OsStr;
use std::io;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::Foundation::{
    ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_FLAGS_AND_ATTRIBUTES,
    PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
    NAMED_PIPE_MODE, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::INFINITE;

pub(in crate::platform) use pipe_conn::Stream;
pub(super) use pipe_conn::{UserSid, wide};

use super::acl::PrivateDescriptor;

/// The longest endpoint [`super::super::prompt_listen`] accepts: a pipe name's limit.
pub(in crate::platform) const MAX_SOCKET_PATH: usize = pipe_name::MAX_PIPE_NAME;

/// How many instances of the pipe may exist at once (connected ones and the one waiting),
/// bounded as a socket's backlog bounds its waiting connections (std listens with 128).
const INSTANCES: u32 = 128;

/// Each instance's input and output buffer, in bytes: one whole frame (64 KiB).
const BUFFER: u32 = 64 * 1024;

/// How many times [`Listener::accept`] tries to make the next instance, while it still holds
/// the one just connected (so the name cannot lapse in between).
const NEXT_TRIES: u32 = 5;

/// The wait between two of those tries.
const NEXT_RETRY: std::time::Duration = std::time::Duration::from_millis(20);

/// The prompt pipe's server: the name, and the instance waiting for the next client.
pub(in crate::platform) struct Listener {
    /// The pipe name, NUL-terminated UTF-16.
    name: Vec<u16>,
    /// The instance the next client connects to, or that none could be made.
    next: Mutex<Next>,
}

/// What [`Listener::accept`] has for the next client.
enum Next {
    /// An instance of ours, listening.
    Waiting(Stream),
    /// No next instance could be made: the name is not served again in this session (claiming
    /// it again, once it has lapsed, could join a pipe someone else made in the gap). Every
    /// later `accept` fails at once; helpers then fail to connect, and are refused.
    Failed,
}

/// Creates the pipe `path` (a name [`prompt_endpoint`] made) with its first instance, which
/// fails if the name exists already, whoever holds it. Nothing to remove first: a pipe name
/// lasts only while a handle to it is open. `InvalidInput` for a name that is not a local pipe
/// name.
pub(in crate::platform) fn listen(path: &Path) -> io::Result<Listener> {
    let name: Vec<u16> = pipe_name_of(path)?;
    let first: Stream = new_instance(&name, true)?;
    Ok(Listener {
        name,
        next: Mutex::new(Next::Waiting(first)),
    })
}

impl Listener {
    /// Waits, without a time limit, for the next client; then makes the instance the client
    /// after it connects to, trying [`NEXT_TRIES`] times while the connected one keeps the name
    /// (if all fail, see [`Next::Failed`]; the client just connected is still served). The
    /// second value stands where a socket's peer address is, which `mod.rs` does not use.
    pub(in crate::platform) fn accept(&self) -> io::Result<(Stream, ())> {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let Next::Waiting(mut instance) = std::mem::replace(&mut *next, Next::Failed) else {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, ListenerGone));
        };
        // SAFETY: ConnectNamedPipe takes the pipe handle and the OVERLAPPED that `overlapped`
        // keeps alive until the operation has ended.
        let connected = instance.overlapped(INFINITE, |pipe, overlapped| unsafe {
            ConnectNamedPipe(pipe, overlapped)
        });
        match connected {
            Ok(_) => {}
            // A client connected before the call (and may have left again: reads then end).
            Err(e)
                if matches!(
                    e.raw_os_error().map(|code| code as u32),
                    Some(ERROR_PIPE_CONNECTED | ERROR_NO_DATA)
                ) => {}
            Err(e) => {
                // Keep the instance (and so the name), reset for the next call.
                // SAFETY: the handle is a live server end; nothing is pending on it.
                unsafe { DisconnectNamedPipe(instance.handle()) };
                *next = Next::Waiting(instance);
                return Err(e);
            }
        }
        let mut made = new_instance(&self.name, false);
        for _ in 1..NEXT_TRIES {
            if made.is_ok() {
                break;
            }
            std::thread::sleep(NEXT_RETRY);
            made = new_instance(&self.name, false);
        }
        if let Ok(waiting) = made {
            *next = Next::Waiting(waiting);
        }
        Ok((instance, ()))
    }
}

/// The error [`Listener::accept`] gives once the pipe is no longer served ([`Next::Failed`]),
/// which [`listener_gone`] recognises by its type (not by its kind alone, which a Windows error
/// code could also map to).
#[derive(Debug)]
struct ListenerGone;

impl std::fmt::Display for ListenerGone {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the prompt pipe is no longer served: no new instance of it could be made")
    }
}

impl std::error::Error for ListenerGone {}

/// [`super::super::listener_gone`]: true for the error [`Listener::accept`] gives once no new
/// instance of the pipe could be made, after which it can serve no one again.
pub(in crate::platform) fn listener_gone(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::BrokenPipe
        && error
            .get_ref()
            .is_some_and(|inner| inner.is::<ListenerGone>())
}

/// One new instance of the pipe `name`: duplex, overlapped, byte mode, remote clients
/// refused, this user alone in its DACL; with `first`, it fails unless it is the name's first.
fn new_instance(name: &[u16], first: bool) -> io::Result<Stream> {
    let descriptor = PrivateDescriptor::for_object()?;
    let attributes = descriptor.attributes();
    let mut open_mode: FILE_FLAGS_AND_ATTRIBUTES = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open_mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe_mode: NAMED_PIPE_MODE =
        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
    // SAFETY: `name` is NUL-terminated; `attributes` and its descriptor outlive the call.
    let handle: HANDLE = unsafe {
        CreateNamedPipeW(
            name.as_ptr(),
            open_mode,
            pipe_mode,
            INSTANCES,
            BUFFER,
            BUFFER,
            0,
            &attributes,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    let pipe: OwnedHandle = unsafe { OwnedHandle::from_raw_handle(handle) };
    Stream::new(pipe)
}

/// `path` as a NUL-terminated pipe name, when it is a local pipe name; else `InvalidInput`.
fn pipe_name_of(path: &Path) -> io::Result<Vec<u16>> {
    match path.to_str() {
        Some(text) if pipe_name::is_local_pipe_name(text) => wide(OsStr::new(text)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a local prompt pipe name",
        )),
    }
}

/// Connects to the pipe `path` as a client (the hub at shutdown, to wake its own accept loop,
/// and tests acting as the helper), after the checks `pipe_conn::connect` makes.
pub(in crate::platform) fn connect(path: &Path) -> io::Result<Stream> {
    let Some(text) = path.to_str() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a local prompt pipe name",
        ));
    };
    pipe_conn::connect(text)
}

/// True when the process at the other end of `stream` (`GetNamedPipeClientProcessId`) runs as
/// this user: its token's user SID equals ours. False when the system does not say.
pub(in crate::platform) fn peer_is_same_user(stream: &Stream) -> bool {
    let mut client: u32 = 0;
    // SAFETY: the handle is a live pipe handle; writes one integer we own.
    if unsafe { GetNamedPipeClientProcessId(stream.handle(), &mut client) } == 0 {
        return false;
    }
    pipe_conn::process_is_this_user(client)
}

/// [`super::super::prompt_endpoint`]: `\\.\pipe\perseus-` and 32 hex digits from 128 random
/// bits; `dir` and `name` are not part of it (a pipe lives in no folder). If the random
/// generator fails, `dir/name`, which [`listen`] refuses (not a pipe name), so the hub does
/// not start rather than listen on a name someone could guess.
pub(in crate::platform) fn prompt_endpoint(dir: &Path, name: &str) -> PathBuf {
    let mut bytes = [0u8; 16];
    if super::random_bytes(&mut bytes).is_err() {
        return dir.join(name);
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    PathBuf::from(format!("{}perseus-{hex}", pipe_name::LOCAL_PIPE_PREFIX))
}

/// [`super::super::prompt_parent_dir`]: the temporary folder, which on Windows is per user
/// (`GetTempPath2W`).
pub(in crate::platform) fn prompt_parent_dir() -> PathBuf {
    std::env::temp_dir()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    /// A new random endpoint, as the hub makes one.
    fn endpoint() -> PathBuf {
        prompt_endpoint(Path::new("unused"), "askpass.sock")
    }

    #[test]
    fn the_endpoint_is_a_local_pipe_name_with_128_random_bits() {
        let a = endpoint();
        let text = a.to_str().unwrap();
        assert!(pipe_name::is_local_pipe_name(text), "{text}");
        assert_eq!(text.len(), r"\\.\pipe\perseus-".len() + 32);
        assert_ne!(a, endpoint());
    }

    #[test]
    fn the_prompt_pipe_grants_only_this_user() {
        let listener = listen(&endpoint()).unwrap();
        let next = listener.next.lock().unwrap();
        let Next::Waiting(instance) = &*next else {
            panic!("no instance is listening");
        };
        let security = super::super::acl::Security::of(instance.handle()).unwrap();
        let user = UserSid::of_this_process().unwrap();
        assert!(security.owned_by(&user));
        assert!(security.only_for(&user).unwrap());
    }

    #[test]
    fn a_second_server_on_the_same_name_fails() {
        let path = endpoint();
        let _first = listen(&path).unwrap();
        assert!(listen(&path).is_err());
    }

    #[test]
    fn a_remote_or_malformed_name_is_refused_before_anything_is_opened() {
        for name in [
            r"\\server\pipe\perseus-0123",
            r"\\.\pipe\..\x",
            r"C:\temp\askpass.sock",
        ] {
            let err = connect(Path::new(name)).err().unwrap();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{name}");
            let err = listen(Path::new(name)).err().unwrap();
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput, "{name}");
        }
    }

    #[test]
    fn a_client_and_the_server_trade_bytes_and_the_peer_is_this_user() {
        let path = endpoint();
        let listener = listen(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, ()) = listener.accept().unwrap();
            let same = peer_is_same_user(&stream);
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut got = [0u8; 5];
            stream.read_exact(&mut got).unwrap();
            stream.write_all(b"answer").unwrap();
            (same, got)
        });
        let mut client = connect(&path).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        client.write_all(b"hello").unwrap();
        let mut reply = Vec::new();
        // The server closes its end after the answer: the rest is read, then the end.
        client.read_to_end(&mut reply).unwrap();
        assert_eq!(reply, b"answer");
        let (same, got) = server.join().unwrap();
        assert!(same);
        assert_eq!(&got, b"hello");
    }

    #[test]
    fn after_one_client_is_accepted_the_next_can_connect() {
        let path = endpoint();
        let listener = listen(&path).unwrap();
        let _first_client = connect(&path).unwrap();
        let (_first, ()) = listener.accept().unwrap();
        let _second_client = connect(&path).unwrap();
        let (second, ()) = listener.accept().unwrap();
        assert!(peer_is_same_user(&second));
    }

    #[test]
    fn a_read_with_a_limit_returns_in_time_on_either_end() {
        let path = endpoint();
        let listener = listen(&path).unwrap();
        let mut client = connect(&path).unwrap();
        let (mut server, ()) = listener.accept().unwrap();
        for stream in [&mut client, &mut server] {
            stream
                .set_read_timeout(Some(Duration::from_millis(200)))
                .unwrap();
            let started = Instant::now();
            let err = stream.read(&mut [0u8; 4]).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::TimedOut);
            assert!(started.elapsed() < Duration::from_secs(2));
        }
    }

    /// True when `accepted` is the error that says the pipe is no longer served.
    fn listen_gone(accepted: io::Result<(Stream, ())>) -> bool {
        accepted.err().is_some_and(|e| listener_gone(&e))
    }

    #[test]
    fn other_errors_are_not_the_listener_gone() {
        assert!(!listener_gone(&io::Error::from(io::ErrorKind::BrokenPipe)));
        assert!(!listener_gone(&io::Error::other("x")));
    }

    #[test]
    fn once_no_instance_can_be_made_accept_fails_at_once_and_claims_nothing() {
        let path = endpoint();
        let listener = listen(&path).unwrap();
        *listener.next.lock().unwrap() = Next::Failed;
        let started = Instant::now();
        assert!(listen_gone(listener.accept()));
        assert!(listen_gone(listener.accept()));
        assert!(started.elapsed() < Duration::from_secs(1));
        // The first instance is gone with the state, and nothing claimed the name again.
        assert!(connect(&path).is_err());
    }

    #[test]
    fn a_zero_limit_is_refused_as_on_a_socket() {
        let path = endpoint();
        let listener = listen(&path).unwrap();
        let client = connect(&path).unwrap();
        let err = client.set_read_timeout(Some(Duration::ZERO)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        drop(listener);
    }
}

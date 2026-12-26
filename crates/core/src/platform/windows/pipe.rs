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
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, NAMED_PIPE_MODE,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::INFINITE;

pub(super) use pipe_conn::{Stream, UserSid, wide};

use super::acl::PrivateDescriptor;

/// The longest endpoint [`super::super::prompt_listen`] accepts: a pipe name's limit.
pub(super) const MAX_SOCKET_PATH: usize = pipe_name::MAX_PIPE_NAME;

/// How many instances of the pipe may exist at once (connected ones and the one waiting),
/// bounded as a socket's backlog bounds its waiting connections (std listens with 128).
const INSTANCES: u32 = 128;

/// Each instance's input and output buffer, in bytes: one whole frame (64 KiB).
const BUFFER: u32 = 64 * 1024;

/// The prompt pipe's server: the name, and the instance waiting for the next client.
pub(super) struct Listener {
    /// The pipe name, NUL-terminated UTF-16.
    name: Vec<u16>,
    /// The instance the next client connects to; `None` only after making one failed (the
    /// next [`Listener::accept`] tries again).
    next: Mutex<Option<Stream>>,
}

/// Creates the pipe `path` (a name [`prompt_endpoint`] made) with its first instance, which
/// fails if the name exists already, whoever holds it. Nothing to remove first: a pipe name
/// lasts only while a handle to it is open. `InvalidInput` for a name that is not a local pipe
/// name.
pub(super) fn listen(path: &Path) -> io::Result<Listener> {
    let name: Vec<u16> = pipe_name_of(path)?;
    let first: Stream = new_instance(&name, true)?;
    Ok(Listener {
        name,
        next: Mutex::new(Some(first)),
    })
}

impl Listener {
    /// Waits, without a time limit, for the next client; then makes the instance the client
    /// after it connects to (if that fails, the next call tries again). The second value
    /// stands where a socket's peer address is, which `mod.rs` does not use.
    pub(super) fn accept(&self) -> io::Result<(Stream, ())> {
        let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
        let instance: Stream = match next.take() {
            Some(instance) => instance,
            // No instance is left, so the name may have lapsed: claim it as a first instance
            // again rather than join whatever now holds it.
            None => new_instance(&self.name, true)?,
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
            Err(e) => return Err(e),
        }
        *next = new_instance(&self.name, false).ok();
        Ok((instance, ()))
    }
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
pub(super) fn connect(path: &Path) -> io::Result<Stream> {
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
pub(super) fn peer_is_same_user(stream: &Stream) -> bool {
    let mut client: u32 = 0;
    // SAFETY: the handle is a live pipe handle; writes one integer we own.
    if unsafe { GetNamedPipeClientProcessId(stream.handle(), &mut client) } == 0 {
        return false;
    }
    pipe_conn::process_is_this_user(client)
}

/// [`super::super::prompt_endpoint`]: `\\.\pipe\memegit-` and 32 hex digits from 128 random
/// bits; `dir` and `name` are not part of it (a pipe lives in no folder). If the random
/// generator fails, `dir/name`, which [`listen`] refuses (not a pipe name), so the hub does
/// not start rather than listen on a name someone could guess.
pub(super) fn prompt_endpoint(dir: &Path, name: &str) -> PathBuf {
    let mut bytes = [0u8; 16];
    if super::random_bytes(&mut bytes).is_err() {
        return dir.join(name);
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    PathBuf::from(format!("{}memegit-{hex}", pipe_name::LOCAL_PIPE_PREFIX))
}

/// [`super::super::prompt_parent_dir`]: the temporary folder, which on Windows is per user
/// (`GetTempPath2W`).
pub(super) fn prompt_parent_dir() -> PathBuf {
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
        assert_eq!(text.len(), r"\\.\pipe\memegit-".len() + 32);
        assert_ne!(a, endpoint());
    }

    #[test]
    fn the_prompt_pipe_grants_only_this_user() {
        let listener = listen(&endpoint()).unwrap();
        let next = listener.next.lock().unwrap();
        let instance = next.as_ref().unwrap();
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
            r"\\server\pipe\memegit-0123",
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

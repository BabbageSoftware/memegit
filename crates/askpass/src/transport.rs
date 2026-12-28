//! The helper's connection to the running GitPerseus: connecting to the endpoint named by
//! `PERSEUS_ASKPASS_SOCK`, the time limits of a send and a read, and the bytes an OS string
//! is sent as. On Unix the endpoint is a Unix domain socket (the app's private folder and
//! the socket's mode keep other users out, and the app checks the peer's user). On Windows it
//! is a named pipe on this computer (`\\.\pipe\…`, never another computer's): the pipe's DACL
//! admits this user alone, the app checks the client's user, and the helper checks the server's
//! user before it sends anything (`pipe_conn.rs`).

#[cfg(windows)]
#[path = "pipe_conn.rs"]
mod pipe_conn;
#[cfg(windows)]
#[path = "pipe_name.rs"]
mod pipe_name;

use std::ffi::OsStr;
use std::io;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// One connection to the app: frames are written to it and the answer read from it.
#[cfg(unix)]
pub(crate) type Conn = UnixStream;

/// One connection to the app: frames are written to it and the answer read from it.
#[cfg(windows)]
pub(crate) type Conn = pipe_conn::Stream;

/// Connects to the app's prompt endpoint `endpoint` (the socket path).
#[cfg(unix)]
pub(crate) fn connect(endpoint: &OsStr) -> io::Result<Conn> {
    UnixStream::connect(endpoint)
}

/// Connects to the app's prompt endpoint `endpoint` (the pipe name). Refused when the name is
/// not text or not a local pipe name (`pipe_name.rs`), and when the pipe's server runs as
/// another user.
#[cfg(windows)]
pub(crate) fn connect(endpoint: &OsStr) -> io::Result<Conn> {
    let name = endpoint
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a pipe name"))?;
    pipe_conn::connect(name)
}

/// Limits how long any one write on `conn` may wait.
pub(crate) fn set_send_timeout(conn: &Conn, timeout: Duration) -> io::Result<()> {
    conn.set_write_timeout(Some(timeout))
}

/// Limits how long the next read on `conn` may wait.
pub(crate) fn set_read_timeout(conn: &Conn, timeout: Duration) -> io::Result<()> {
    conn.set_read_timeout(Some(timeout))
}

/// The bytes `text` is sent as: on Unix, its bytes as they are.
#[cfg(unix)]
pub(crate) fn os_bytes(text: &OsStr) -> &[u8] {
    text.as_bytes()
}

/// The bytes `text` is sent as: on Windows, the standard library's encoding of an OS string,
/// which is UTF-8 for any valid Unicode text (the token is ASCII; the prompt is display text,
/// cleaned by the app).
#[cfg(windows)]
pub(crate) fn os_bytes(text: &OsStr) -> &[u8] {
    text.as_encoded_bytes()
}

//! The helper's connection to the running memegit: connecting to the endpoint named by
//! `MEMEGIT_ASKPASS_SOCK`, the time limits of a send and a read, and the bytes an OS string
//! is sent as. On Unix the endpoint is a Unix domain socket (the app's private folder and
//! the socket's mode keep other users out, and the app checks the peer's user); the
//! Windows half (a named pipe) is stream S3's.

#[cfg(windows)]
compile_error!("memegit-askpass: the Windows transport is not ported yet (stream S3).");

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// One connection to the app: frames are written to it and the answer read from it.
pub(crate) type Conn = UnixStream;

/// Connects to the app's prompt endpoint `endpoint` (the socket path).
pub(crate) fn connect(endpoint: &OsStr) -> io::Result<Conn> {
    UnixStream::connect(endpoint)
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
pub(crate) fn os_bytes(text: &OsStr) -> &[u8] {
    text.as_bytes()
}

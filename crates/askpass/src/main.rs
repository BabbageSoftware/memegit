//! memegit-askpass: run by Git and SSH (as `GIT_ASKPASS` / `SSH_ASKPASS`) when they
//! need a username, password or passphrase. Asks the running memegit over its
//! private socket and prints the person's answer.
//!
//! Usage: `memegit-askpass "<prompt text>"`, with `MEMEGIT_ASKPASS_SOCK` (the socket)
//! and `MEMEGIT_ASKPASS_TOKEN` (the token of the Git command) set by memegit.
//!
//! On success it prints the answer and a newline to standard output and exits 0.
//! On any failure (variables missing, no app listening, token refused, prompt
//! cancelled, a malformed reply, no reply in time) it prints nothing and exits 1.
//! It never prints the token, to either stream.
//!
//! Protocol (the same as `memegit_core::prompt`, repeated here so this program
//! needs only the standard library): frames of a 4-byte big-endian length and that
//! many bytes, at most 64 KiB. The helper sends its token, then the prompt text;
//! the app replies with one frame, the answer, or closes the connection to refuse.

// Every item here has a doc comment, and this keeps it so: `missing_docs` in every build,
// the clippy lint whenever clippy runs.
#![deny(missing_docs, clippy::missing_docs_in_private_items)]

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// The largest frame either side sends or accepts.
const MAX_FRAME: usize = 64 * 1024;

/// How long the helper waits for the answer: a little longer than the app's own
/// five-minute prompt timeout, so the app always answers (or refuses) first.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5 * 60 + 30);

/// How long sending the token and prompt may take.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Prints the answer with a newline, for Git or SSH to read, then overwrites it. The answer
/// is a secret (a password, a passphrase, or for a sign-in run the GitHub token): it goes to
/// standard output only, never to standard error.
fn main() -> ExitCode {
    let Some(answer) = ask() else {
        return ExitCode::from(1);
    };
    let mut line = answer;
    line.push(b'\n');
    let mut stdout = io::stdout().lock();
    let printed = stdout.write_all(&line).and_then(|()| stdout.flush());
    wipe(line);
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(1),
    }
}

/// The answer from the app, or `None` for every kind of failure.
fn ask() -> Option<Vec<u8>> {
    let prompt: OsString = std::env::args_os().nth(1)?;
    let socket = std::env::var_os("MEMEGIT_ASKPASS_SOCK")?;
    let token = std::env::var_os("MEMEGIT_ASKPASS_TOKEN")?;

    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_write_timeout(Some(SEND_TIMEOUT)).ok()?;
    write_frame(&mut stream, token.as_bytes()).ok()?;
    let text = prompt.as_bytes();
    write_frame(&mut stream, &text[..text.len().min(MAX_FRAME)]).ok()?;

    let answer = read_frame(&mut stream, Instant::now() + REPLY_TIMEOUT)?;
    // Git and SSH read one line; an answer with a line break or NUL in it would be
    // misread (or inject a second credential field), so it is refused.
    if answer.iter().any(|b| matches!(b, b'\n' | b'\r' | 0)) {
        wipe(answer);
        return None;
    }
    Some(answer)
}

/// Sends one frame: the 4-byte big-endian length, then `bytes`. The caller cuts the
/// prompt to `MAX_FRAME`; the token, as memegit set it in the environment, is sent as it
/// is.
fn write_frame(stream: &mut UnixStream, bytes: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    stream.write_all(&frame)?;
    stream.flush()
}

/// One frame, all of it before `deadline`; `None` if it is too long, cut short, or late.
fn read_frame(stream: &mut UnixStream, deadline: Instant) -> Option<Vec<u8>> {
    let mut len = [0u8; 4];
    read_exact_by(stream, &mut len, deadline)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return None;
    }
    let mut bytes = vec![0u8; len];
    if read_exact_by(stream, &mut bytes, deadline).is_none() {
        wipe(bytes);
        return None;
    }
    Some(bytes)
}

/// Fills `buf` from `stream` before `deadline`; `None` when the app closes the connection
/// first (its way of refusing), on any error, or when the deadline passes.
fn read_exact_by(stream: &mut UnixStream, mut buf: &mut [u8], deadline: Instant) -> Option<()> {
    while !buf.is_empty() {
        let left = deadline.checked_duration_since(Instant::now())?;
        if left.is_zero() {
            return None;
        }
        // Fails once the app has closed its end (macOS); the data it sent can still
        // be read, under the earlier, longer limit.
        let _ = stream.set_read_timeout(Some(left));
        match stream.read(buf) {
            Ok(0) => return None,
            Ok(n) => buf = &mut buf[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(())
}

/// Overwrites a secret before its memory is freed.
fn wipe(mut secret: Vec<u8>) {
    secret.fill(0);
    std::hint::black_box(&secret);
}

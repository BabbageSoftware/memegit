//! Credential prompts. When Git or SSH needs a username, password or
//! passphrase it runs the askpass helper, which asks the [`PromptHub`] over a
//! private local socket; the hub raises the prompt in the interface and sends the
//! answer back.
//!
//! The wire protocol, shared with `crates/askpass` (which repeats it, so the helper
//! needs nothing from this crate): every message is a frame, a 4-byte big-endian
//! length then that many bytes, at most [`MAX_FRAME`]. The helper sends two frames,
//! its token and the prompt text. The hub answers with one frame holding the
//! answer, or closes the connection without a frame to refuse; it never says why.
//!
//! A run the core marked "sign-in" (see [`crate::write::net`]) is answered by the hub
//! itself and never asks the person: its first question, when it is byte for byte
//! [`SIGN_IN_QUESTION`], gets the GitHub token read from the source given to
//! [`PromptHub::use_sign_in`] at that moment; any other question, and any later one, is
//! refused silently. No event is raised for it either way.

mod hub;

use std::io::{self, Read, Write};
use std::time::Duration;

pub use hub::{PromptHub, PromptToken};

/// The one question a run marked "sign-in" is answered: what Git asks the prompt helper
/// for the password of `https://github.com` when its username is `x-access-token` and
/// `credential.useHttpPath` is off. Compared with the helper's raw bytes, before any
/// cleaning: 50 bytes, ending in `: ` with no newline.
pub const SIGN_IN_QUESTION: &[u8] = b"Password for 'https://x-access-token@github.com': ";

/// Where the hub reads the GitHub token when a sign-in run asks: the token while GitHub
/// is connected and the Keychain gives it, `None` otherwise. Called at the moment of the
/// question; the hub keeps nothing it returns.
pub type SignInSource = Box<dyn Fn() -> Option<crate::github::Secret> + Send + Sync>;

/// A notice about the GitHub sign-in for HTTPS, raised before a foreground run to
/// `https://github.com/…` starts, at most once per repository per app run (once per app
/// run for clones). Carries nothing from Git or from the address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignInNotice {
    /// GitHub is connected and the address is eligible, but the repository's own Git
    /// settings change how it connects: the run is started without the sign-in.
    RepoSettings,
    /// GitHub is not connected (or the Keychain gave no token): the run is started as
    /// before, with the person's own credential helpers and prompts.
    NotConnected,
    /// A push that would otherwise be answered, but the repository's hooks folder holds a
    /// `pre-push` or `reference-transaction` hook, a program that runs inside the push:
    /// the push is started as before.
    PushHooks,
}

/// How long a prompt waits for the person before it is cancelled. The helper gives
/// up a little later than this, so the hub always answers first.
pub const PROMPT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The largest frame either side sends or accepts, in bytes.
pub const MAX_FRAME: usize = 64 * 1024;

/// The most characters of prompt text shown.
pub const MAX_TEXT_CHARS: usize = 1000;

/// A prompt to show the person.
#[derive(Debug, Clone, PartialEq, serde::Serialize, specta::Type)]
pub struct PromptRequest {
    /// Names the prompt in [`PromptHub::answer`]. Increases by one from 1. A plain
    /// TypeScript `number`: never near 2^32.
    #[specta(type = u32)]
    pub prompt_id: u64,
    /// What Git or SSH asked, as plain text: at most [`MAX_TEXT_CHARS`] characters,
    /// no control characters except line breaks.
    pub text: String,
    /// True when the answer should be typed hidden (a password or passphrase).
    pub secret: bool,
    /// Who asks and for what: set by the core when it starts the Git run that asks.
    pub context: PromptContext,
}

/// Which Git run a prompt comes from. Attached by the core when it issues the run's
/// token, from what it knows about that run: never from the helper, from Git's text,
/// or from the interface. Holds nothing secret and nothing the remote sent.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
pub struct PromptContext {
    /// The `op_id` of the clone, fetch, pull or push this run belongs to; `None` for a
    /// run that has none.
    pub op_id: Option<String>,
    /// What the run is doing, for the prompt to say what asks; the runner also reads `Push`
    /// to tell a push that GitHub denied after the sign-in answered.
    pub operation: PromptOperation,
    /// The repository or clone the run works in.
    pub asker: PromptAsker,
}

/// What the asking Git run is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
pub enum PromptOperation {
    /// A fetch: the person's, the background fetch, or the fetch a pull request checkout
    /// needs (`pr_fetch`).
    Fetch,
    /// The fetch step of a pull (`pull_branch`, `pull_in_turn`); its local step (a merge, a
    /// rebase, or moving a branch that is not checked out) runs as `OtherGitCommand`.
    Pull,
    /// A push.
    Push,
    /// A clone: no repository yet, so the asker is `PromptAsker::Clone`.
    Clone,
    /// Any other Git command (for example one whose hook contacts a server).
    OtherGitCommand,
}

/// Where the asking Git run works.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(tag = "kind")]
pub enum PromptAsker {
    /// An open repository: the id its tab has and the name the tab shows.
    Repository {
        /// The id of the repository's tab.
        id: u32,
        /// The working tree folder's name, as the tab shows it.
        name: String,
    },
    /// A Git run with no open repository: a clone (the name of the folder it creates and
    /// the address with no user name or password, `https://host/team/app.git`), or a
    /// `git init` (the existing folder's name and an empty address).
    Clone {
        /// The last part of the folder's path: the folder a clone creates (its Git run
        /// works in the parent), or the one `git init` runs in; empty when that path has
        /// no last part.
        folder: String,
        /// The clone's address as `CloneUrl::display` gives it (no user name, password,
        /// query or fragment); empty for `git init`.
        address: String,
    },
}

/// What the hub tells the interface.
#[derive(Debug, Clone, PartialEq)]
pub enum PromptEvent {
    /// Show this prompt. Only one is shown at a time.
    Requested(PromptRequest),
    /// The prompt shown is no longer wanted (its Git command ended, or it timed
    /// out): close it without answering. `prompt_id` names the prompt to close.
    Withdrawn {
        /// The `prompt_id` of the prompt to close, as its `PromptRequest` carried it.
        prompt_id: u64,
    },
    /// Show this notice about the GitHub sign-in (see [`SignInNotice`]) for repository
    /// `repo` (its tab's id; `None` for a clone) and operation `op_id`.
    SignIn {
        /// Which notice to show.
        notice: SignInNotice,
        /// The repository's tab id; `None` for a clone.
        repo: Option<u32>,
        /// The `op_id` of the run the notice is about, when it has one.
        op_id: Option<String>,
    },
}

/// Writes one frame. Fails without writing when `bytes` exceeds [`MAX_FRAME`].
pub fn write_frame(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "frame too long",
        ));
    }
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    w.write_all(&frame)?;
    w.flush()
}

/// [`write_frame`] for a secret: the frame's buffer is overwritten once it is written.
pub(crate) fn write_secret_frame(w: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "frame too long",
        ));
    }
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    let written = w.write_all(&frame).and_then(|()| w.flush());
    frame.fill(0);
    std::hint::black_box(&frame);
    written
}

/// Reads one frame. `InvalidData` when it announces more than [`MAX_FRAME`] bytes;
/// `UnexpectedEof` when the connection closes first.
pub fn read_frame(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too long"));
    }
    let mut bytes = vec![0u8; len];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Prompt text from Git, SSH or a remote server, made safe to show as plain text:
/// terminal escape sequences, control characters (except line breaks) and
/// bidirectional overrides removed; `\r\n` and lone `\r` become `\n`; capped at
/// [`MAX_TEXT_CHARS`].
pub(crate) fn clean_text(raw: &[u8]) -> String {
    let raw = String::from_utf8_lossy(raw);
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    let mut count = 0;
    while let Some(c) = chars.next() {
        if count >= MAX_TEXT_CHARS {
            break;
        }
        match c {
            '\r' => {
                if chars.peek() != Some(&'\n') {
                    out.push('\n');
                    count += 1;
                }
            }
            '\n' => {
                out.push('\n');
                count += 1;
            }
            '\u{1b}' => skip_escape(&mut chars),
            '\u{9b}' => skip_csi(&mut chars),
            '\u{9d}' => skip_osc(&mut chars),
            c if c.is_control() || is_bidi_control(c) => {}
            c => {
                out.push(c);
                count += 1;
            }
        }
    }
    out
}

/// After ESC: skips a CSI (`ESC [`), an OSC (`ESC ]`), or any other escape
/// sequence (intermediate bytes 0x20–0x2F, then one final character).
fn skip_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    match chars.next() {
        Some('[') => skip_csi(chars),
        Some(']') => skip_osc(chars),
        Some(c) if ('\u{20}'..='\u{2f}').contains(&c) => {
            while chars
                .next_if(|c| ('\u{20}'..='\u{2f}').contains(c))
                .is_some()
            {}
            chars.next();
        }
        _ => {}
    }
}

/// Skips a control sequence's parameters up to and including its final byte.
fn skip_csi(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    for c in chars.by_ref() {
        if ('\u{40}'..='\u{7e}').contains(&c) {
            break;
        }
    }
}

/// Skips an operating-system command up to BEL or ST (`ESC \` or U+009C).
fn skip_osc(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) {
    while let Some(c) = chars.next() {
        match c {
            '\u{7}' | '\u{9c}' => break,
            '\u{1b}' => {
                if chars.peek() == Some(&'\\') {
                    chars.next();
                }
                break;
            }
            _ => {}
        }
    }
}

/// Characters that reorder how text around them is displayed.
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{200e}' | '\u{200f}' | '\u{061c}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// False for a username prompt or a host-key confirmation, whose answers are shown
/// as typed; true for everything else (passwords, passphrases, PINs).
pub(crate) fn is_secret(text: &str) -> bool {
    let start = text.trim_start();
    let username = start
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("username"));
    !(username || text.contains("(yes/no"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_oversized_ones_are_refused() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"token").unwrap();
        write_frame(&mut buf, b"").unwrap();
        let mut r = buf.as_slice();
        assert_eq!(read_frame(&mut r).unwrap(), b"token");
        assert_eq!(read_frame(&mut r).unwrap(), b"");
        assert_eq!(
            read_frame(&mut r).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        assert!(write_frame(&mut Vec::new(), &vec![0; MAX_FRAME + 1]).is_err());
        let huge = ((MAX_FRAME + 1) as u32).to_be_bytes();
        assert_eq!(
            read_frame(&mut huge.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn escape_sequences_and_controls_are_removed() {
        assert_eq!(clean_text(b"\x1b[1;31mred\x1b[0m"), "red");
        assert_eq!(
            clean_text(b"a\x1b]8;;http://x\x1b\\link\x1b]8;;\x07b"),
            "alinkb"
        );
        assert_eq!(clean_text(b"a\x1b(Bb\x00c\x7fd"), "abcd");
        assert_eq!(clean_text("x\u{202e}y\u{2067}z".as_bytes()), "xyz");
        assert_eq!(clean_text(b"one\r\ntwo\rthree\n"), "one\ntwo\nthree\n");
    }

    #[test]
    fn secret_unless_username_or_yes_no() {
        assert!(!is_secret("Username for 'https://x': "));
        assert!(!is_secret("  uSeRnAmE: "));
        assert!(!is_secret("Continue (yes/no)? "));
        assert!(is_secret("Password for 'https://x': "));
        assert!(is_secret("User: "));
        assert!(is_secret(""));
    }
}

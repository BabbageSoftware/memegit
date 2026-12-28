//! The one form of prompt pipe name GitPerseus makes and accepts on Windows: `\\.\pipe\` (a
//! pipe on this computer, never another computer's `\\server\pipe\…`) followed by ASCII
//! letters, digits, `-` and `_` only, so no `.`, `..`, separator, space or other character
//! can make Windows read the name as another path. Pure text, so it is the same rule on every
//! system; the helper (`transport.rs`) and the core (`platform/windows/pipe.rs`) include this
//! file by path, and `tests/pipe_name.rs` tests it on every system.

/// What every accepted name starts with: this computer's pipe namespace.
pub(crate) const LOCAL_PIPE_PREFIX: &str = r"\\.\pipe\";

/// The longest whole name Windows accepts for a pipe, in characters (`CreateNamedPipeW`:
/// "The entire pipe name string can be up to 256 characters long").
pub(crate) const MAX_PIPE_NAME: usize = 256;

/// True when `name` is `\\.\pipe\` followed by one or more ASCII letters, digits, `-` or `_`,
/// and at most [`MAX_PIPE_NAME`] characters in all (every accepted character is ASCII, so
/// bytes and characters count the same).
pub(crate) fn is_local_pipe_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(LOCAL_PIPE_PREFIX) else {
        return false;
    };
    !rest.is_empty()
        && name.len() <= MAX_PIPE_NAME
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

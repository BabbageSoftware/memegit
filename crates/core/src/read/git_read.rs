//! The reads that run `git` for what `gix` does not do the way Git does: a file's history
//! with renames followed (`history`) and blame (`blame`). Each runs through the app's one
//! [`GitRunner`], with its environment (no prompt, no editor, no tracing, no variable that
//! points Git elsewhere), and on top of it:
//!
//! - prompts refused ([`Prompts::Refuse`]): a read never asks for a password;
//! - not recorded in the operation log (`unlogged`): the path asked about is not logged;
//! - `--literal-pathspecs`, so a path is never read as a pathspec's magic or a pattern,
//!   and the path always after `--`;
//! - settings for the command only (through the environment, so the command itself does
//!   not change): no file system monitor hook (`core.fsmonitor=false`), no signature
//!   check (`log.showSignature=false`), and `GIT_OPTIONAL_LOCKS=0`, so the read never
//!   writes the index;
//! - cancellable: the token's cancel ends Git and everything it started;
//! - Git's standard error is never shown raw: a failure says only which read failed, with
//!   the error redacted as the runner redacts.

use std::path::Path;

use crate::prompt::PromptContext;
use crate::write::runner::{CancelToken, GitCmd, GitRunner, Prompts};
use crate::{CoreError, ErrorKind, Result};

/// How a read that runs Git runs: the runner every Git child goes through, the context a
/// prompt would carry (none is ever shown: prompts are refused), and the token that cancels it.
pub struct GitRead<'a> {
    /// The runner of every Git child.
    pub runner: &'a GitRunner,
    /// Which repository the run belongs to.
    pub context: PromptContext,
    /// Cancels the run; a run whose token has fired never starts.
    pub cancel: &'a CancelToken,
}

/// What one read's Git run printed on standard output, when it exited with code 0.
pub(crate) struct ReadOutput {
    /// Git's standard output, as printed: repository text, never shown before it is parsed.
    pub stdout: Vec<u8>,
}

/// Runs `git --literal-pathspecs args…` in `workdir` as the module's documentation says,
/// with `stdin` written to Git's standard input when given. `what` names the read in the
/// error of a failing run ("the file's history").
///
/// `Cancelled` when the token fires first; `GitFailed` when Git exits with any other code
/// than 0, with Git's standard error, redacted, as its detail; `Io` when Git cannot start.
pub(crate) async fn run(
    read: &GitRead<'_>,
    workdir: &Path,
    args: Vec<String>,
    stdin: Option<Vec<u8>>,
    what: &str,
) -> Result<ReadOutput> {
    let mut all = Vec::with_capacity(args.len() + 1);
    all.push("--literal-pathspecs".to_string());
    all.extend(args);
    let mut cmd = GitCmd::new(all);
    cmd.stdin = stdin;
    cmd.unlogged = true;
    cmd.prompts = Prompts::Refuse;
    // Every exit comes back as output: the error is built here, naming the read only.
    cmd.ok_codes = (0..=255).collect();
    cmd.config = vec![
        ("core.fsmonitor".into(), "false".into()),
        ("log.showSignature".into(), "false".into()),
    ];
    cmd.extra_env = vec![("GIT_OPTIONAL_LOCKS".into(), "0".into())];
    let output = read
        .runner
        .run(workdir, cmd, read.context.clone(), read.cancel)
        .await?;
    if output.code != 0 {
        return Err(CoreError {
            kind: ErrorKind::GitFailed,
            message: format!("Git could not read {what}."),
            detail: Some(read.runner.redact(output.stderr.trim())),
            log_entry: None,
        });
    }
    Ok(ReadOutput {
        stdout: output.stdout,
    })
}

/// `path` as Git is given it: with `/` between its parts. On Windows the interface may
/// send `\`, which [`Repo::check_relative`](crate::Repo::check_relative) accepts as a
/// separator there; everywhere else `\` is a character of a name and is kept.
pub(crate) fn git_path(path: &str) -> String {
    if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.to_string()
    }
}

/// A full object id: 40 (SHA-1) or 64 (SHA-256) lowercase hexadecimal digits.
pub(crate) fn is_full_oid(text: &[u8]) -> bool {
    matches!(text.len(), 40 | 64) && text.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_id_is_40_or_64_lowercase_hex_digits() {
        assert!(is_full_oid(&[b'a'; 40]));
        assert!(is_full_oid(&[b'0'; 64]));
        assert!(!is_full_oid(&[b'a'; 39]));
        assert!(!is_full_oid(&[b'A'; 40]));
        assert!(!is_full_oid(b"--output=x00000000000000000000000000000000"));
    }

    #[test]
    fn a_path_keeps_its_slashes_and_only_windows_turns_backslashes() {
        assert_eq!(git_path("src/a b.txt"), "src/a b.txt");
        let expected = if cfg!(windows) { "src/a" } else { "src\\a" };
        assert_eq!(git_path("src\\a"), expected);
    }
}

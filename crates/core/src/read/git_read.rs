//! The reads that run `git` for what `gix` does not do the way Git does: a file's history
//! with renames followed (`history`) and blame (`blame`). Each runs through the app's one
//! [`GitRunner`], with its environment (no prompt, no editor, no tracing, no variable that
//! points Git elsewhere), and on top of it ([`guard`]):
//!
//! - prompts refused ([`Prompts::Refuse`]): a read never asks for a password;
//! - not recorded in the operation log (`unlogged`): the path asked about is not logged;
//! - `--literal-pathspecs`, so a path is never read as a pathspec's magic or a pattern,
//!   and the path always after `--`;
//! - settings for the command only (through the environment, so the command itself does
//!   not change): no file system monitor hook (`core.fsmonitor=false`), no signature
//!   check (`log.showSignature=false`), and `GIT_OPTIONAL_LOCKS=0`, so the read never
//!   writes the index;
//! - no network, ever: in a partial clone Git would fetch a missing object from the
//!   promisor remote, running the repository's own `remote.*.uploadpack` or
//!   `core.sshCommand`. `GIT_NO_LAZY_FETCH=1` stops that fetch (Git 2.44 and later), and
//!   no transport is allowed at all: `protocol.allow=never`, and `GIT_ALLOW_PROTOCOL` set
//!   empty, because an inherited `GIT_ALLOW_PROTOCOL` would override that setting. A read
//!   that then fails in a partial clone says the history may not be here
//!   ([`Printed::NotHere`], with Git's reason, redacted, kept);
//! - a limit on what Git prints ([`GitJob::max_stdout`]): past it Git is ended and the
//!   read answers [`Printed::TooMuch`], so a repository of huge subjects cannot fill memory;
//! - cancellable: the token's cancel ends Git and everything it started;
//! - Git's standard error is never shown raw: a failure says only which read failed, with
//!   the error redacted as the runner redacts.
//!
//! A read is planned on a blocking thread (reading the repository in-process), runs Git
//! with [`GitJob::run`], and parses what Git printed on a blocking thread again.

use std::path::PathBuf;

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

/// One planned Git run of a read: what to run, where, and what to make of a failure.
pub(crate) struct GitJob {
    /// The working tree Git runs in.
    pub workdir: PathBuf,
    /// The arguments after `git --literal-pathspecs`.
    pub args: Vec<String>,
    /// Written to Git's standard input, when given.
    pub stdin: Option<Vec<u8>>,
    /// The most bytes of standard output read; past it, [`Printed::TooMuch`].
    pub max_stdout: usize,
    /// The read, in a failure's message ("the file's history").
    pub what: &'static str,
    /// The repository is a partial clone ([`is_partial_clone`]): a failure is then taken
    /// as an object missing here ([`Printed::NotHere`]).
    pub partial: bool,
}

/// What a read's Git run printed, for the read to parse.
pub struct GitPrinted(pub(crate) Printed);

/// What a read's Git run came to.
pub(crate) enum Printed {
    /// Git exited with code 0 and printed this.
    Out(Vec<u8>),
    /// Git printed more than [`GitJob::max_stdout`] and was ended.
    TooMuch,
    /// Git failed in a partial clone: most likely an object it needed is not in this
    /// repository, and it was not allowed to fetch it. Holds Git's standard error, redacted
    /// as every failure's detail is.
    NotHere(String),
}

impl GitJob {
    /// Runs `git --literal-pathspecs args…` as the module's documentation says.
    ///
    /// `Cancelled` when the token fires first; `GitFailed` when Git exits with any other
    /// code than 0 outside a partial clone, with Git's standard error, redacted, as its
    /// detail; `Io` when Git cannot start.
    pub(crate) async fn run(&self, read: &GitRead<'_>) -> Result<GitPrinted> {
        let mut all = Vec::with_capacity(self.args.len() + 1);
        all.push("--literal-pathspecs".to_string());
        all.extend(self.args.iter().cloned());
        let mut cmd = GitCmd::new(all);
        cmd.stdin = self.stdin.clone();
        cmd.max_stdout = Some(self.max_stdout);
        guard(&mut cmd);
        let output = read
            .runner
            .run(&self.workdir, cmd, read.context.clone(), read.cancel)
            .await?;
        if output.stdout_cut {
            return Ok(GitPrinted(Printed::TooMuch));
        }
        if output.code != 0 {
            if self.partial {
                return Ok(GitPrinted(Printed::NotHere(
                    read.runner.redact(output.stderr.trim()),
                )));
            }
            return Err(CoreError {
                kind: ErrorKind::GitFailed,
                message: format!("Git could not read {}.", self.what),
                detail: Some(read.runner.redact(output.stderr.trim())),
                log_entry: None,
                access: None,
            });
        }
        Ok(GitPrinted(Printed::Out(output.stdout)))
    }
}

/// Makes `cmd` a read: unlogged, prompts refused, every exit returned as output (the error
/// is built by the read), and the settings and variables the module's documentation lists.
pub(crate) fn guard(cmd: &mut GitCmd) {
    cmd.unlogged = true;
    cmd.prompts = Prompts::Refuse;
    cmd.ok_codes = (0..=255).collect();
    cmd.config = vec![
        ("core.fsmonitor".into(), "false".into()),
        ("log.showSignature".into(), "false".into()),
        ("protocol.allow".into(), "never".into()),
    ];
    cmd.extra_env = vec![
        ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
        ("GIT_NO_LAZY_FETCH".into(), "1".into()),
        // Empty: no transport named, so none allowed. Set, it overrides `protocol.allow`.
        ("GIT_ALLOW_PROTOCOL".into(), String::new()),
    ];
}

/// Whether the repository is a partial clone: `extensions.partialClone` is set, or a
/// remote is a promisor (`remote.<name>.promisor` true), as Git decides it may fetch a
/// missing object.
pub(crate) fn is_partial_clone(gix: &gix::Repository) -> bool {
    let snapshot = gix.config_snapshot();
    let config = snapshot.plumbing();
    if config
        .string_by("extensions", None, "partialClone")
        .is_some()
    {
        return true;
    }
    config
        .sections_by_name("remote")
        .is_some_and(|mut sections| {
            sections.any(|section| {
                section.value("promisor").is_some_and(|v| {
                    let v: &gix::bstr::BStr = v.as_ref();
                    gix::config::Boolean::try_from(v).is_ok_and(|b| b.0)
                })
            })
        })
}

/// `path` as Git is given it: with `/` between its parts (see
/// [`platform::git_path_form`](crate::platform::git_path_form)).
pub(crate) fn git_path(path: &str) -> String {
    crate::platform::git_path_form(path)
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
    fn a_read_may_reach_no_network_and_starts_no_monitor_or_signature_check() {
        // The same on every system: what keeps a partial clone from fetching on Windows too.
        let mut cmd = GitCmd::new(["log"]);
        guard(&mut cmd);
        let config: Vec<(&str, &str)> = cmd
            .config
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert!(config.contains(&("protocol.allow", "never")));
        assert!(config.contains(&("core.fsmonitor", "false")));
        assert!(config.contains(&("log.showSignature", "false")));
        let env: Vec<(&str, &str)> = cmd
            .extra_env
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert!(env.contains(&("GIT_NO_LAZY_FETCH", "1")));
        assert!(env.contains(&("GIT_ALLOW_PROTOCOL", "")));
        assert!(env.contains(&("GIT_OPTIONAL_LOCKS", "0")));
        assert!(cmd.unlogged);
        assert_eq!(cmd.prompts, Prompts::Refuse);
    }

    #[test]
    fn a_path_keeps_its_slashes_and_only_windows_turns_backslashes() {
        assert_eq!(git_path("src/a b.txt"), "src/a b.txt");
        let expected = if cfg!(windows) { "src/a" } else { "src\\a" };
        assert_eq!(git_path("src\\a"), expected);
    }
}

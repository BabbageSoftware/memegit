//! Making a commit from the index, or amending the last one.
//!
//! The message reaches Git on standard input (`git commit -F -`), never as an argument.
//! The commit and the reading of its id happen in one write turn, so no other write of the
//! app's comes between them (a `post-commit` hook runs inside the command, and HEAD is
//! read after it).

use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::{GitCmd, RepoWriter};
use crate::{CoreError, ErrorKind, Result};

/// Added to the error when Git could not ask for the signing key's passphrase.
const PINENTRY_HINT: &str =
    "Install a graphical pinentry (for example pinentry-mac) to sign commits from GitPerseus.";

/// What Git prints when it has no author or committer identity.
const NO_IDENTITY: [&str; 4] = [
    "Please tell me who you are",
    "unable to auto-detect email address",
    "empty ident name",
    "auto-detection is disabled",
];

/// Git's line when the message is empty after its clean-up.
const EMPTY_MESSAGE: &str = "Aborting commit due to empty commit message.";

/// How Git's line (on standard output) begins when there is nothing to commit.
const NOTHING_TO_COMMIT: [&str; 3] = [
    "nothing to commit",
    "nothing added to commit",
    "no changes added to commit",
];

impl RepoWriter {
    /// Commits the index with `message`, sent on standard input, and returns the new
    /// commit's id as read from the repository afterwards. With `amend`, replaces the last
    /// commit, also when nothing new is staged (a message-only amend). Hooks run as they
    /// do from the command line; the person's `commit.cleanup` setting applies.
    ///
    /// Refused before Git runs: an empty or whitespace-only message. A failing hook's
    /// output is in the error's `detail`.
    pub async fn commit(&self, message: &str, amend: bool) -> Result<String> {
        if message.trim().is_empty() {
            return Err(empty_message());
        }
        let mut args = vec!["commit", "-F", "-"];
        if amend {
            // Lets a commit that changed nothing be reworded too.
            args.extend(["--amend", "--allow-empty"]);
        }
        let mut cmd = GitCmd::new(args);
        cmd.stdin = Some(message.as_bytes().to_vec());
        // Exit code 1 is both "nothing to commit" and a refusing hook: told apart below.
        cmd.ok_codes = vec![0, 1];
        let kind = if amend {
            StepKind::Amend
        } else {
            StepKind::Commit
        };
        let spec = StepSpec {
            kind,
            args: StepArgs::Message(message.into()),
        };
        // One step, one turn: the id read afterwards is this commit's.
        self.step(spec, async |turn| {
            let out = turn.run(cmd).await.map_err(explain)?;
            if out.code != 0 {
                let stdout = String::from_utf8_lossy(&out.stdout);
                // Git's own line, at the start of a line of its standard output.
                if stdout
                    .lines()
                    .any(|line| NOTHING_TO_COMMIT.iter().any(|s| line.starts_with(s)))
                {
                    return Err(CoreError::new(
                        ErrorKind::GitFailed,
                        "Nothing is staged to commit; stage changes first.",
                    ));
                }
                // The cleaned-up message was empty (only comments, say).
                if out.stderr.lines().any(|l| l == EMPTY_MESSAGE) {
                    return Err(empty_message());
                }
                let output = self.redact(&format!("{stdout}{}", out.stderr));
                return Err(explain(CoreError {
                    kind: ErrorKind::GitFailed,
                    message: refused_message(&output),
                    detail: Some(output),
                    log_entry: Some(out.log_entry),
                    access: None,
                }));
            }
            head_id(turn.repo())
        })
        .await
    }
}

/// HEAD's commit id, read from the repository.
fn head_id(repo: &crate::Repo) -> Result<String> {
    let gix = repo.gix_for_read()?;
    let id = gix.head_id().map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: "The commit was made, but HEAD could not be read.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })?;
    Ok(id.to_string())
}

/// The refusal for a message that is empty, before Git runs or after Git's clean-up left
/// nothing.
fn empty_message() -> CoreError {
    CoreError::new(
        ErrorKind::Internal,
        "The commit message is empty; write a message first.",
    )
}

/// The summary for a commit Git refused with exit code 1: its own `fatal:` or `error:`
/// line, otherwise a hook's.
fn refused_message(output: &str) -> String {
    match output
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
    {
        Some(reason) => format!("git commit failed: {reason}"),
        None => "The commit was refused, most likely by a hook; see its output.".into(),
    }
}

/// Replaces Git's message with one the person can act on for a missing identity, and adds
/// the pinentry hint when signing could not ask for a passphrase.
pub(crate) fn explain(mut err: CoreError) -> CoreError {
    let text = format!("{}\n{}", err.message, err.detail.as_deref().unwrap_or(""));
    if NO_IDENTITY.iter().any(|s| text.contains(s)) {
        err.message = "Git does not know who you are. Set your name and email with \
                       `git config --global user.name \"Your Name\"` and \
                       `git config --global user.email you@example.com`, then commit again."
            .into();
    } else if text.contains("Inappropriate ioctl for device") {
        err.message = format!("{} {PINENTRY_HINT}", err.message.trim_end());
    }
    err
}

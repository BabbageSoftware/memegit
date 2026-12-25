//! The one error type every core operation returns.

/// An error the core reports to the interface.
#[derive(Debug, Clone, serde::Serialize, specta::Type, thiserror::Error)]
#[error("{message}")]
pub struct CoreError {
    /// What went wrong, for the interface to choose how to present it.
    pub kind: ErrorKind,
    /// The sentence shown to the person, in the app's own words; it may name a path, a
    /// branch or a commit. A `GitFailed` message from a Git run quotes Git's `fatal:` or
    /// `error:` line (or its last line of error output), redacted.
    pub message: String,
    /// More about the failure, shown under the message when there is one: often Git's
    /// own output or a library's error text.
    pub detail: Option<String>,
    /// The operation log entry of the Git command that failed, when one ran; the
    /// interface links its notice to that entry. A plain TypeScript `number`: never
    /// near 2^53.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(type = Option<u32>)]
    pub log_entry: Option<u64>,
}

/// What went wrong, so the interface can choose how to present it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, specta::Type)]
pub enum ErrorKind {
    /// No open repository at what was asked for: the path is not inside a Git repository,
    /// the tab's folder is missing, the tab is no longer open, or the recent entry is no
    /// longer listed.
    NotARepo,
    /// The repository opened has no working tree.
    BareRepo,
    /// No usable `git` program was found.
    GitMissing,
    /// The `git` program found is older than the version memegit needs.
    GitTooOld,
    /// A path from the interface the core may not act on: not inside the working tree, or
    /// not the folder the folder picker last returned (a clone's or a new repository's).
    PathOutsideRepo,
    /// A Git command failed, or the core refused an operation before or instead of running
    /// Git (nothing staged, a path with no conflict, a merge commit to cherry-pick, lines
    /// that cannot be staged alone), for a reason no other kind names.
    GitFailed,
    /// A branch delete (not forced) that Git refused because the branch is not fully
    /// merged.
    NotMerged,
    /// The operation stopped before it finished, or before it began: cancelled by the
    /// person, a wait given up, or GitHub's sign-in code expired or was refused. The
    /// message says what was done.
    Cancelled,
    /// A Git command stopped because a credential prompt it raised was cancelled or not
    /// answered in time.
    PromptRefused,
    /// Refused because the same thing is already running or already there (an operation
    /// id in use, an SSH key being made or already present).
    Busy,
    /// Something outside the core failed or refused: a file, a folder or the repository
    /// could not be read or written, or is not what the operation needs; a program it
    /// starts (the login shell, `ssh-keygen`), the Keychain, the browser, the clipboard or
    /// GitHub failed or refused; or a terminal is no longer open. The message says which.
    Io,
    /// A request the core refuses (not valid, not possible now, or not ready yet); a read
    /// or command that stopped unexpectedly; or an answer or state the core does not expect
    /// (a reply from GitHub or output from `ssh-keygen` it cannot use, a system service
    /// that failed or could not start, a repository that seems damaged, a history too wide
    /// to draw). The message says which.
    Internal,
    /// A push (not forced) that the remote refused because the remote branch has
    /// commits this one does not: Git's `[rejected]` with `non-fast-forward`, `fetch
    /// first` or `stale info`. Not set for a hook's refusal (`[remote rejected]`),
    /// authentication, the network, or a missing upstream; those stay `GitFailed`.
    PushRejected,
    /// A file save refused because the file on disk is no longer what was read (the
    /// conflict editor's `expected` text): nothing was written.
    FileChanged,
    /// A continue or skip of a stopped rebase that would drop the commits squashed into the
    /// commit it stopped at, sent without the person's agreement: nothing was run. Asked,
    /// the interface sends it again with the agreement.
    ConfirmDrop,
    /// GitHub refused a pull request as already open from the branch into the target: the
    /// interface asks for the branch's open pull requests again.
    PullAlreadyOpen,
    /// GitHub refused a pull request for a reason memegit does not tell apart ("any
    /// other 422"): the interface asks for the branch's open pull requests again.
    PullRefused,
    /// A run the GitHub sign-in was to answer failed after one of its questions was refused
    /// (not Git's one expected question, a second question, or the sign-in gone by the time
    /// Git asked). The message is the app's own sentence; nothing of Git's is carried. The
    /// interface offers `Connect…`. The sign-in itself is kept.
    SignInFailed,
    /// A pull request is no longer as the held list says (GitHub's `409` on a merge, or a
    /// number or head the list does not hold): the interface asks for the list again.
    PullChanged,
    /// GitHub refused creating a repository: the owner already has one of that name. The
    /// form stays open for another name.
    GithubNameTaken,
    /// GitHub refused creating a repository in an organisation that does not allow it.
    GithubOrgRefused,
    /// GitHub refused for want of a permission of the sign-in: connect again in Settings.
    GithubNoPermission,
    /// GitHub's rate limit refused a request about a repository.
    GithubRateLimited,
}

/// The result of every core operation: a value, or the `CoreError` that explains why not.
pub type Result<T> = std::result::Result<T, CoreError>;

impl CoreError {
    /// An error of `kind` with no detail.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: None,
            log_entry: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_sets_kind_and_message_without_detail() {
        let err = CoreError::new(ErrorKind::Busy, "queue busy");
        assert_eq!(err.kind, ErrorKind::Busy);
        assert_eq!(err.to_string(), "queue busy");
        assert_eq!(err.detail, None);
    }
}

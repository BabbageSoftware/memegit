//! The one error type every core operation returns.

/// An error the core reports to the interface.
#[derive(Debug, Clone, serde::Serialize, specta::Type, thiserror::Error)]
#[error("{message}")]
pub struct CoreError {
    pub kind: ErrorKind,
    pub message: String,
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
    NotARepo,
    BareRepo,
    GitMissing,
    GitTooOld,
    PathOutsideRepo,
    GitFailed,
    NotMerged,
    Cancelled,
    PromptRefused,
    Busy,
    Io,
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
    /// GitHub refused a pull request for a reason memegit does not tell apart (Part 4's
    /// "any other 422"): the interface asks for the branch's open pull requests again.
    PullRefused,
    /// A run the GitHub sign-in was to answer failed after one of its questions was refused
    /// (not Git's one expected question, a second question, or the sign-in gone by the time
    /// Git asked). The message is the design's sentence; nothing of Git's is carried. The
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

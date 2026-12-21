//! The one error type every core operation returns.

/// An error the core reports to the interface.
#[derive(Debug, Clone, serde::Serialize, specta::Type, thiserror::Error)]
#[error("{message}")]
pub struct CoreError {
    pub kind: ErrorKind,
    pub message: String,
    pub detail: Option<String>,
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
}

pub type Result<T> = std::result::Result<T, CoreError>;

impl CoreError {
    /// An error of `kind` with no detail.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: None,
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

//! Read-only views of a repository, made in-process with `gix`. Only
//! `status::status_with_git`, the reference for the status tests and benchmark, runs `git`.

pub mod commits;
pub mod diff;
mod file;
pub mod refs;
pub mod renames;
pub mod status;

pub use file::file_text;

use gix::bstr::BStr;

use crate::{CoreError, ErrorKind};

/// Repository text (names, messages, paths) as a `String`, replacing bytes that are not
/// valid UTF-8 instead of rejecting them.
pub(crate) fn lossy(text: &BStr) -> String {
    String::from_utf8_lossy(text).into_owned()
}

/// An `Io` error for a repository read that failed.
pub(crate) fn read_error(message: impl Into<String>, e: impl std::fmt::Display) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: message.into(),
        detail: Some(e.to_string()),
        log_entry: None,
    }
}

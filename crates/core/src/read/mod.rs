//! Read-only views of a repository, made in-process with `gix`, which never start a
//! program the repository's configuration names: diffs clear every filter driver and
//! use no text conversion or diff program (`diff`), and the status of a repository that
//! configures a filter driver is not read in-process at all.
//!
//! Some reads run `git` instead: `status::status` for such a repository (`git status`, with
//! the environment `git` children get, so the driver's program runs as Git runs it, under
//! Git's own trust rules), `status::status_with_git`, the reference for the status
//! tests and benchmark, and a file's history (`history`) and blame (`blame`), which use
//! Git's own rename following and blame through the app's Git runner (`git_read`). Those
//! two start no program the repository names either: no text conversion, external diff,
//! file system monitor, signature check or pager; no filter driver (a working-tree or
//! index blame of a file a driver applies to is refused); and no fetch of a partial
//! clone's missing objects, so no `remote.*.uploadpack` or `core.sshCommand` and no network.

pub mod blame;
pub mod commits;
mod conflict_sides;
pub mod diff;
mod file;
pub mod flow;
pub mod forecast;
pub mod git_read;
pub mod history;
pub(crate) mod merge_tool;
pub mod pull_request;
pub mod rebase_list;
pub mod refs;
pub mod renames;
pub mod status;
pub mod upstream;
pub mod worktrees;

pub use conflict_sides::{ConflictSides, SideText, conflict_sides};
pub use file::file_text;
pub use merge_tool::merge_tool;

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
        access: None,
    }
}

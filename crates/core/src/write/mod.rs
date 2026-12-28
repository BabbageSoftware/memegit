//! Everything that changes a repository runs the real `git` through here: one
//! [`RepoWriter`] queue per repository over a shared [`GitRunner`].

pub mod background_fetch;
pub mod branch_ops;
pub mod clone_url;
mod commit_ops;
pub mod conflict_ops;
pub mod env;
pub mod flow_ops;
pub mod github_remote;
pub mod history_ops;
mod index_ops;
pub mod merge_tool_ops;
pub mod net;
pub mod patch;
pub mod preview;
pub mod progress;
pub mod pull_ops;
pub mod queue;
pub mod rebase_interactive;
pub(crate) mod remote_address;
pub mod remote_manage;
pub mod remote_ops;
pub mod reset_ops;
pub mod runner;
pub mod stash_ops;
pub mod tag_ops;
mod undo_ops;
pub mod worktree_ops;

pub use conflict_ops::ConflictSide;
pub use env::EnvSource;
pub use history_ops::{FastForward, OpOutcome, ResetMode};
pub use index_ops::SUBMODULE_NOT_DISCARDED;
pub use merge_tool_ops::MergeToolOutcome;
pub use queue::{RepoWriter, WriteTurn, cancellable};
pub use runner::{CancelToken, GitCmd, GitOutput, GitRunner, LineCallback};

//! Everything that changes a repository runs the real `git` through here: one
//! [`RepoWriter`] queue per repository over a shared [`GitRunner`].

pub mod branch_ops;
pub mod clone_url;
pub mod env;
pub mod history_ops;
pub mod progress;
pub mod queue;
pub mod remote_ops;
pub mod runner;
pub mod stash_ops;

pub use env::EnvSource;
pub use history_ops::{OpOutcome, ResetMode};
pub use queue::{RepoWriter, WriteTurn};
pub use runner::{CancelToken, GitCmd, GitOutput, GitRunner, LineCallback};

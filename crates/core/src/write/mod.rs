//! Everything that changes a repository runs the real `git` through here: one
//! [`RepoWriter`] queue per repository over a shared [`GitRunner`].

mod commit_ops;
pub mod env;
mod index_ops;
pub mod patch;
pub mod queue;
pub mod runner;

pub use env::EnvSource;
pub use queue::RepoWriter;
pub use runner::{CancelToken, GitCmd, GitOutput, GitRunner, LineCallback};

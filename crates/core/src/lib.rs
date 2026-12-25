//! memegit-core: all Git logic. No Tauri dependency.

pub mod error;
pub mod github;
pub mod graph;
pub mod oplog;
pub mod platform;
pub mod prompt;
pub mod read;
pub mod repo;
pub mod resolve;
pub mod steps;
pub mod terminal;
#[cfg(test)]
mod test_env;
pub mod watch;
pub mod write;

pub use error::{CoreError, ErrorKind, Result};
pub use repo::{HeadState, Repo, is_branch_name, is_tag_name};

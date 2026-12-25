//! memegit-core: all Git logic. No Tauri dependency.

// Every item has a comment, unit tests aside (`not(test)` leaves out the `#[cfg(test)]` code a
// test build compiles); the clippy half is checked only when clippy runs.
#![cfg_attr(not(test), deny(missing_docs, clippy::missing_docs_in_private_items))]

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

pub use error::{CoreError, ErrorKind, Result, one_line};
pub use repo::{HeadState, Repo, is_branch_name, is_tag_name};

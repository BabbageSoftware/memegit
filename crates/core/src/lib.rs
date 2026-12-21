//! memegit-core: all Git logic. No Tauri dependency.

pub mod error;
pub mod graph;
pub mod platform;
pub mod read;
pub mod repo;

pub use error::{CoreError, ErrorKind, Result};
pub use repo::{HeadState, Repo};

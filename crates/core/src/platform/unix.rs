//! Unix specifics for locating Git.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// Install locations checked after `PATH`, in order.
const FALLBACKS: [&str; 3] = [
    "/opt/homebrew/bin/git",
    "/usr/local/bin/git",
    "/usr/bin/git",
];

/// Every place `git` may be, in search order, without duplicates: `PATH` first.
pub(super) fn git_candidates() -> Vec<PathBuf> {
    let from_path: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .map(|dir| dir.join("git"))
                .collect()
        })
        .unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    for candidate in from_path
        .into_iter()
        .chain(FALLBACKS.iter().map(PathBuf::from))
    {
        if candidate.is_absolute() && !out.contains(&candidate) {
            out.push(candidate);
        }
    }
    out
}

/// A regular file with an execute bit set.
pub(super) fn is_executable(path: &Path) -> bool {
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

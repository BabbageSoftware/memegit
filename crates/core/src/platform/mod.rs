//! Everything that differs between operating systems lives under this module.
//!
//! This file holds the portable part of locating Git; `unix.rs` supplies the
//! places to look and how to tell a file is executable, and `macos.rs` the
//! process start time.

use std::path::PathBuf;
use std::process::Command;

use crate::{CoreError, ErrorKind, Result};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix as imp;
#[cfg(target_os = "macos")]
mod macos;

/// The `git` executable memegit runs, and its version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitLocation {
    pub path: PathBuf,
    pub version: (u32, u32, u32),
}

/// The oldest Git memegit supports.
pub const MIN_GIT: (u32, u32, u32) = (2, 35, 0);

/// Finds the first `git` at least [`MIN_GIT`], searching `PATH` and then the usual
/// install locations (an app started from the Dock inherits only a minimal `PATH`).
///
/// `GitMissing` when no `git` runs at all; `GitTooOld` when every one found is older.
pub fn locate_git() -> Result<GitLocation> {
    let mut too_old: Option<GitLocation> = None;
    for path in imp::git_candidates() {
        if !imp::is_executable(&path) {
            continue;
        }
        let Some(version) = git_version(&path) else {
            continue;
        };
        let found = GitLocation { path, version };
        if version >= MIN_GIT {
            return Ok(found);
        }
        too_old.get_or_insert(found);
    }
    let (major, minor, _) = MIN_GIT;
    match too_old {
        Some(old) => {
            let (a, b, c) = old.version;
            Err(CoreError {
                kind: ErrorKind::GitTooOld,
                message: format!("memegit needs Git {major}.{minor} or newer; found {a}.{b}.{c}."),
                detail: Some(old.path.display().to_string()),
            })
        }
        None => Err(CoreError::new(
            ErrorKind::GitMissing,
            format!("Git was not found. memegit needs Git {major}.{minor} or newer."),
        )),
    }
}

/// When the operating system created this process, so a launch time measured from it
/// includes everything before `main` (loading, linking, static initialisers).
#[cfg(target_os = "macos")]
pub fn process_start_time() -> std::time::SystemTime {
    macos::process_start_time()
}

/// Opens `path` for reading without following a symlink at its end and without blocking,
/// so a file swapped for a symlink or a FIFO after it was checked cannot redirect or hang
/// the read. The caller checks the opened file's type before reading it.
#[cfg(target_os = "macos")]
pub fn open_no_follow(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    macos::open_no_follow(path)
}

/// Reads `major.minor.patch` from `git --version` output; extra parts are ignored
/// (`2.35.1.windows.2`) and a missing patch counts as 0.
pub fn parse_git_version(s: &str) -> Option<(u32, u32, u32)> {
    let version = s
        .trim()
        .strip_prefix("git version ")?
        .split_whitespace()
        .next()?;
    let mut parts = version.split('.').map(|p| p.parse::<u32>().ok());
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().flatten().unwrap_or(0);
    Some((major, minor, patch))
}

/// Runs `<path> --version`; `None` if it does not run or prints no version.
fn git_version(path: &std::path::Path) -> Option<(u32, u32, u32)> {
    let out = Command::new(path)
        .arg("--version")
        .env("LC_MESSAGES", "C")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_git_version(&String::from_utf8_lossy(&out.stdout))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    #[test]
    #[cfg(target_os = "macos")]
    fn process_start_time_is_before_now_and_within_a_minute() {
        let started = super::process_start_time();
        let age = SystemTime::now()
            .duration_since(started)
            .expect("the process started before now");
        assert!(age < Duration::from_secs(60), "started {age:?} ago");
    }
}

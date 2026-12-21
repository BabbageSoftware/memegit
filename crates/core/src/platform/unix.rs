//! Unix specifics: locating Git, starting children in their own session, and
//! ending a child together with everything it started.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;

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

/// A program that answers nothing and exits non-zero, for prompts no one may answer.
pub(super) const NO_ANSWER: &str = "/usr/bin/false";

/// The user's login shell: `$SHELL`, else the macOS default.
pub(super) fn user_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/bin/zsh"))
}

/// Starts `shell -ilc script` with stdout piped, in a session of its own so it has no
/// terminal to wait on and [`kill_group`] reaches everything it starts.
pub(super) fn spawn_login_shell(shell: &Path, script: &str) -> io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(shell);
    cmd.arg("-ilc")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: `setsid` is async-signal-safe and touches no memory of this process.
    unsafe { cmd.pre_exec(new_session) };
    cmd.spawn()
}

/// Makes a child the leader of a new session and process group, detached from any
/// terminal: nothing it starts can read a terminal, and [`kill_group`] reaches it all.
pub(super) fn lead_own_group(cmd: &mut tokio::process::Command) {
    // SAFETY: as in `spawn_login_shell`.
    unsafe { cmd.pre_exec(new_session) };
}

/// Sends `SIGKILL` to every process in the group led by `pid`.
pub(super) fn kill_group(pid: u32) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: plain system call; a group that no longer exists is reported as ESRCH.
    unsafe { libc::killpg(pid, libc::SIGKILL) };
}

fn new_session() -> io::Result<()> {
    // SAFETY: plain system call, run in the child between fork and exec.
    if unsafe { libc::setsid() } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

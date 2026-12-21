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

/// Device and inode of the folder at `path`, not following a symbolic link.
pub(super) fn dir_identity(path: &Path) -> super::DirIdentity {
    use std::os::unix::fs::MetadataExt;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => super::DirIdentity::Folder(meta.dev(), meta.ino()),
        _ => super::DirIdentity::NotAFolder,
    }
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
    signal_group(pid, libc::SIGKILL);
}

/// Sends `SIGTERM` to every process in the group led by `pid`.
pub(super) fn terminate_group(pid: u32) {
    signal_group(pid, libc::SIGTERM);
}

fn signal_group(pid: u32, signal: libc::c_int) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: plain system call; a group that no longer exists is reported as ESRCH.
    unsafe { libc::killpg(pid, signal) };
}

/// True while some process in the group led by `pid` can still be signalled: a
/// group holding only its exited, unreaped leader answers `EPERM`, an empty one `ESRCH`.
pub(super) fn group_has_live_member(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: plain system call; signal 0 only checks that a target exists.
    unsafe { libc::killpg(pid, 0) == 0 }
}

/// Whether the child `pid` of this process has exited, without reaping it: an exited
/// child stays a zombie, so its process id (and group id) is not given to another
/// process until it is waited for. An error when `pid` is no child to wait for (it has
/// been reaped already).
pub(super) fn child_exited(pid: u32) -> io::Result<bool> {
    let id = libc::id_t::try_from(pid).map_err(io::Error::other)?;
    // SAFETY: `siginfo_t` is plain data; all-zero is a valid value.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let options = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
    // SAFETY: plain system call writing into `info`, which we own.
    if unsafe { libc::waitid(libc::P_PID, id, &mut info, options) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // With WNOHANG, a child still running leaves `info` zeroed.
    Ok(info.si_signo != 0)
}

/// Runs `hook` when this process exits through `exit` (which is how the app's event
/// loop ends) or returns from `main`; not when a signal ends it.
pub(super) fn at_exit(hook: extern "C" fn()) {
    // SAFETY: registers a plain function; it is called once, at exit.
    unsafe { libc::atexit(hook) };
}

fn new_session() -> io::Result<()> {
    // SAFETY: plain system call, run in the child between fork and exec.
    if unsafe { libc::setsid() } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The prompt transport: a Unix domain socket.
pub(super) type Listener = std::os::unix::net::UnixListener;
pub(super) type Stream = std::os::unix::net::UnixStream;

/// The longest socket path the kernel accepts, in bytes, not counting the final NUL
/// (`sizeof(sockaddr_un.sun_path) - 1`).
pub(super) const MAX_SOCKET_PATH: usize = {
    // SAFETY: `sockaddr_un` is plain data; all-zero is a valid value.
    let addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    addr.sun_path.len() - 1
};

/// Makes `dir` a folder only this user can enter: created with mode 0700 if missing;
/// an existing one must be a real folder (not a link) owned by this user, and is set
/// to 0700.
pub(super) fn make_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(io::Error::other("it is not a folder"));
    }
    // SAFETY: plain system call with no arguments.
    if meta.uid() != unsafe { libc::geteuid() } {
        return Err(io::Error::other("it belongs to another user"));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// Creates a new folder at `path`, mode 0700; fails if anything is already there.
pub(super) fn create_private_dir(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().mode(0o700).create(path)
}

/// Removes whatever is at `path` (a socket left by a crashed run) and listens on a
/// new socket there, readable and writable by this user only.
pub(super) fn listen(path: &Path) -> io::Result<Listener> {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = Listener::bind(path)?;
    // The folder is 0700, so nobody else can reach the socket in between.
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

pub(super) fn connect(path: &Path) -> io::Result<Stream> {
    Stream::connect(path)
}

/// True when the process at the other end of `stream` runs as this user.
pub(super) fn peer_is_same_user(stream: &Stream) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: plain system call with no arguments.
    let me = unsafe { libc::geteuid() };
    peer_uid(stream.as_raw_fd()) == Some(me)
}

#[cfg(target_os = "linux")]
fn peer_uid(fd: libc::c_int) -> Option<libc::uid_t> {
    // SAFETY: `ucred` is plain data; getsockopt writes at most `len` bytes into it.
    let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(cred.uid)
}

#[cfg(not(target_os = "linux"))]
fn peer_uid(fd: libc::c_int) -> Option<libc::uid_t> {
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: plain system call writing two integers we own.
    let rc = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
    (rc == 0).then_some(uid)
}

/// Fills `buf` from the operating system's secure random generator.
pub(super) fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    // getentropy gives at most 256 bytes per call.
    for chunk in buf.chunks_mut(256) {
        // SAFETY: writes exactly `chunk.len()` bytes into memory we own.
        if unsafe { libc::getentropy(chunk.as_mut_ptr().cast(), chunk.len()) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

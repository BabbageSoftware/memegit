//! macOS specifics: the kernel's record of when this process was created, the list of
//! every process, opening a file without following a link anywhere in its path, whether
//! this process may write a file, and copying a file's extended attributes and access
//! control list. Everything else of the contract comes from `unix.rs`, re-exported here,
//! so `mod.rs` reaches all of it as `os::…`.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub(super) use super::unix::{
    Listener, MAX_SOCKET_PATH, NO_ANSWER, PtyFd, Stream, at_exit, child_exited, connect,
    create_private_dir, dir_identity, group_has_live_member, hang_up_session, is_executable,
    kill_group, kill_session, lead_own_group, lead_own_group_std, listen, make_private_dir,
    make_symlink, peer_is_same_user, process_alive, pty_fd, random_bytes, session_has_live_member,
    set_executable, spawn_login_shell, terminate_group, wait_child_exited, wake_pipe,
    write_private_file,
};

/// Install locations checked after `PATH`, in order.
const FALLBACKS: [&str; 3] = [
    "/opt/homebrew/bin/git",
    "/usr/local/bin/git",
    "/usr/bin/git",
];

/// Every place `git` may be, in search order, without duplicates: `PATH` first.
pub(super) fn git_candidates() -> Vec<PathBuf> {
    super::unix::git_candidates_with(&FALLBACKS)
}

/// The user's login shell: `$SHELL`, else the macOS default.
pub(super) fn user_shell() -> PathBuf {
    shell_or_default(std::env::var_os("SHELL"))
}

/// The rule of [`user_shell`], given the value of `$SHELL`: it, unless unset or
/// empty; else `/bin/zsh`.
pub(super) fn shell_or_default(shell: Option<std::ffi::OsString>) -> PathBuf {
    shell
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/bin/zsh"))
}

/// When the kernel created this process, from `proc_pidinfo(PROC_PIDTBSDINFO)`.
pub(super) fn process_start_time() -> SystemTime {
    // SAFETY: `proc_bsdinfo` is plain data, so all-zero is a valid value, and
    // `proc_pidinfo` writes at most `size` bytes into it.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    let written = unsafe {
        libc::proc_pidinfo(
            std::process::id() as libc::c_int,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    // Reading our own process cannot be refused; a failure here is a broken OS.
    assert_eq!(written, size, "proc_pidinfo could not read this process");
    SystemTime::UNIX_EPOCH
        + Duration::from_secs(info.pbi_start_tvsec)
        + Duration::from_micros(info.pbi_start_tvusec)
}

/// Opens `path` for reading without following a symlink anywhere in it (`O_NOFOLLOW_ANY`)
/// and without waiting: a FIFO opened this way does not block until a writer appears, and
/// a terminal device does not become our controlling terminal.
pub(super) fn open_no_follow(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW_ANY | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)
}

/// [`super::writable`]: `access(2)` with `W_OK`.
pub(super) fn writable(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: `path` is a NUL-terminated string that lives for the call.
    unsafe { libc::access(path.as_ptr(), libc::W_OK) == 0 }
}

/// [`super::copy_attributes`]: `fcopyfile` with the extended attributes and the ACL only.
pub(super) fn copy_attributes(from: &std::fs::File, to: &std::fs::File) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: both descriptors are open for the length of the call; no state is passed.
    let done = unsafe {
        libc::fcopyfile(
            from.as_raw_fd(),
            to.as_raw_fd(),
            std::ptr::null_mut(),
            libc::COPYFILE_XATTR | libc::COPYFILE_ACL,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Every process id in the system, from `proc_listallpids`; empty if it fails.
pub(super) fn all_pids() -> Vec<libc::pid_t> {
    // SAFETY: with no buffer it only counts.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // Room for processes started between the two calls.
    let mut pids: Vec<libc::pid_t> = vec![0; count + 64];
    let bytes = libc::c_int::try_from(pids.len() * std::mem::size_of::<libc::pid_t>())
        .unwrap_or(libc::c_int::MAX);
    // SAFETY: writes at most `bytes` bytes into `pids`, which holds that many.
    let found = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(found).unwrap_or(0).min(pids.len()));
    pids.retain(|pid| *pid > 0);
    pids
}

//! macOS specifics: the kernel's record of when this process was created, the list of
//! every process, opening a file without following a link anywhere in its path, whether
//! this process may write a file, copying a file's extended attributes and access control
//! list, and where the app keeps its local data. Everything else of the contract comes from `unix.rs`, re-exported here,
//! so `mod.rs` reaches all of it as `os::…`.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

pub(super) use super::unix::{
    CAT_PROGRAM, COPY_PROGRAM, EXIT_DRAIN_WAIT, LINKS_MAY_BE_FILES, Listener,
    MAKING_LINKS_MAY_BE_REFUSED, MAX_SOCKET_PATH, NAME_SEPARATORS, NULL_DEVICE, PtyFd,
    REFUSES_WITHOUT_HOOKS_PATH, SED_PROGRAM, Stream, Tree, Wake, Waker, at_exit, canonical,
    canonical_same, canonical_starts_with, child_exited, compares_executable_bit, connect,
    create_private_dir, dir_identity, drop_master, env_name_key, extra_name_rule,
    identity_path_rule, is_executable, lead_own_group, lead_own_group_std, listed_path_allowed,
    listed_path_matches, listen, listener_gone, make_private_dir, make_symlink, module_base,
    no_answer_program, no_console, no_console_tokio, no_hooks_path, path_starts_with,
    peer_is_same_user, process_alive, process_env, program_in, prompt_endpoint, pty_reader_fd,
    pty_writer_fd, random_bytes, record_native_crashes, rename_over, replace_keeping_attributes,
    same_path, set_executable, shell_word_path, spawn_login_shell, stat_fields, wait_child_exited,
    wake, wake_pipe, working_file_executable, write_private_file,
};

/// The app's identifier (`tauri.conf.json`): the name of its folder under Application
/// Support, as Tauri names it.
const APP_IDENTIFIER: &str = "com.gitperseus.app";

/// [`super::app_local_data_dir`]: `Library/Application Support/com.gitperseus.app` in the home
/// folder, as Tauri resolves its local data folder (the `dirs` crate's `data_local_dir`: the
/// home folder from `$HOME`, else the account's); `None` when no home folder is known.
pub(super) fn app_local_dir() -> Option<PathBuf> {
    std::env::home_dir().map(|home| {
        home.join("Library/Application Support")
            .join(APP_IDENTIFIER)
    })
}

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

/// [`super::OS_NAME`] on this system.
pub(super) const OS_NAME: &str = "macos";

/// [`super::UNDO_KEYS`]: Command-Z, as the core's sentences have always said it.
pub(super) const UNDO_KEYS: &str = "⌘Z";

/// [`super::prompt_parent_dir`]: the temporary folder, which on macOS is per user
/// (`$TMPDIR`).
pub(super) fn prompt_parent_dir() -> PathBuf {
    std::env::temp_dir()
}

/// [`super::key_parent`]: the settings folder; it does not roam on macOS.
pub(super) fn key_parent(config: &std::path::Path, _local_data: &std::path::Path) -> PathBuf {
    config.to_path_buf()
}

/// [`super::terminal_shell`]: the login shell ([`user_shell`]) with `-l`.
pub(super) fn terminal_shell() -> super::ShellCommand {
    super::ShellCommand {
        program: user_shell(),
        args: vec!["-l".into()],
    }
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

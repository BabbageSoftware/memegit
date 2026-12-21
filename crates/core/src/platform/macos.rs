//! macOS specifics: the kernel's record of when this process was created.

use std::time::{Duration, SystemTime};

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

//! What GitHub sign-in needs of every Unix: owner-only folders and files by their mode, and
//! today's local date (`localtime_r`).

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;

/// Creates `dir` (its parent must exist) when missing, refuses a link, and sets its mode
/// to `0700`.
pub fn private_folder(dir: &Path) -> std::io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = std::fs::symlink_metadata(dir)?;
    if !meta.is_dir() {
        return Err(std::io::Error::other("not a folder"));
    }
    owner_only(dir, 0o700)
}

/// Sets `path`'s mode to `mode` and checks that it took.
pub fn owner_only(path: &Path, mode: u32) -> std::io::Result<()> {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    let got = std::fs::symlink_metadata(path)?.permissions().mode() & 0o777;
    if got != mode {
        return Err(std::io::Error::other(format!(
            "mode is {got:o}, not {mode:o}"
        )));
    }
    Ok(())
}

/// Today's local date as `YYYY-MM-DD`.
pub fn local_date() -> String {
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    // SAFETY: `tm` is plain data; `localtime_r` fills it or returns null.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&now, &mut tm) }.is_null() {
        return "1970-01-01".into();
    }
    format!(
        "{:04}-{:02}-{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday
    )
}

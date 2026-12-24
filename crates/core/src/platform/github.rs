//! What GitHub sign-in needs from macOS: the Keychain (the token), the browser (GitHub's
//! one device page), `/usr/bin/ssh-keygen` (the app's key pair), file modes and today's
//! date.

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::github::{DEVICE_PAGE, SecretStore};
use crate::{CoreError, ErrorKind, Result};

/// The one `ssh-keygen` used: the system's, never one found on `PATH`.
const SSH_KEYGEN: &str = "/usr/bin/ssh-keygen";

/// The Keychain item's service and account.
const KEYCHAIN_SERVICE: &str = "com.memegit.app.github";
const KEYCHAIN_ACCOUNT: &str = "github.com";

/// `errSecItemNotFound`.
const ITEM_NOT_FOUND: i32 = -25300;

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

/// Runs `ssh-keygen` with `args`, no input and an empty environment; its standard output.
fn ssh_keygen(args: &[&std::ffi::OsStr], what: &str) -> Result<Vec<u8>> {
    let out = Command::new(SSH_KEYGEN)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: format!("Could not run {SSH_KEYGEN} to {what}."),
            detail: Some(e.to_string()),
            log_entry: None,
        })?;
    if !out.status.success() {
        return Err(CoreError {
            kind: ErrorKind::Io,
            message: format!("{SSH_KEYGEN} could not {what}."),
            detail: Some(String::from_utf8_lossy(&out.stderr).trim().to_string()),
            log_entry: None,
        });
    }
    Ok(out.stdout)
}

/// Makes an ed25519 key pair with no passphrase at `private` (and `private.pub`).
/// `ssh-keygen` itself refuses to replace a file: it would ask, and has no input.
pub fn ssh_keygen_ed25519(private: &Path, comment: &str) -> Result<()> {
    ssh_keygen(
        &[
            "-q".as_ref(),
            "-t".as_ref(),
            "ed25519".as_ref(),
            "-N".as_ref(),
            "".as_ref(),
            "-C".as_ref(),
            comment.as_ref(),
            "-f".as_ref(),
            private.as_os_str(),
        ],
        "make an SSH key",
    )
    .map(|_| ())
}

/// The SHA-256 fingerprint (`SHA256:…`) of the public key at `public`.
pub fn ssh_key_fingerprint(public: &Path) -> Result<String> {
    let out = ssh_keygen(
        &[
            "-l".as_ref(),
            "-E".as_ref(),
            "sha256".as_ref(),
            "-f".as_ref(),
            public.as_os_str(),
        ],
        "read the SSH key's fingerprint",
    )?;
    // `256 SHA256:… memegit (ED25519)`
    String::from_utf8_lossy(&out)
        .split_whitespace()
        .find(|w| w.starts_with("SHA256:"))
        .map(str::to_string)
        .ok_or_else(|| {
            CoreError::new(
                ErrorKind::Internal,
                "ssh-keygen printed no fingerprint for memegit's key.",
            )
        })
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

/// Opens GitHub's device page, [`DEVICE_PAGE`], in the default browser. No other address
/// can be opened this way.
pub fn open_device_page() -> Result<()> {
    let status = Command::new("/usr/bin/open")
        .arg(DEVICE_PAGE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err(CoreError::new(
            ErrorKind::Io,
            "Could not open the browser. Go to github.com/login/device yourself.",
        )),
    }
}

/// What the address of a pull request's page starts with.
const PULL_PAGES: &str = "https://github.com/";

/// Opens `address`, a pull request's page as
/// [`pulls::page_address`](crate::github::pulls::page_address) builds it, or a
/// repository's pull request list as [`pulls::list_address`](crate::github::pulls::list_address)
/// does, in the default browser. Anything else is refused: an address not on
/// `https://github.com/`, or holding a character other than the unreserved ones, `%` and `/`.
pub fn open_pull_page(address: &str) -> Result<()> {
    let path = address.strip_prefix(PULL_PAGES).unwrap_or_default();
    let shaped = !path.is_empty()
        && (path.contains("/pull/") || path.ends_with("/pulls"))
        && path.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'%' | b'/')
        });
    if !shaped {
        return Err(CoreError::new(
            ErrorKind::Internal,
            "This is not a pull request's address on GitHub.",
        ));
    }
    let status = Command::new("/usr/bin/open")
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err(CoreError::new(ErrorKind::Io, "Could not open the browser.")),
    }
}

/// The sign-in in the login Keychain: one generic password item of memegit's.
pub struct KeychainStore;

fn keychain_error(what: &str) -> CoreError {
    // The Keychain's own message is not shown: it says nothing the person can act on.
    CoreError::new(ErrorKind::Io, format!("Could not {what} the Keychain."))
}

impl SecretStore for KeychainStore {
    fn load(&self) -> Result<Option<String>> {
        use security_framework::passwords::get_generic_password;
        match get_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT) {
            Ok(bytes) => Ok(String::from_utf8(bytes).ok()),
            Err(e) if e.code() == ITEM_NOT_FOUND => Ok(None),
            Err(_) => Err(keychain_error("read")),
        }
    }

    fn save(&self, value: &str) -> Result<()> {
        security_framework::passwords::set_generic_password(
            KEYCHAIN_SERVICE,
            KEYCHAIN_ACCOUNT,
            value.as_bytes(),
        )
        .map_err(|_| keychain_error("write to"))
    }

    fn delete(&self) -> Result<()> {
        use security_framework::passwords::delete_generic_password;
        match delete_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ITEM_NOT_FOUND => Ok(()),
            Err(_) => Err(keychain_error("delete from")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only refusals are tried here: an address of the right shape would open the browser.
    #[test]
    fn an_address_not_a_pull_requests_page_is_refused_before_anything_runs() {
        for address in [
            "",
            "https://github.com/",
            "https://github.com/login/device",
            "http://github.com/o/r/pull/1",
            "https://github.com.evil.example/o/r/pull/1",
            "https://evil.example/o/r/pull/1",
            "-a https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1 --args",
            "https://github.com/o/r/pull/1?x=1",
            "https://github.com/o/r/pull/1#x",
            "https://user@github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1\n",
            "http://github.com/o/r/pulls",
            "https://github.com/o/r/pulls?q=is:closed",
            "https://github.com/o/r/pulls#x",
            "https://github.com/o/r/pullsx",
            "https://github.com/o/r/pulls\n",
            "https://evil.example/o/r/pulls",
        ] {
            let err = open_pull_page(address).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{address}");
        }
    }
}

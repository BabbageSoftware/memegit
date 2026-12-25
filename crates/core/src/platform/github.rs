//! What GitHub sign-in needs from macOS: the Keychain (the token), the browser (GitHub's
//! device page, and the pages on GitHub the core builds, each checked by
//! `is_github_page`), the pasteboard (the code to enter there), `/usr/bin/ssh-keygen` (the
//! app's key pair), file modes and today's date.
//!
//! In this crate's unit tests `open_in_browser` and `copy_text` are twins that run nothing
//! (`#[cfg(test)]`). Other test builds compile the real ones: in the app crate's tests
//! only the app state's stand-ins for the browser and the clipboard keep them away; in
//! `crates/core/tests` nothing does, so no test there may call them. `KeychainStore` is
//! compiled into test builds too: tests avoid it only by passing a `MemoryStore`
//! (`GithubAccount::new_at`, `AppState::use_github_store`).

use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::github::{DEVICE_PAGE, SecretStore};
use crate::{CoreError, ErrorKind, Result};

/// The one `ssh-keygen` used: the system's, never one found on `PATH`.
const SSH_KEYGEN: &str = "/usr/bin/ssh-keygen";

/// The Keychain item's service and account.
const KEYCHAIN_SERVICE: &str = "com.memegit.app.github";
/// The Keychain item's account: a fixed name, not the person's login (the login is kept
/// inside the item's value, with the token).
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
    open_in_browser(DEVICE_PAGE).map_err(|_| {
        CoreError::new(
            ErrorKind::Io,
            "Could not open the browser. Go to github.com/login/device yourself.",
        )
    })
}

/// Opens `address`, a page on GitHub as the core builds it, in the default browser;
/// anything [`is_github_page`] does not accept is refused before anything runs.
pub fn open_github_page(address: &str) -> Result<()> {
    if !is_github_page(address) {
        return Err(CoreError::new(
            ErrorKind::Internal,
            "This is not an address on GitHub that memegit opens.",
        ));
    }
    open_in_browser(address)
}

/// Runs `/usr/bin/open address`. Not compiled into tests: their twin runs nothing.
#[cfg(not(test))]
fn open_in_browser(address: &str) -> Result<()> {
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

/// The tests' twin of the browser: runs nothing, opens nothing.
#[cfg(test)]
fn open_in_browser(_address: &str) -> Result<()> {
    Err(CoreError::new(ErrorKind::Io, "No browser in tests."))
}

/// The one `pbcopy` used: the system's, never one found on `PATH`.
#[cfg(not(test))]
const PBCOPY: &str = "/usr/bin/pbcopy";

/// Puts `text` (a connect's user code) on the pasteboard through `/usr/bin/pbcopy`, given
/// on its standard input, never on a command line. Not compiled into tests: their twin
/// copies nothing.
#[cfg(not(test))]
pub fn copy_text(text: &str) -> Result<()> {
    use std::io::Write;
    let failed = || CoreError::new(ErrorKind::Io, "Could not copy the code.");
    let mut child = Command::new(PBCOPY)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| failed())?;
    let written = child
        .stdin
        .take()
        .map(|mut input| input.write_all(text.as_bytes()));
    // Standard input is closed here (dropped above), so `pbcopy` ends.
    let status = child.wait().map_err(|_| failed())?;
    match written {
        Some(Ok(())) if status.success() => Ok(()),
        _ => Err(failed()),
    }
}

/// The tests' twin of the pasteboard: runs nothing, copies nothing.
#[cfg(test)]
pub fn copy_text(_text: &str) -> Result<()> {
    Err(CoreError::new(ErrorKind::Io, "No clipboard in tests."))
}

/// Whether `address` is exactly the address of a page memegit builds on GitHub, every
/// part checked ([`GithubPage::parse`](crate::github::web::GithubPage::parse)): a
/// repository, a branch, a commit, a pull request, or a repository's pull requests.
pub fn is_github_page(address: &str) -> bool {
    crate::github::web::GithubPage::parse(address).is_some()
}

/// The sign-in in the login Keychain: one generic password item of memegit's.
pub struct KeychainStore;

/// The error shown when the Keychain refuses `what` ("read", "write to", "delete from").
/// It carries no text of the Keychain's and nothing of the item's value.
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

    /// The browser and the pasteboard are not compiled into tests: their twins run nothing
    /// and say so.
    #[test]
    fn tests_open_no_browser_and_copy_nothing() {
        assert_eq!(open_device_page().unwrap_err().kind, ErrorKind::Io);
        assert_eq!(copy_text("WDJB-MJHT").unwrap_err().kind, ErrorKind::Io);
    }

    /// The pages the core builds are accepted.
    #[test]
    fn the_pages_the_core_builds_are_accepted() {
        for address in [
            "https://github.com/o/r",
            "https://github.com/octo-cat/my.app_2",
            "https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/999999999",
            "https://github.com/o/r/pulls",
            "https://github.com/o/r/tree/main",
            "https://github.com/o/r/tree/fix/%C3%A4%231",
            "https://github.com/o/r/commit/0123456789abcdef0123456789abcdef01234567",
        ] {
            assert!(is_github_page(address), "{address}");
        }
    }

    /// Each refusal is checked to be one, then refused by the opener. The browser itself is
    /// not compiled into tests ([`open_in_browser`]'s twin runs nothing).
    #[test]
    fn an_address_not_a_page_on_github_is_refused_before_anything_runs() {
        for address in [
            "",
            "https://github.com/",
            "https://github.com/o",
            "https://github.com/o/",
            "https://github.com//r",
            "https://github.com/o//r",
            "https://github.com/o/r/tree/a//b",
            "https://github.com/o/r/tree/",
            "https://github.com/o/r/tree/a b",
            "https://github.com/o/r:x",
            "https://github.com/login/device",
            "https://github.com/login/oauth",
            "https://github.com/-o/r",
            "https://github.com/o/..",
            "https://github.com/o/r/pull/0",
            "https://github.com/o/r/pull/01",
            "https://github.com/o/r/pull/4294967296",
            "https://github.com/o/r/tree/../../../settings/tokens",
            "https://github.com/o/r/tree/%2e%2e/%2e%2e/%2e%2e/login/device",
            "https://github.com/settings/tokens",
            "https://github.com/orgs/x",
            "https://github.com/sponsors/x",
            "https://github.com/apps/x",
            "https://github.com/marketplace/x",
            "https://github.com/Login/device",
            "https://github.com/o/r/pull/x",
            "https://github.com/o/r/pull/1/files",
            "https://github.com/o/r/commit/abc",
            "https://github.com/o/r/settings",
            "https://github.com/o/r/blob/main/x",
            "http://github.com/o/r/pull/1",
            "https://github.com.evil.example/o/r/pull/1",
            "https://evil.example/o/r/pull/1",
            "-a https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1 --args",
            "https://github.com/o/r/pull/1?x=1",
            "https://github.com/o/r/pull/1#x",
            "https://user@github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1\n",
        ] {
            assert!(!is_github_page(address), "{address}");
            let err = open_github_page(address).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{address}");
        }
    }
}

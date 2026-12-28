//! What GitHub sign-in needs of the system: the secret store (the token), the browser
//! (GitHub's device page, and the pages on GitHub the core builds, each checked by
//! `is_github_page`), the clipboard (the code to enter there), `ssh-keygen` (the app's key
//! pair), owner-only files and today's date.
//!
//! This file holds the portable part (the page check, the openers, running `ssh-keygen`,
//! the tests' twins) and picks `os`: `unix.rs` has the modes and the date of every Unix,
//! `macos.rs` the Keychain, `/usr/bin/open`, `/usr/bin/pbcopy` and the `ssh-keygen` path.
//!
//! In this crate's unit tests `open_in_browser` and `copy_text` are twins that run nothing
//! (`#[cfg(test)]`). Other test builds compile the real ones: in the app crate's tests
//! only the app state's stand-ins for the browser and the clipboard keep them away; in
//! `crates/core/tests` nothing does, so no test there may call them. `KeychainStore` is
//! compiled into test builds too: tests avoid it only by passing a `MemoryStore`
//! (`GithubAccount::new_at`, `AppState::use_github_store`).

use std::path::Path;
use std::process::{Command, Stdio};

use crate::github::DEVICE_PAGE;
use crate::{CoreError, ErrorKind, Result};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as os;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use self::windows as os;

#[cfg(target_os = "macos")]
pub use macos::KeychainStore;
#[cfg(not(test))]
pub use os::copy_text;
#[cfg(not(test))]
use os::open_in_browser;
/// The system's secret store for the sign-in (the Keychain store on macOS), and its name
/// in sentences ("the Keychain"): picked from `os`, the one file per system that touches
/// the store.
pub use os::{STORE_NAME, SystemStore};
pub use os::{local_date, owner_only, private_folder};

/// Runs `ssh-keygen` (the system's, [`os::ssh_keygen_program`]) with `args`, no input and
/// an empty environment but for what the system needs to start a program at all
/// ([`os::ssh_keygen_env`]: nothing on macOS); its standard output.
fn ssh_keygen(args: &[&std::ffi::OsStr], what: &str) -> Result<Vec<u8>> {
    let program = os::ssh_keygen_program();
    let [run_failed, failed] = ssh_keygen_sentences(what);
    let mut cmd = Command::new(&program);
    super::no_console(&mut cmd);
    let out = cmd
        .args(args)
        .env_clear()
        .envs(os::ssh_keygen_env())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: run_failed,
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?;
    if !out.status.success() {
        return Err(CoreError {
            kind: ErrorKind::Io,
            message: failed,
            detail: Some(String::from_utf8_lossy(&out.stderr).trim().to_string()),
            log_entry: None,
            access: None,
        });
    }
    Ok(out.stdout)
}

/// The two sentences of a failed [`ssh_keygen`] asked to do `what`: it could not be started,
/// then it ran and failed; both name the program by its full path.
fn ssh_keygen_sentences(what: &str) -> [String; 2] {
    let program = os::ssh_keygen_program();
    let program_name = program.display();
    [
        format!("Could not run {program_name} to {what}."),
        format!("{program_name} could not {what}."),
    ]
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
    // `256 SHA256:… GitPerseus (ED25519)`
    String::from_utf8_lossy(&out)
        .split_whitespace()
        .find(|w| w.starts_with("SHA256:"))
        .map(str::to_string)
        .ok_or_else(|| {
            CoreError::new(
                ErrorKind::Internal,
                "ssh-keygen printed no fingerprint for GitPerseus's key.",
            )
        })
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
            "This is not an address on GitHub that GitPerseus opens.",
        ));
    }
    open_in_browser(address)
}

/// The tests' twin of the browser: runs nothing, opens nothing.
#[cfg(test)]
fn open_in_browser(_address: &str) -> Result<()> {
    Err(CoreError::new(ErrorKind::Io, "No browser in tests."))
}

/// The tests' twin of the pasteboard: runs nothing, copies nothing.
#[cfg(test)]
pub fn copy_text(_text: &str) -> Result<()> {
    Err(CoreError::new(ErrorKind::Io, "No clipboard in tests."))
}

/// Whether `address` is exactly the address of a page GitPerseus builds on GitHub, every
/// part checked ([`GithubPage::parse`](crate::github::web::GithubPage::parse)): a
/// repository, a branch, a commit, a pull request, a repository's pull requests, the app's
/// own access page, or an organisation's sign-on page.
pub fn is_github_page(address: &str) -> bool {
    crate::github::web::GithubPage::parse(address).is_some()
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

    /// The two sentences a failed `ssh-keygen` gives, word for word, as macOS words them:
    /// the program by its full path, then what it was asked to do.
    #[test]
    #[cfg(target_os = "macos")]
    fn ssh_keygen_failures_are_worded_with_the_program_path_on_macos() {
        let [run_failed, failed] = ssh_keygen_sentences("make an SSH key");
        assert_eq!(
            run_failed,
            "Could not run /usr/bin/ssh-keygen to make an SSH key."
        );
        assert_eq!(failed, "/usr/bin/ssh-keygen could not make an SSH key.");
        let [run_failed, failed] = ssh_keygen_sentences("read the SSH key's fingerprint");
        assert_eq!(
            run_failed,
            "Could not run /usr/bin/ssh-keygen to read the SSH key's fingerprint."
        );
        assert_eq!(
            failed,
            "/usr/bin/ssh-keygen could not read the SSH key's fingerprint."
        );
    }

    /// The store's name in sentences is the Keychain's, and the system store is the
    /// Keychain store, on macOS.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_system_store_is_the_keychain_on_macos() {
        assert_eq!(STORE_NAME, "the Keychain");
        let _: Box<dyn crate::github::SecretStore> = Box::new(SystemStore {});
        assert_eq!(
            std::any::type_name::<SystemStore>(),
            std::any::type_name::<KeychainStore>()
        );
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

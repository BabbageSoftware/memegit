//! What GitHub sign-in needs of macOS alone: the Keychain (the token), `/usr/bin/open` (the
//! browser), `/usr/bin/pbcopy` (the pasteboard) and the path of the system's `ssh-keygen`.
//! The Unix parts (modes, the date) come from `unix.rs`.

#[cfg(not(test))]
use std::process::{Command, Stdio};

use crate::github::SecretStore;
use crate::{CoreError, ErrorKind, Result};

pub use super::unix::{local_date, owner_only, private_folder};

/// The one `ssh-keygen` used: the system's, never one found on `PATH`.
const SSH_KEYGEN: &str = "/usr/bin/ssh-keygen";

/// [`super::ssh_keygen`]'s program: [`SSH_KEYGEN`].
pub(super) fn ssh_keygen_program() -> std::path::PathBuf {
    std::path::PathBuf::from(SSH_KEYGEN)
}

/// What `ssh-keygen` gets in its otherwise empty environment: nothing on macOS.
pub(super) fn ssh_keygen_env() -> Vec<(&'static str, std::ffi::OsString)> {
    Vec::new()
}

/// The Keychain item's service and account.
const KEYCHAIN_SERVICE: &str = "com.gitperseus.app.github";
/// The Keychain item's account: a fixed name, not the person's login (the login is kept
/// inside the item's value, with the token).
const KEYCHAIN_ACCOUNT: &str = "github.com";

/// `errSecItemNotFound`.
const ITEM_NOT_FOUND: i32 = -25300;

/// Runs `/usr/bin/open address`. Not compiled into tests: their twin runs nothing.
#[cfg(not(test))]
pub(super) fn open_in_browser(address: &str) -> Result<()> {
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

/// The sign-in in the login Keychain: one generic password item of GitPerseus's.
pub struct KeychainStore;

/// The system's store on macOS: the Keychain.
pub type SystemStore = KeychainStore;

/// The store as sentences name it.
pub const STORE_NAME: &str = "the Keychain";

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

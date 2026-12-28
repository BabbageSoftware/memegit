//! What GitHub sign-in needs of Windows: Credential Manager (the token), `ShellExecuteW` (the
//! browser), the Win32 clipboard (the code to enter on GitHub), the system's `ssh-keygen`,
//! owner-only folders and files (protected DACLs, made by `platform/windows/acl.rs`) and
//! today's local date (`GetLocalTime`).
//!
//! This file is the only one on Windows that touches the token's store. The store's own
//! error numbers and texts are never shown, and no error names the token.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_MAX_CREDENTIAL_BLOB_SIZE, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW,
    CredDeleteW, CredFree, CredReadW, CredWriteW,
};

use crate::github::SecretStore;
use crate::{CoreError, ErrorKind, Result};

/// Git for Windows' own `ssh-keygen`, worked out from the located `git.exe`'s path.
mod git_root;

/// The credential's target name: the Keychain item's service on macOS, so one account maps to
/// one entry in the app's own namespace.
const CREDENTIAL_TARGET: &str = "com.gitperseus.app.github";
/// The credential's user name: a fixed name, not the person's login (the login is kept inside
/// the credential's value, with the token), as the Keychain item's account on macOS.
const CREDENTIAL_USER: &str = "github.com";

/// The text `s` as a wide string ending in a zero, for a Win32 call.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Overwrites `bytes` with zeros in a way the compiler does not drop as a dead store, so a
/// copy of the token does not outlive its use in memory this file owns.
fn wipe(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: `byte` is a valid, aligned, exclusive reference to one `u8`.
        unsafe { std::ptr::write_volatile(byte, 0u8) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// A folder a Win32 call writes into a wide buffer (`fill` gets the buffer and its length in
/// units and answers the length written): `None` when the call fails or the buffer is too
/// short.
fn folder_from(fill: impl FnOnce(*mut u16, u32) -> u32) -> Option<String> {
    let mut buffer: [u16; 512] = [0u16; 512];
    let len: u32 = fill(buffer.as_mut_ptr(), buffer.len() as u32);
    if len == 0 || len as usize >= buffer.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

/// The system folder (`C:\Windows\System32`) from `GetSystemDirectoryW`, not from the
/// environment; Windows' usual place when the call fails.
fn system_folder() -> PathBuf {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    // SAFETY: `folder_from` passes a buffer writable for the length it gives.
    let answer: Option<String> =
        folder_from(|buffer, len| unsafe { GetSystemDirectoryW(buffer, len) });
    PathBuf::from(answer.unwrap_or_else(|| r"C:\Windows\System32".to_string()))
}

/// The path of Windows' own OpenSSH `ssh-keygen`: `<system folder>\OpenSSH\ssh-keygen.exe`.
fn windows_ssh_keygen() -> PathBuf {
    system_folder().join("OpenSSH").join("ssh-keygen.exe")
}

/// Git for Windows' own `ssh-keygen` next to the Git the app runs, at the one place the
/// located `git.exe`'s layout gives ([`git_root::ssh_keygen_beside_git`]: never a folder
/// above Git's root, never a drive's root). `None` when no Git is found, its layout is not
/// one of Git for Windows', or the file is not there.
fn git_ssh_keygen() -> Option<PathBuf> {
    let git: PathBuf = crate::platform::locate_git().ok()?.path;
    if !git.is_absolute() {
        return None;
    }
    let candidate: PathBuf = PathBuf::from(git_root::ssh_keygen_beside_git(git.to_str()?)?);
    let is_file: bool = std::fs::symlink_metadata(&candidate)
        .map(|m| m.is_file())
        .unwrap_or(false);
    is_file.then_some(candidate)
}

/// [`super::ssh_keygen`]'s program, decided once per run: Windows' own OpenSSH when it is
/// installed, else Git for Windows' copy next to the Git the app found (trusted as much as
/// that Git), else Windows' path (so the failure names a full path). Always an absolute path,
/// never a bare name looked up on `PATH` or in the current folder. Installing OpenSSH while
/// the app runs takes effect at its next start.
pub(super) fn ssh_keygen_program() -> PathBuf {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let system: PathBuf = windows_ssh_keygen();
            let installed: bool = std::fs::symlink_metadata(&system)
                .map(|m| m.is_file())
                .unwrap_or(false);
            if installed {
                return system;
            }
            git_ssh_keygen().unwrap_or(system)
        })
        .clone()
}

/// What `ssh-keygen` gets in its otherwise empty environment: `SystemRoot` and `SystemDrive`,
/// which a Windows program needs to start at all, and `ProgramData`, without which Windows'
/// own OpenSSH (`System32\OpenSSH`) exits with 255 and prints nothing. `SystemRoot` and
/// `SystemDrive` come from `GetSystemWindowsDirectoryW` (the shared Windows folder, which
/// `SystemRoot` names; `GetWindowsDirectoryW` may answer a private folder per user on a
/// terminal server), the drive from its first part; `ProgramData` from the known folder of
/// that name: never from this process's environment. A folder whose call fails is left out.
pub(super) fn ssh_keygen_env() -> Vec<(&'static str, OsString)> {
    use windows_sys::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut env: Vec<(&'static str, OsString)> = Vec::new();
    if let Some(data) = program_data() {
        env.push(("ProgramData", data));
    }
    // SAFETY: `folder_from` passes a buffer writable for the length it gives.
    let answer: Option<String> =
        folder_from(|buffer, len| unsafe { GetSystemWindowsDirectoryW(buffer, len) });
    let Some(windows) = answer else {
        return env;
    };
    let drive: Option<String> = windows
        .split('\\')
        .next()
        .filter(|d| d.len() == 2 && d.as_bytes()[0].is_ascii_alphabetic() && d.ends_with(':'))
        .map(str::to_string);
    env.push(("SystemRoot", OsString::from(windows)));
    if let Some(drive) = drive {
        env.push(("SystemDrive", OsString::from(drive)));
    }
    env
}

/// The machine's shared application data folder (`FOLDERID_ProgramData`, normally
/// `C:\ProgramData`), or `None` when Windows does not answer.
fn program_data() -> Option<OsString> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramData, SHGetKnownFolderPath};
    let mut path: *mut u16 = std::ptr::null_mut();
    // SAFETY: the GUID outlives the call; a null token is the current user; `path` is
    // written by the call, and freed below whether or not it succeeded.
    let result =
        unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramData, 0, std::ptr::null_mut(), &mut path) };
    let folder: Option<OsString> = (result >= 0 && !path.is_null()).then(|| {
        // SAFETY: on success `path` is a string that ends in a zero.
        let len: usize = (0..).take_while(|&i| unsafe { *path.add(i) } != 0).count();
        // SAFETY: `len` units before the zero were just read.
        OsString::from_wide(unsafe { std::slice::from_raw_parts(path, len) })
    });
    // SAFETY: freeing null is allowed; otherwise `path` came from the shell's allocator.
    unsafe { CoTaskMemFree(path.cast()) };
    folder.filter(|f| !f.is_empty())
}

/// Opens `address` with the default browser through `ShellExecuteW` and the `open` verb,
/// never through `cmd.exe` or `start` (which read `&`, `|`, `^` and `%`). The callers accept
/// only GitHub's device page and pages `is_github_page` accepts; as a second guard, anything
/// that is not a plain `https://github.com/…` address is refused here before anything runs,
/// because `ShellExecuteW` would also start a program given its path. Not compiled into
/// tests: their twin runs nothing.
#[cfg(not(test))]
pub(super) fn open_in_browser(address: &str) -> Result<()> {
    use windows_sys::Win32::Foundation::HINSTANCE;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let failed = || CoreError::new(ErrorKind::Io, "Could not open the browser.");
    let plain: bool = address.starts_with("https://github.com/")
        && !address
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"');
    if !plain {
        return Err(failed());
    }
    let verb: Vec<u16> = wide("open");
    let file: Vec<u16> = wide(address);
    // SAFETY: both strings end in a zero and outlive the call; a null window, parameters
    // and folder are allowed.
    let result: HINSTANCE = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // A value above 32 is success; 32 or less is an error code.
    if result as isize > 32 {
        Ok(())
    } else {
        Err(failed())
    }
}

/// How many times [`copy_text`] tries to open the clipboard while another program holds it.
#[cfg(not(test))]
const CLIPBOARD_TRIES: u32 = 10;

/// How long [`copy_text`] waits between two tries.
#[cfg(not(test))]
const CLIPBOARD_WAIT: std::time::Duration = std::time::Duration::from_millis(20);

/// Puts `text` (a connect's user code: the caller gives nothing else) on the clipboard as
/// Unicode text through the Win32 clipboard; no program runs. Another program may hold the
/// clipboard for a moment: opening it is tried [`CLIPBOARD_TRIES`] times. The memory block
/// belongs to the system once `SetClipboardData` takes it, and is freed here on every
/// failure before that. Not compiled into tests: their twin copies nothing.
#[cfg(not(test))]
pub fn copy_text(text: &str) -> Result<()> {
    use windows_sys::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

    let failed = || CoreError::new(ErrorKind::Io, "Could not copy the code.");
    let units: Vec<u16> = wide(text);
    let size: usize = units.len() * std::mem::size_of::<u16>();

    // SAFETY: a plain allocation; the result is checked for null.
    let block: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE, size) };
    if block.is_null() {
        return Err(failed());
    }
    // SAFETY: `block` is a live movable block of `size` bytes from `GlobalAlloc`.
    let locked: *mut core::ffi::c_void = unsafe { GlobalLock(block) };
    if locked.is_null() {
        // SAFETY: `block` is ours and not on the clipboard.
        unsafe { GlobalFree(block) };
        return Err(failed());
    }
    // SAFETY: `locked` points at `size` writable bytes, `units` holds `size` bytes, and the
    // two do not overlap; the block is unlocked right after.
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr(), locked as *mut u16, units.len());
        GlobalUnlock(block);
    }

    let mut opened: bool = false;
    for attempt in 0..CLIPBOARD_TRIES {
        if attempt > 0 {
            std::thread::sleep(CLIPBOARD_WAIT);
        }
        // SAFETY: no window is named; the clipboard is closed below on every path.
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
    }
    if !opened {
        // SAFETY: `block` is ours and not on the clipboard.
        unsafe { GlobalFree(block) };
        return Err(failed());
    }

    // SAFETY: the clipboard is open for this thread.
    let emptied: bool = unsafe { EmptyClipboard() } != 0;
    let placed: bool = emptied && {
        // SAFETY: the clipboard is open and `block` holds a zero-ended UTF-16 text.
        let set: HANDLE = unsafe { SetClipboardData(CF_UNICODETEXT as u32, block) };
        !set.is_null()
    };
    // SAFETY: the clipboard was opened above by this thread.
    unsafe { CloseClipboard() };
    if placed {
        // The system owns `block` now: it must not be freed.
        Ok(())
    } else {
        // SAFETY: `SetClipboardData` did not take `block`, so it is still ours.
        unsafe { GlobalFree(block) };
        Err(failed())
    }
}

/// The sign-in in Credential Manager: one generic credential of GitPerseus's.
pub struct CredentialStore;

/// The system's store on Windows: Credential Manager.
pub type SystemStore = CredentialStore;

/// The store as sentences name it.
pub const STORE_NAME: &str = "Windows Credential Manager";

/// The error shown when Credential Manager refuses `what` ("read", "write to", "delete
/// from"). It carries no text or number of the store's and nothing of the credential's value.
fn store_error(what: &str) -> CoreError {
    CoreError::new(ErrorKind::Io, format!("Could not {what} {STORE_NAME}."))
}

/// Reads the generic credential `target`: its value, `None` when there is none (the one
/// "no token" answer; every other failure is an error) or when the value is not UTF-8, as on
/// macOS. A value longer than the store keeps ([`CRED_MAX_CREDENTIAL_BLOB_SIZE`], the bound
/// [`save_at`] refuses) is an error, never copied. The system's copy of the value is
/// zeroed before it is freed.
fn load_at(target: &str) -> Result<Option<String>> {
    let target_w: Vec<u16> = wide(target);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: `target_w` ends in a zero and outlives the call; `found` receives a buffer
    // the system allocates, freed below with `CredFree`.
    let ok: windows_sys::core::BOOL =
        unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) };
    if ok == 0 {
        // SAFETY: plain call, right after the failed one.
        let code: u32 = unsafe { GetLastError() };
        if code == ERROR_NOT_FOUND {
            return Ok(None);
        }
        return Err(store_error("read"));
    }
    if found.is_null() {
        return Err(store_error("read"));
    }
    // SAFETY: `found` is the credential `CredReadW` returned, valid until `CredFree`.
    let (blob, size): (*mut u8, u32) =
        unsafe { ((*found).CredentialBlob, (*found).CredentialBlobSize) };
    // More than Credential Manager keeps: wiped and freed, never copied.
    let too_long: bool = size > CRED_MAX_CREDENTIAL_BLOB_SIZE;
    let mut bytes: Vec<u8> = Vec::new();
    if !blob.is_null() && size > 0 {
        // SAFETY: the blob is `size` bytes of the credential's own buffer, writable by this
        // process, and nothing else uses it until `CredFree`.
        let system_copy: &mut [u8] = unsafe { std::slice::from_raw_parts_mut(blob, size as usize) };
        if !too_long {
            bytes.extend_from_slice(system_copy);
        }
        wipe(system_copy);
    }
    // SAFETY: `found` came from `CredReadW` and is freed once.
    unsafe { CredFree(found as *const core::ffi::c_void) };
    if too_long {
        return Err(store_error("read"));
    }
    match String::from_utf8(bytes) {
        Ok(value) => Ok(Some(value)),
        Err(e) => {
            let mut left: Vec<u8> = e.into_bytes();
            wipe(&mut left);
            Ok(None)
        }
    }
}

/// Keeps `value` as the generic credential `target`, replacing any kept before. Persisted
/// for this user on this machine (`CRED_PERSIST_LOCAL_MACHINE`), never `ENTERPRISE`, which
/// would roam the token to other machines with the profile. A value longer than Credential
/// Manager holds is refused before the call. The copy handed to the system is zeroed after.
fn save_at(target: &str, value: &str) -> Result<()> {
    if value.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
        return Err(store_error("write to"));
    }
    let mut target_w: Vec<u16> = wide(target);
    let mut user_w: Vec<u16> = wide(CREDENTIAL_USER);
    let mut blob: Vec<u8> = value.as_bytes().to_vec();
    let credential: CREDENTIALW = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target_w.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: user_w.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: every pointer in `credential` points at a live buffer of this function (the
    // strings end in a zero), and the system copies what it keeps.
    let ok: windows_sys::core::BOOL = unsafe { CredWriteW(&credential, 0) };
    wipe(&mut blob);
    if ok == 0 {
        return Err(store_error("write to"));
    }
    Ok(())
}

/// Forgets the generic credential `target`; none kept is not an error.
fn delete_at(target: &str) -> Result<()> {
    let target_w: Vec<u16> = wide(target);
    // SAFETY: `target_w` ends in a zero and outlives the call.
    let ok: windows_sys::core::BOOL =
        unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
    if ok != 0 {
        return Ok(());
    }
    // SAFETY: plain call, right after the failed one.
    let code: u32 = unsafe { GetLastError() };
    if code == ERROR_NOT_FOUND {
        return Ok(());
    }
    Err(store_error("delete from"))
}

impl SecretStore for CredentialStore {
    fn load(&self) -> Result<Option<String>> {
        load_at(CREDENTIAL_TARGET)
    }

    fn save(&self, value: &str) -> Result<()> {
        save_at(CREDENTIAL_TARGET, value)
    }

    fn delete(&self) -> Result<()> {
        delete_at(CREDENTIAL_TARGET)
    }
}

/// Creates `dir` (its parent must exist) when missing, refuses a link or anything not a
/// folder or owned by another user, and gives it a protected DACL for this user alone
/// (`platform/windows/acl.rs`'s `make_private_dir`).
pub fn private_folder(dir: &Path) -> std::io::Result<()> {
    crate::platform::os::make_private_dir(dir)
}

/// Makes the file at `path` (GitPerseus's new private SSH key) readable by this user alone.
/// Windows has no mode bits: the file's bytes are written to a new file beside it that has a
/// protected DACL for this user alone from its first instant
/// ([`crate::platform::write_private_file`]), which then takes `path`'s name
/// ([`crate::platform::rename_over`]; a rename keeps the new file's DACL). `mode` must give
/// nothing to the group or others (`0o600`, `0o700`): Windows can only keep it to this user.
/// A link at `path`, or anything not a file, is refused. On a failure the copy is removed
/// (tried twice); if both tries fail, the copy `<name>.owner-only` stays beside the key,
/// readable by this user alone, and the error is the rename's.
pub fn owner_only(path: &Path, mode: u32) -> std::io::Result<()> {
    if mode & 0o077 != 0 {
        return Err(std::io::Error::other(
            "only an owner-only mode can be kept on Windows",
        ));
    }
    let meta: std::fs::Metadata = std::fs::symlink_metadata(path)?;
    if !meta.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let Some(name) = path.file_name() else {
        return Err(std::io::Error::other("no file name"));
    };
    let mut temp_name: OsString = name.to_os_string();
    temp_name.push(".owner-only");
    let temp: PathBuf = path.with_file_name(temp_name);
    let mut bytes: Vec<u8> = std::fs::read(path)?;
    let written: std::io::Result<()> = crate::platform::write_private_file(&temp, &bytes);
    wipe(&mut bytes);
    let placed: std::io::Result<()> =
        written.and_then(|()| crate::platform::rename_over(&temp, path));
    if placed.is_err() {
        match std::fs::remove_file(&temp) {
            Ok(()) => {}
            // Never made (the write failed first): nothing to remove, no wait.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                // Another program (an antivirus scan) may hold the new file for a moment.
                std::thread::sleep(std::time::Duration::from_millis(100));
                let _ = std::fs::remove_file(&temp);
            }
        }
    }
    placed
}

/// Today's local date as `YYYY-MM-DD` (`GetLocalTime`).
pub fn local_date() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut now: SYSTEMTIME = SYSTEMTIME::default();
    // SAFETY: `now` is a valid, writable `SYSTEMTIME`.
    unsafe { GetLocalTime(&mut now) };
    format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// A credential of the tests' own (never the app's target: `name` and this process's id),
    /// deleted when made and again when dropped, so a failed assertion leaves nothing behind.
    struct TestCredential(String);

    impl TestCredential {
        /// The test credential `name`, deleted first.
        fn new(name: &str) -> TestCredential {
            let target = format!(
                "com.gitperseus.app.github.test-{name}-{}",
                std::process::id()
            );
            delete_at(&target).unwrap();
            TestCredential(target)
        }
    }

    impl Drop for TestCredential {
        fn drop(&mut self) {
            let _ = delete_at(&self.0);
        }
    }

    /// A folder under the temporary folder, removed when dropped.
    struct TestFolder(PathBuf);

    impl Drop for TestFolder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The store's name in sentences, and the system store is the Credential Manager store.
    #[test]
    fn the_system_store_is_credential_manager_on_windows() {
        assert_eq!(STORE_NAME, "Windows Credential Manager");
        let _: Box<dyn SecretStore> = Box::new(SystemStore {});
        assert_eq!(
            std::any::type_name::<SystemStore>(),
            std::any::type_name::<CredentialStore>()
        );
    }

    /// A value kept is read back byte for byte, then gone after a delete; a second delete is
    /// not an error.
    #[test]
    fn the_store_round_trips_under_a_test_target() {
        let credential = TestCredential::new("round-trip");
        let target: &str = &credential.0;
        assert_eq!(load_at(target).unwrap(), None);
        save_at(target, "v1\nlogin\ntest-value").unwrap();
        assert_eq!(
            load_at(target).unwrap().as_deref(),
            Some("v1\nlogin\ntest-value")
        );
        delete_at(target).unwrap();
        assert_eq!(load_at(target).unwrap(), None);
        delete_at(target).unwrap();
    }

    /// A second save replaces the first.
    #[test]
    fn a_save_replaces_what_was_kept() {
        let credential = TestCredential::new("overwrite");
        let target: &str = &credential.0;
        save_at(target, "first").unwrap();
        save_at(target, "second").unwrap();
        assert_eq!(load_at(target).unwrap().as_deref(), Some("second"));
        delete_at(target).unwrap();
        assert_eq!(load_at(target).unwrap(), None);
    }

    /// A value longer than Credential Manager holds is refused, naming the store and not the
    /// value, and nothing is kept.
    #[test]
    fn a_value_too_long_is_refused_without_naming_it() {
        let credential = TestCredential::new("too-long");
        let target: &str = &credential.0;
        let value = "x".repeat(CRED_MAX_CREDENTIAL_BLOB_SIZE as usize + 1);
        let err = save_at(target, &value).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Io);
        assert_eq!(
            err.message,
            "Could not write to Windows Credential Manager."
        );
        assert_eq!(load_at(target).unwrap(), None);
    }

    /// The date has the shape `YYYY-MM-DD`.
    #[test]
    fn the_local_date_is_year_month_day() {
        let date = local_date();
        let parts: Vec<&str> = date.split('-').collect();
        assert_eq!(parts.len(), 3, "{date}");
        assert_eq!(parts[0].len(), 4, "{date}");
        assert_eq!(parts[1].len(), 2, "{date}");
        assert_eq!(parts[2].len(), 2, "{date}");
        assert!(
            date.bytes().all(|b| b == b'-' || b.is_ascii_digit()),
            "{date}"
        );
        assert!(date.as_str() > "2020-01-01", "{date}");
    }

    /// The `ssh-keygen` run is named by an absolute path ending in `ssh-keygen.exe`, and its
    /// environment carries `SystemRoot` (an absolute folder) and `SystemDrive` (`X:`).
    #[test]
    fn ssh_keygen_is_an_absolute_path() {
        let program = ssh_keygen_program();
        assert!(program.is_absolute(), "{}", program.display());
        assert!(program.ends_with("ssh-keygen.exe"), "{}", program.display());
        let env = ssh_keygen_env();
        let root = env.iter().find(|(name, _)| *name == "SystemRoot");
        assert!(
            root.is_some_and(|(_, v)| Path::new(v).is_absolute()),
            "{env:?}"
        );
        let drive = env.iter().find(|(name, _)| *name == "SystemDrive");
        assert!(
            drive.is_some_and(|(_, v)| v.len() == 2 && v.to_string_lossy().ends_with(':')),
            "{env:?}"
        );
    }

    /// A key file made owner-only keeps its bytes, and no file is left beside it; a mode that
    /// gives others access is refused.
    #[test]
    fn owner_only_keeps_the_bytes_and_leaves_nothing_beside() {
        let folder = TestFolder(
            std::env::temp_dir().join(format!("perseus-owner-only-{}", std::process::id())),
        );
        let dir: &Path = &folder.0;
        let _ = std::fs::remove_dir_all(dir);
        private_folder(dir).unwrap();
        let key = dir.join("key");
        std::fs::write(&key, b"not a real key").unwrap();
        owner_only(&key, 0o600).unwrap();
        assert_eq!(std::fs::read(&key).unwrap(), b"not a real key");
        let names: Vec<OsString> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![OsString::from("key")]);
        assert!(owner_only(&key, 0o644).is_err());
    }
}

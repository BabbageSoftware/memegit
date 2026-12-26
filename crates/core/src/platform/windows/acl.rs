//! Owner-only folders and files on Windows (port-spec 2.10), and the security descriptor the
//! prompt pipe is created with. Each object gets, at its creation, a security descriptor whose
//! owner is this user and whose DACL is protected (nothing inherited from the parent) and holds
//! one entry: full access for this user. The user is the SID in this process's token, never a
//! name. `FA` (`FILE_ALL_ACCESS`), a specific right, rather than `GA`: an inheritable entry
//! with a generic right is split by Windows into two entries, and the check below wants one.
//!
//! The Unix half sets modes 0700 and 0600 (`unix.rs`); these functions keep its names,
//! parameters, results and error kinds (`AlreadyExists` when something is at the path). The
//! three `platform/mod.rs` reaches through `windows/mod.rs` are `pub(in crate::platform)`; the
//! helpers the pipe uses are `pub(super)`.

use std::ffi::{OsStr, c_void};
use std::io;
use std::io::Write;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
    DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetAclInformation, GetSecurityDescriptorControl,
    GetSecurityDescriptorDacl, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
};
use windows_sys::Win32::Storage::FileSystem::{
    CREATE_NEW, CreateDirectoryW, CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    READ_CONTROL, WRITE_DAC,
};
use windows_sys::core::{BOOL, PWSTR};

use super::pipe::{UserSid, wide};

/// `ACCESS_ALLOWED_ACE_TYPE` (0; `windows-sys` declares it in `Win32_System_SystemServices`,
/// a feature this file does not otherwise need), as the byte `ACE_HEADER.AceType` holds.
const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

/// A security descriptor made from SDDL text, freed with `LocalFree` when dropped.
pub(super) struct PrivateDescriptor {
    /// The self-relative descriptor `ConvertStringSecurityDescriptorToSecurityDescriptorW`
    /// allocated.
    descriptor: PSECURITY_DESCRIPTOR,
}

impl PrivateDescriptor {
    /// For a folder: `O:<user>D:P(A;OICI;FA;;;<user>)`. What is later created inside inherits
    /// the one entry.
    pub(super) fn for_folder() -> io::Result<PrivateDescriptor> {
        Self::new("OICI")
    }

    /// For a file or a pipe: `O:<user>D:P(A;;FA;;;<user>)`.
    pub(super) fn for_object() -> io::Result<PrivateDescriptor> {
        Self::new("")
    }

    /// `O:<user>D:P(A;<flags>;FA;;;<user>)`, the user from this process's token.
    fn new(flags: &str) -> io::Result<PrivateDescriptor> {
        let user = UserSid::of_this_process()?;
        let sid = sid_text(&user)?;
        let sddl = format!("O:{sid}D:P(A;{flags};FA;;;{sid})");
        let sddl: Vec<u16> = wide(OsStr::new(&sddl))?;
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `sddl` is NUL-terminated and outlives the call; writes one pointer we then
        // own (freed in `drop`); the size is not asked for.
        let ok: BOOL = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(PrivateDescriptor { descriptor })
    }

    /// Security attributes naming this descriptor, not inheritable by child processes. Valid
    /// while `self` lives.
    pub(super) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.descriptor,
            bInheritHandle: 0,
        }
    }

    /// The descriptor's DACL, valid while `self` lives.
    fn dacl(&self) -> io::Result<*const ACL> {
        let mut present: BOOL = 0;
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut defaulted: BOOL = 0;
        // SAFETY: the descriptor is valid while `self` lives; writes two flags and a pointer
        // into it.
        let ok: BOOL = unsafe {
            GetSecurityDescriptorDacl(self.descriptor, &mut present, &mut dacl, &mut defaulted)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if present == 0 || dacl.is_null() {
            return Err(io::Error::other("the private descriptor has no DACL"));
        }
        Ok(dacl)
    }
}

impl Drop for PrivateDescriptor {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated by the conversion call, for LocalFree.
        unsafe { LocalFree(self.descriptor) };
    }
}

/// The SID as text (`S-1-5-21-…`), for SDDL.
fn sid_text(user: &UserSid) -> io::Result<String> {
    let mut text: PWSTR = std::ptr::null_mut();
    // SAFETY: the SID is valid while `user` lives; writes one pointer we then own.
    if unsafe { ConvertSidToStringSidW(user.as_psid(), &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut len: usize = 0;
    // SAFETY: `text` is a NUL-terminated string the call allocated.
    while unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` units before the NUL are readable.
    let units: &[u16] = unsafe { std::slice::from_raw_parts(text, len) };
    let sid = String::from_utf16_lossy(units);
    // SAFETY: the string was allocated by the call, for LocalFree; not used after.
    unsafe { LocalFree(text.cast::<c_void>()) };
    Ok(sid)
}

/// Makes `dir` a folder only this user can open: created private if missing. An existing one
/// must be a real folder (not a link or junction) owned by this user, else it is refused; if
/// its DACL is not the protected one-entry DACL [`create_private_dir`] gives, it is set to that
/// DACL and read back, as the Unix half sets an own folder to 0700. Refused when that repair
/// fails.
pub(in crate::platform) fn make_private_dir(dir: &Path) -> io::Result<()> {
    match create_private_dir(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => check_private_dir(dir),
        Err(e) => Err(e),
    }
}

/// Creates a new folder at `path`, private from its first instant (the descriptor is given to
/// `CreateDirectoryW`); `AlreadyExists` if anything, a link included, is already there.
pub(in crate::platform) fn create_private_dir(path: &Path) -> io::Result<()> {
    let descriptor = PrivateDescriptor::for_folder()?;
    let attributes = descriptor.attributes();
    let name: Vec<u16> = wide(path.as_os_str())?;
    // SAFETY: `name` is NUL-terminated; `attributes` and its descriptor outlive the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Creates a new file at `path`, private from its first instant (the descriptor is given to
/// `CreateFileW` with `CREATE_NEW`, which never opens what is there; with
/// `FILE_FLAG_OPEN_REPARSE_POINT`, so a link at `path`, even one whose target is missing, is
/// never followed: `AlreadyExists`), and writes `bytes` to it.
pub(in crate::platform) fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let descriptor = PrivateDescriptor::for_object()?;
    let attributes = descriptor.attributes();
    let name: Vec<u16> = wide(path.as_os_str())?;
    // SAFETY: `name` is NUL-terminated; `attributes` and its descriptor outlive the call; no
    // template.
    let handle: HANDLE = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    let mut file = std::fs::File::from(unsafe { OwnedHandle::from_raw_handle(handle) });
    file.write_all(bytes)
}

/// `Ok` when `dir` is a real folder (not a link or junction: opened without following one),
/// owned by this user, whose DACL is (or, repaired through the same handle, has become)
/// protected with one entry, allowing this user.
fn check_private_dir(dir: &Path) -> io::Result<()> {
    // With WRITE_DAC to repair through the same handle; an owner always has that right, so a
    // refusal means another owner (or a rule against the owner): then look without it.
    let (folder, can_repair) =
        match open_for_security(dir, READ_CONTROL | WRITE_DAC | FILE_READ_ATTRIBUTES) {
            Ok(folder) => (folder, true),
            Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => (
                open_for_security(dir, READ_CONTROL | FILE_READ_ATTRIBUTES)?,
                false,
            ),
            Err(e) => return Err(e),
        };
    let attributes: u32 = folder.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attributes & FILE_ATTRIBUTE_DIRECTORY == 0
    {
        return Err(io::Error::other("it is not a folder"));
    }
    let handle: HANDLE = folder.as_raw_handle();
    let user = UserSid::of_this_process()?;
    let security = Security::of(handle)?;
    if !security.owned_by(&user) {
        return Err(io::Error::other("it belongs to another user"));
    }
    if security.only_for(&user)? {
        return Ok(());
    }
    drop(security);
    let not_private = || io::Error::other("others may open it, and it could not be made private");
    if !can_repair || make_private(handle).is_err() {
        return Err(not_private());
    }
    if !Security::of(handle)?.only_for(&user)? {
        return Err(not_private());
    }
    Ok(())
}

/// Sets the folder open as `handle` (with `WRITE_DAC`) to the protected one-entry DACL of
/// [`PrivateDescriptor::for_folder`]. `SetSecurityInfo` on the handle, not on a name, so the
/// folder that was checked is the one changed.
fn make_private(handle: HANDLE) -> io::Result<()> {
    let descriptor = PrivateDescriptor::for_folder()?;
    let dacl: *const ACL = descriptor.dacl()?;
    // SAFETY: `handle` is live; the DACL is valid while `descriptor` lives; no owner, group
    // or SACL is changed.
    let code: u32 = unsafe {
        SetSecurityInfo(
            handle,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        )
    };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    Ok(())
}

/// Opens `path` with `access` to read (and perhaps set) its attributes and security, never
/// following a link or junction at the last component (`FILE_FLAG_OPEN_REPARSE_POINT`); a
/// folder too (`FILE_FLAG_BACKUP_SEMANTICS`).
fn open_for_security(path: &Path, access: u32) -> io::Result<std::fs::File> {
    let name: Vec<u16> = wide(path.as_os_str())?;
    // SAFETY: `name` is NUL-terminated; no security attributes and no template.
    let handle: HANDLE = unsafe {
        CreateFileW(
            name.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `handle` is a new, valid handle that nothing else owns.
    Ok(std::fs::File::from(unsafe {
        OwnedHandle::from_raw_handle(handle)
    }))
}

/// An object's owner and DACL, as `GetSecurityInfo` returned them: both point into the
/// descriptor it allocated, freed with `LocalFree` when dropped.
pub(super) struct Security {
    /// The owner's SID.
    owner: PSID,
    /// The DACL; null when the object has none (which lets everyone in).
    dacl: *mut ACL,
    /// The descriptor holding both.
    descriptor: PSECURITY_DESCRIPTOR,
}

impl Security {
    /// The owner and DACL of the object open as `handle` (a file, folder or pipe handle with
    /// `READ_CONTROL`).
    pub(super) fn of(handle: HANDLE) -> io::Result<Security> {
        let mut owner: PSID = std::ptr::null_mut();
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        // SAFETY: `handle` is valid for the call; writes three pointers, the descriptor ours
        // to free (in `drop`), the other two into it. No group or SACL asked for.
        let code: u32 = unsafe {
            GetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut descriptor,
            )
        };
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        Ok(Security {
            owner,
            dacl,
            descriptor,
        })
    }

    /// True when the owner is `user`.
    pub(super) fn owned_by(&self, user: &UserSid) -> bool {
        // SAFETY: both SIDs are valid while `self` and `user` live.
        !self.owner.is_null() && unsafe { EqualSid(self.owner, user.as_psid()) } != 0
    }

    /// True when the DACL is protected (nothing inherited) and holds exactly one entry, an
    /// allow entry for `user`.
    pub(super) fn only_for(&self, user: &UserSid) -> io::Result<bool> {
        let mut control: u16 = 0;
        let mut revision: u32 = 0;
        // SAFETY: the descriptor is valid while `self` lives; writes two integers we own.
        if unsafe { GetSecurityDescriptorControl(self.descriptor, &mut control, &mut revision) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        if control & SE_DACL_PROTECTED == 0 || self.dacl.is_null() {
            return Ok(false);
        }
        let mut size = ACL_SIZE_INFORMATION::default();
        // SAFETY: the DACL is valid while `self` lives; writes one ACL_SIZE_INFORMATION.
        let ok: BOOL = unsafe {
            GetAclInformation(
                self.dacl,
                (&raw mut size).cast::<c_void>(),
                std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
                AclSizeInformation,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if size.AceCount != 1 {
            return Ok(false);
        }
        let mut ace: *mut c_void = std::ptr::null_mut();
        // SAFETY: entry 0 exists (AceCount is 1); writes one pointer into the DACL.
        if unsafe { GetAce(self.dacl, 0, &mut ace) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every entry starts with an ACE_HEADER.
        let header: ACE_HEADER = unsafe { *ace.cast::<ACE_HEADER>() };
        if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
            return Ok(false);
        }
        let allowed: *mut ACCESS_ALLOWED_ACE = ace.cast::<ACCESS_ALLOWED_ACE>();
        // SAFETY: an allow entry is an ACCESS_ALLOWED_ACE whose SID starts at `SidStart`.
        let sid: PSID = unsafe { (&raw mut (*allowed).SidStart).cast::<c_void>() };
        // SAFETY: both SIDs are valid while `self` and `user` live.
        Ok(unsafe { EqualSid(sid, user.as_psid()) } != 0)
    }
}

impl Drop for Security {
    fn drop(&mut self) {
        // SAFETY: the descriptor was allocated by GetSecurityInfo, for LocalFree.
        unsafe { LocalFree(self.descriptor) };
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// The owner and DACL of `path`, read through a handle that does not follow a link.
    fn security_of(path: &Path) -> (std::fs::File, Security) {
        let file = open_for_security(path, READ_CONTROL | FILE_READ_ATTRIBUTES).unwrap();
        let security = Security::of(file.as_raw_handle()).unwrap();
        (file, security)
    }

    #[test]
    fn a_private_folder_has_one_entry_for_this_user_and_inherits_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("private");
        create_private_dir(&dir).unwrap();
        let user = UserSid::of_this_process().unwrap();
        let (_file, security) = security_of(&dir);
        assert!(security.owned_by(&user));
        assert!(security.only_for(&user).unwrap());
        check_private_dir(&dir).unwrap();
    }

    #[test]
    fn creating_a_private_folder_where_one_is_fails_with_already_exists() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("private");
        create_private_dir(&dir).unwrap();
        let err = create_private_dir(&dir).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn make_private_dir_creates_then_accepts_its_own_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("private");
        make_private_dir(&dir).unwrap();
        make_private_dir(&dir).unwrap();
        check_private_dir(&dir).unwrap();
    }

    #[test]
    fn an_existing_own_folder_with_a_looser_dacl_is_made_private() {
        let tmp = tempfile::tempdir().unwrap();
        // A plain folder inherits its parent's entries: not protected, more than one entry.
        let dir = tmp.path().join("plain");
        std::fs::create_dir(&dir).unwrap();
        let user = UserSid::of_this_process().unwrap();
        let (file, before) = security_of(&dir);
        assert!(!before.only_for(&user).unwrap());
        let ours = before.owned_by(&user);
        drop((before, file));
        match make_private_dir(&dir) {
            Ok(()) => {
                assert!(ours);
                let (_file, after) = security_of(&dir);
                assert!(after.owned_by(&user));
                assert!(after.only_for(&user).unwrap());
            }
            // Run elevated, the folder's owner is Administrators: refused, unchanged.
            Err(err) => {
                assert!(!ours);
                assert_eq!(err.to_string(), "it belongs to another user");
                let (_file, after) = security_of(&dir);
                assert!(!after.only_for(&user).unwrap());
            }
        }
    }

    #[test]
    fn a_file_where_the_folder_should_be_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let err = make_private_dir(&file).unwrap_err();
        assert_eq!(err.to_string(), "it is not a folder");
    }

    #[test]
    fn a_private_file_has_one_entry_for_this_user_and_is_never_reopened() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("secret");
        write_private_file(&file, b"todo").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"todo");
        let user = UserSid::of_this_process().unwrap();
        let (_handle, security) = security_of(&file);
        assert!(security.owned_by(&user));
        assert!(security.only_for(&user).unwrap());
        let err = write_private_file(&file, b"again").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&file).unwrap(), b"todo");
    }

    #[test]
    fn a_private_file_is_never_written_through_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        let link = tmp.path().join("link");
        // A file symlink needs Developer Mode or the privilege; without either, nothing to test.
        if std::os::windows::fs::symlink_file(&target, &link).is_err() {
            return;
        }
        // The link's target does not exist: CREATE_NEW alone would create it.
        let err = write_private_file(&link, b"x").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert!(!target.exists());
    }
}

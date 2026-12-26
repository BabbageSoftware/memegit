//! Windows: files and paths. Opening without following a link or junction anywhere in the
//! path, whether a file may be written, replacing and renaming with the retries antivirus
//! scanners make necessary, links, folder identity, the stat fields Git compares, canonical
//! paths without the `\\?\` prefix, comparing paths without regard to case, the names a
//! repository path may hold, and the empty hooks folder.

use std::ffi::OsString;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use windows_sys::Win32::Foundation::{ERROR_UNABLE_TO_MOVE_REPLACEMENT_2, HANDLE};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FILE_WRITE_DATA, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACEFILE_IGNORE_ACL_ERRORS,
    REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
};

use super::env::wide;
use super::rules;

/// Every share mode: opening a file never stops another program reading, writing, renaming
/// or deleting it.
const SHARE_ALL: u32 = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

/// The error of an open refused because a link, a junction or another reparse point is in
/// the path, or the file opened is not at the path asked for.
fn link_in_path() -> io::Error {
    io::Error::other("a link or junction is in the path")
}

/// [`super::super::open_no_follow`]: opens `path` for reading, refusing when any part of it
/// is a link, a junction or another reparse point.
///
/// The file is opened with `FILE_FLAG_OPEN_REPARSE_POINT` (a link as the last part is
/// opened itself, not followed) and `FILE_FLAG_BACKUP_SEMANTICS` (a folder opens too, as on
/// Unix; the caller checks the type). Refused when the opened file is a reparse point, or
/// when the path the system gives for the open handle (`GetFinalPathNameByHandleW`, which
/// resolves every link and junction on the way) is not the full path asked for, compared
/// component by component without case. The handle is held throughout, so what is compared
/// is what was opened: no race.
///
/// Fails closed where Windows differs: an 8.3 short name in the path, a `\\?\` path, a volume
/// mounted on a folder, a `subst` drive and a device name (`NUL`) are all refused, and so is
/// a last part that is any reparse point, a link or not (a OneDrive file is one).
/// Windows has no FIFOs in the file system, so the open never blocks; it never takes a
/// console either.
pub(in crate::platform) fn open_no_follow(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let meta = file.metadata()?;
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(link_in_path());
    }
    let asked = std::path::absolute(path)?;
    let opened = final_path(&file)?;
    if !rules::same_components(&asked, &opened) {
        return Err(link_in_path());
    }
    Ok(file)
}

/// The path of the open `file` as the system resolves it (`GetFinalPathNameByHandleW`, with
/// the drive letter form), without its `\\?\` prefix. Refused ([`link_in_path`]) when it has
/// no plain form (a volume without a drive letter).
fn final_path(file: &File) -> io::Result<PathBuf> {
    let handle: HANDLE = file.as_raw_handle();
    let mut buf: Vec<u16> = vec![0; 512];
    loop {
        let capacity: u32 = u32::try_from(buf.len()).map_err(io::Error::other)?;
        // SAFETY: `handle` is open while `file` lives; the call writes at most `capacity`
        // units into `buf`, which holds that many. FILE_NAME_NORMALIZED with
        // VOLUME_NAME_DOS, both 0.
        let len: u32 = unsafe {
            GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), capacity, FILE_NAME_NORMALIZED)
        };
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        let len = len as usize;
        if len < buf.len() {
            buf.truncate(len);
            break;
        }
        // Too small: `len` is the size needed, the final NUL included.
        if len > rules::MAX_PATH_UNITS + 1 {
            return Err(io::Error::other("the file's path is too long"));
        }
        buf.resize(len + 1, 0);
    }
    let plain = rules::strip_verbatim(&buf).ok_or_else(link_in_path)?;
    Ok(PathBuf::from(OsString::from_wide(&plain)))
}

/// [`super::super::writable`]: false when the file is marked read-only; otherwise whether it
/// opens for writing its data (`FILE_WRITE_DATA`, not following a link), which its access
/// control list decides. Nothing is written, and the file's times do not change. A file
/// another program holds without sharing (a sharing violation) counts as writable: the save
/// then fails with its own error.
pub(in crate::platform) fn writable(path: &Path) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    if meta.file_attributes() & FILE_ATTRIBUTE_READONLY != 0 {
        return false;
    }
    let opened = OpenOptions::new()
        .access_mode(FILE_WRITE_DATA)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    match opened {
        Ok(_) => true,
        Err(e) => e.raw_os_error() == Some(rules::ERROR_SHARING_VIOLATION_CODE),
    }
}

/// [`super::super::copy_attributes`]: nothing to do. Windows keeps a file's access control
/// list, streams and attributes in the replace itself ([`replace_keeping_attributes`]).
pub(in crate::platform) fn copy_attributes(_from: &File, _to: &File) -> io::Result<()> {
    Ok(())
}

/// [`super::super::replace_keeping_attributes`]: `ReplaceFileW`, which puts `temp` in the
/// place of the existing `target` keeping the target's access control list, alternate
/// streams, attributes and creation time (merge and ACL errors ignored, so a volume that
/// cannot keep them does not stop the save). Retried on a sharing violation or access denied
/// ([`rules::retry_transient`]), since an antivirus scanner holds a new file for a moment.
///
/// When the replace moved the target aside but could not move `temp` in
/// (`ERROR_UNABLE_TO_MOVE_REPLACEMENT_2`), no file has the target's name and the new content
/// is still at `temp`: it is then moved there ([`rename_over`]), so the caller's cleanup of
/// `temp` never leaves the target missing.
pub(in crate::platform) fn replace_keeping_attributes(
    temp: &Path,
    target: &Path,
) -> io::Result<()> {
    let target_w: Vec<u16> = wide(target.as_os_str());
    let temp_w: Vec<u16> = wide(temp.as_os_str());
    let flags: u32 = REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS;
    let replaced = rules::retry_transient(
        || {
            // SAFETY: both names are NUL-terminated and live for the call; no backup name,
            // and the two reserved pointers are null as the call requires.
            let ok: i32 = unsafe {
                ReplaceFileW(
                    target_w.as_ptr(),
                    temp_w.as_ptr(),
                    std::ptr::null::<u16>(),
                    flags,
                    std::ptr::null::<std::ffi::c_void>(),
                    std::ptr::null::<std::ffi::c_void>(),
                )
            };
            if ok != 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        },
        std::thread::sleep,
    );
    match replaced {
        Err(e) if e.raw_os_error() == Some(ERROR_UNABLE_TO_MOVE_REPLACEMENT_2 as i32) => {
            rename_over(temp, target)
        }
        result => result,
    }
}

/// [`super::super::rename_over`]: `MoveFileExW` with `MOVEFILE_REPLACE_EXISTING` (the name
/// `to` is replaced; a link there is replaced, never followed) and `MOVEFILE_WRITE_THROUGH`
/// (it returns once the move is on disk). Retried as [`replace_keeping_attributes`] is.
pub(in crate::platform) fn rename_over(from: &Path, to: &Path) -> io::Result<()> {
    let from_w: Vec<u16> = wide(from.as_os_str());
    let to_w: Vec<u16> = wide(to.as_os_str());
    let flags: u32 = MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH;
    rules::retry_transient(
        || {
            // SAFETY: both names are NUL-terminated and live for the call.
            let ok: i32 = unsafe { MoveFileExW(from_w.as_ptr(), to_w.as_ptr(), flags) };
            if ok != 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        },
        std::thread::sleep,
    )
}

/// [`super::super::set_executable`]: nothing to change, as Windows files have no execute
/// bit (Git keeps it in the index alone there); still an error, as on Unix, when `path` is
/// not a regular file (a link is not followed).
pub(in crate::platform) fn set_executable(path: &Path, _on: bool) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(())
}

/// [`super::super::make_symlink`]: a symbolic link at `at` to `target`, which must be UTF-8
/// (else `InvalidInput`), with `/` turned into `\` as Git for Windows does. A folder link
/// when the target, read from `at`'s folder, is a folder now. std makes it with
/// `CreateSymbolicLinkW` and `SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE`, which works
/// without administrator rights when Developer Mode is on. The caller makes a link only when
/// the repository's `core.symlinks` is true.
pub(in crate::platform) fn make_symlink(target: &[u8], at: &Path) -> io::Result<()> {
    let text = std::str::from_utf8(target).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the link's target is not UTF-8",
        )
    })?;
    let target = PathBuf::from(text.replace('/', "\\"));
    let seen_from = match at.parent() {
        Some(dir) => dir.join(&target),
        None => target.clone(),
    };
    if seen_from.is_dir() {
        std::os::windows::fs::symlink_dir(&target, at)
    } else {
        std::os::windows::fs::symlink_file(&target, at)
    }
}

/// [`super::super::dir_identity`]: the volume's serial number and the folder's file index
/// (`GetFileInformationByHandle`), read from a handle opened without following a link or
/// junction. `NotAFolder` for a reparse point, a file, or a path that does not open.
///
/// The file index is 64 bits; ReFS ids have 128, so two ReFS folders could share one.
pub(in crate::platform) fn dir_identity(path: &Path) -> super::super::DirIdentity {
    use super::super::DirIdentity;
    let opened = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path);
    let Ok(file) = opened else {
        return DirIdentity::NotAFolder;
    };
    let handle: HANDLE = file.as_raw_handle();
    let mut info: BY_HANDLE_FILE_INFORMATION = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `handle` is open while `file` lives; the call fills `info`, which we own.
    let ok: i32 = unsafe { GetFileInformationByHandle(handle, &mut info) };
    if ok == 0 {
        return DirIdentity::NotAFolder;
    }
    let attributes: u32 = info.dwFileAttributes;
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 || attributes & FILE_ATTRIBUTE_DIRECTORY == 0
    {
        return DirIdentity::NotAFolder;
    }
    let index: u64 = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    DirIdentity::Folder(u64::from(info.dwVolumeSerialNumber), index)
}

/// [`super::super::stat_fields`]: the size, the last write time as `mtime` and the creation
/// time as `ctime` (as Git for Windows fills `st_ctime`); Windows records no inode, owner or
/// group there, so those are `None`. A time the system does not give counts as the epoch.
pub(in crate::platform) fn stat_fields(meta: &Metadata) -> super::super::StatFields {
    let parts = |time: io::Result<SystemTime>| time.map(rules::epoch_parts).unwrap_or((0, 0));
    super::super::StatFields {
        size: meta.len(),
        mtime: parts(meta.modified()),
        ctime: parts(meta.created()),
        ino: None,
        uid: None,
        gid: None,
    }
}

/// The error of [`canonical`] for a path that has no plain form.
const LONG_FORM_ONLY: &str =
    "memegit cannot open a folder whose path Windows can reach only in its long form.";

/// [`super::super::canonical`]: `std::fs::canonicalize` (every link and junction resolved;
/// UNC shares kept as `\\server\share`), with the `\\?\` prefix taken off, so the app never
/// holds a `\\?\` path. `InvalidInput` when the plain form would name another file or is too
/// long ([`rules::plain_form`]).
pub(in crate::platform) fn canonical(path: &Path) -> io::Result<PathBuf> {
    let full = std::fs::canonicalize(path)?;
    let units: Vec<u16> = full.as_os_str().encode_wide().collect();
    match rules::plain_form(&units) {
        Some(plain) => Ok(PathBuf::from(OsString::from_wide(&plain))),
        None => Err(io::Error::new(io::ErrorKind::InvalidInput, LONG_FORM_ONLY)),
    }
}

/// [`super::super::same_path`]: component by component (`/` and `\` alike), ignoring case
/// ([`rules::same_components`]).
pub(in crate::platform) fn same_path(a: &Path, b: &Path) -> bool {
    rules::same_components(a, b)
}

/// [`super::super::path_starts_with`]: whole components, ignoring case
/// ([`rules::starts_with_components`]).
pub(in crate::platform) fn path_starts_with(path: &Path, prefix: &Path) -> bool {
    rules::starts_with_components(path, prefix)
}

/// [`super::super::name_allowed`]'s Windows rule: Git's `is_valid_win32_path` and
/// `is_ntfs_dotgit` ([`rules::win_name_allowed`]).
pub(in crate::platform) fn extra_name_rule(name: &str) -> bool {
    rules::win_name_allowed(name)
}

/// [`super::super::shell_word_path`]: the path's text with `/` for every `\`
/// (`C:/Users/…`), when it is UTF-8; the caller then refuses the characters ssh expands.
pub(in crate::platform) fn shell_word_path(path: &Path) -> Option<String> {
    path.to_str().map(rules::forward_slashes)
}

/// [`super::super::no_hooks_path`]: the folder `no-hooks` in the app's own local data folder
/// ([`super::env::app_local_dir`]), made private on first use and checked at every use
/// (W-C's `make_private_dir`: a real folder, not a link or junction, owned by this user,
/// readable by no one else). Refused when anything is inside it, rather than let Git run a
/// hook from it. Windows has no `/dev/null` folder that Git would read as empty.
pub(in crate::platform) fn no_hooks_path() -> io::Result<PathBuf> {
    let base = super::env::app_local_dir().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "LOCALAPPDATA is not set to a full path",
        )
    })?;
    std::fs::create_dir_all(&base)?;
    let dir = base.join("no-hooks");
    super::acl::make_private_dir(&dir)?;
    if std::fs::read_dir(&dir)?.next().is_some() {
        return Err(io::Error::other(format!(
            "memegit's empty hooks folder is not empty: {}",
            dir.display()
        )));
    }
    Ok(dir)
}

#[cfg(all(test, windows))]
mod tests {
    use std::path::{Path, PathBuf};

    /// A temporary folder by its canonical path (no 8.3 short names, no `\\?\`).
    fn temp() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = super::canonical(dir.path()).unwrap();
        (dir, root)
    }

    /// A junction at `link` to the folder `target`, made by `mklink /J`, which needs no
    /// administrator rights; false when it could not be made.
    fn junction(link: &Path, target: &Path) -> bool {
        std::process::Command::new("cmd")
            .arg("/C")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    #[test]
    fn a_canonical_path_has_no_long_form_prefix() {
        let (_dir, root) = temp();
        let text = root.to_str().unwrap();
        assert!(!text.starts_with(r"\\?\"), "{text}");
        assert!(root.is_absolute());
    }

    #[test]
    fn a_plain_file_opens_and_a_junction_on_the_way_is_refused() {
        let (_dir, root) = temp();
        std::fs::create_dir(root.join("real")).unwrap();
        std::fs::write(root.join("real").join("f.txt"), b"hi").unwrap();
        let file = super::open_no_follow(&root.join("real").join("f.txt")).unwrap();
        assert!(file.metadata().unwrap().is_file());
        // Another letter case and `/` name the same file.
        let mixed = PathBuf::from(root.to_str().unwrap().to_uppercase() + "/REAL/F.TXT");
        super::open_no_follow(&mixed).unwrap();
        if junction(&root.join("link"), &root.join("real")) {
            assert!(super::open_no_follow(&root.join("link").join("f.txt")).is_err());
            assert!(super::open_no_follow(&root.join("link")).is_err());
        }
    }

    #[test]
    fn a_file_link_as_the_last_part_is_refused() {
        let (_dir, root) = temp();
        std::fs::write(root.join("f.txt"), b"hi").unwrap();
        // Making a link needs Developer Mode or administrator rights; without, nothing to test.
        if std::os::windows::fs::symlink_file(root.join("f.txt"), root.join("l.txt")).is_ok() {
            assert!(super::open_no_follow(&root.join("l.txt")).is_err());
        }
    }

    #[test]
    fn paths_compare_without_case_or_separator_kind() {
        assert!(super::same_path(
            Path::new(r"C:\Users\A\repo"),
            Path::new("c:/users/a/REPO/")
        ));
        assert!(!super::same_path(Path::new(r"C:\a"), Path::new(r"D:\a")));
        assert!(super::path_starts_with(
            Path::new(r"C:\Repo\.GIT\hooks"),
            Path::new("c:/repo/.git")
        ));
        assert!(!super::path_starts_with(
            Path::new(r"C:\repo\.github"),
            Path::new(r"C:\repo\.git")
        ));
        assert!(super::same_path(
            Path::new(r"\\Server\Share\x"),
            Path::new(r"\\server\SHARE\X")
        ));
    }

    #[test]
    fn a_folder_has_one_identity_by_any_spelling_and_a_file_or_junction_has_none() {
        let (_dir, root) = temp();
        std::fs::create_dir(root.join("d")).unwrap();
        std::fs::write(root.join("f"), b"").unwrap();
        let a = super::dir_identity(&root.join("d"));
        let b = super::dir_identity(&PathBuf::from(root.to_str().unwrap().to_uppercase() + "/D"));
        assert!(
            matches!(a, super::super::super::DirIdentity::Folder(..)),
            "{a:?}"
        );
        assert_eq!(a, b);
        assert_eq!(
            super::dir_identity(&root.join("f")),
            super::super::super::DirIdentity::NotAFolder
        );
        if junction(&root.join("j"), &root.join("d")) {
            assert_eq!(
                super::dir_identity(&root.join("j")),
                super::super::super::DirIdentity::NotAFolder
            );
        }
    }

    #[test]
    fn a_read_only_file_is_not_writable() {
        let (_dir, root) = temp();
        let file = root.join("f.txt");
        std::fs::write(&file, b"x").unwrap();
        assert!(super::writable(&file));
        let plain = std::fs::metadata(&file).unwrap().permissions();
        let mut read_only = plain.clone();
        read_only.set_readonly(true);
        std::fs::set_permissions(&file, read_only).unwrap();
        assert!(!super::writable(&file));
        // Writable again, so the temporary folder can be removed.
        std::fs::set_permissions(&file, plain).unwrap();
    }

    #[test]
    fn a_replace_and_a_rename_put_the_new_content_in_place() {
        let (_dir, root) = temp();
        let target = root.join("target.txt");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(root.join("temp.txt"), b"new").unwrap();
        super::replace_keeping_attributes(&root.join("temp.txt"), &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(!root.join("temp.txt").exists());

        std::fs::write(root.join("again.txt"), b"newer").unwrap();
        super::rename_over(&root.join("again.txt"), &target).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"newer");
        assert!(!root.join("again.txt").exists());
    }

    #[test]
    fn the_execute_bit_is_a_no_op_on_a_file_and_an_error_elsewhere() {
        let (_dir, root) = temp();
        std::fs::write(root.join("f"), b"").unwrap();
        super::set_executable(&root.join("f"), true).unwrap();
        assert!(super::set_executable(&root, true).is_err());
    }

    #[test]
    fn stat_fields_have_times_and_no_inode_owner_or_group() {
        let (_dir, root) = temp();
        std::fs::write(root.join("f"), b"abc").unwrap();
        let fields = super::stat_fields(&std::fs::symlink_metadata(root.join("f")).unwrap());
        assert_eq!(fields.size, 3);
        assert!(fields.mtime.0 > 0 && fields.ctime.0 > 0);
        assert_eq!((fields.ino, fields.uid, fields.gid), (None, None, None));
    }

    #[test]
    fn names_windows_reads_as_another_are_refused() {
        for name in ["CON", "nul.txt", "a:b", "x.", "GIT~1", ".git ", "a\\b"] {
            assert!(!super::extra_name_rule(name), "{name:?}");
        }
        assert!(super::extra_name_rule("README.md"));
    }

    #[test]
    fn the_shell_word_of_a_path_uses_forward_slashes() {
        assert_eq!(
            super::shell_word_path(Path::new(r"C:\Users\a\key")).as_deref(),
            Some("C:/Users/a/key")
        );
    }
}

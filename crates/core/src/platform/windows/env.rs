//! Windows: finding Git and the programs the app names, this process's environment, the
//! terminal's shell, the system's random bytes and where the app keeps its own files.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows_sys::Win32::Foundation::{ERROR_SUCCESS, NTSTATUS, WIN32_ERROR};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_ALG_HANDLE, BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_ROUTINE_FLAGS, REG_VALUE_TYPE, RRF_RT_REG_SZ,
    RRF_SUBKEY_WOW6432KEY, RegGetValueW,
};

use super::rules;

/// The app's identifier (`tauri.conf.json`): the name of its folder under the local
/// application data folder, as Tauri names it.
const APP_IDENTIFIER: &str = "com.gitperseus.app";

/// `s` as a NUL-terminated UTF-16 string, for a system call.
pub(super) fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// The path in the environment variable `name` (a folder, or `%ComSpec%`'s file), when it
/// is set to a full path.
fn env_dir(name: &str) -> Option<PathBuf> {
    let value = std::env::var_os(name).filter(|v| !v.is_empty())?;
    let path = PathBuf::from(value);
    path.is_absolute().then_some(path)
}

/// The app's own folder under the local application data folder
/// (`%LOCALAPPDATA%\com.gitperseus.app`, where Tauri keeps the app's local data); `None` when
/// `LOCALAPPDATA` is not set to a full path. It may not exist yet.
pub(in crate::platform) fn app_local_dir() -> Option<PathBuf> {
    env_dir("LOCALAPPDATA").map(|dir| dir.join(APP_IDENTIFIER))
}

/// Every place `git.exe` may be, in search order, without duplicates (compared as Windows
/// compares paths, ignoring case): each full folder of `PATH`; Git for Windows' install
/// folders under `%ProgramFiles%`, `%ProgramW6432%` and `%ProgramFiles(x86)%`; the per-user
/// install under `%LOCALAPPDATA%\Programs`; the `InstallPath` its installer records in the
/// registry (the machine's, then the user's, then the machine's 32-bit view, where a 32-bit
/// Git for Windows records it); scoop's. A relative entry is never a
/// candidate. winget installs into `%ProgramFiles%`, which is covered.
pub(in crate::platform) fn git_candidates() -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    if let Some(path) = std::env::var_os("PATH") {
        found.extend(std::env::split_paths(&path).map(|dir| dir.join("git.exe")));
    }
    for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        found.extend(env_dir(var).map(|dir| dir.join(r"Git\cmd\git.exe")));
    }
    found.extend(env_dir("LOCALAPPDATA").map(|dir| dir.join(r"Programs\Git\cmd\git.exe")));
    let views: [(HKEY, REG_ROUTINE_FLAGS); 3] = [
        (HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ),
        (HKEY_CURRENT_USER, RRF_RT_REG_SZ),
        (HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ | RRF_SUBKEY_WOW6432KEY),
    ];
    for (root, flags) in views {
        found.extend(registry_install_path(root, flags).map(|dir| dir.join(r"cmd\git.exe")));
    }
    let scoop = env_dir("USERPROFILE").map(|dir| dir.join(r"scoop\apps\git\current\cmd\git.exe"));
    found.extend(scoop);
    let mut out: Vec<PathBuf> = Vec::new();
    for candidate in found {
        if candidate.is_absolute() && !out.iter().any(|o| rules::same_components(o, &candidate)) {
            out.push(candidate);
        }
    }
    out
}

/// The `InstallPath` value of `SOFTWARE\GitForWindows` under `root` (the key Git for
/// Windows' installer writes), read with `flags` (`RRF_RT_REG_SZ`, and the registry view),
/// when it is a full path; `None` when the key or the value is missing or not text.
fn registry_install_path(root: HKEY, flags: REG_ROUTINE_FLAGS) -> Option<PathBuf> {
    let subkey: Vec<u16> = wide(OsStr::new(r"SOFTWARE\GitForWindows"));
    let value: Vec<u16> = wide(OsStr::new("InstallPath"));
    let mut size: u32 = 0;
    // SAFETY: both names are NUL-terminated and live for the call; with no buffer the call
    // only writes the size, in bytes, into `size`.
    let status: WIN32_ERROR = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            flags,
            std::ptr::null_mut::<REG_VALUE_TYPE>(),
            std::ptr::null_mut::<std::ffi::c_void>(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || size == 0 {
        return None;
    }
    let mut buf: Vec<u16> = vec![0; (size as usize).div_ceil(2)];
    let mut bytes: u32 = u32::try_from(buf.len() * 2).ok()?;
    // SAFETY: `buf` holds `bytes` bytes and lives for the call, which writes at most that
    // many and stores the count written in `bytes`.
    let status: WIN32_ERROR = unsafe {
        RegGetValueW(
            root,
            subkey.as_ptr(),
            value.as_ptr(),
            flags,
            std::ptr::null_mut::<REG_VALUE_TYPE>(),
            buf.as_mut_ptr().cast::<std::ffi::c_void>(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let units = (bytes as usize / 2).min(buf.len());
    let text = &buf[..units];
    let end = text.iter().position(|u| *u == 0).unwrap_or(units);
    let path = PathBuf::from(OsString::from_wide(&text[..end]));
    path.is_absolute().then_some(path)
}

/// A program the app may run directly: a regular file (a link is followed) whose extension is
/// `.exe`, in any letter case. Only `.exe` is ever run directly: a `.bat` or `.cmd` runs
/// through `cmd.exe`, which parses its arguments again, and Git must run with an argument
/// vector.
pub(in crate::platform) fn is_executable(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && path.metadata().is_ok_and(|meta| meta.is_file())
}

/// [`super::super::program_in`]: the file Windows would run for `name` in `dir`, trying each
/// `PATHEXT` extension when `name` has none, then `name` itself ([`rules::program_names`]).
/// Only says that it exists: Git, not GitPerseus, runs it.
pub(in crate::platform) fn program_in(dir: &Path, name: &str) -> Option<PathBuf> {
    let pathext: Option<String> = std::env::var("PATHEXT").ok();
    rules::program_names(name, pathext.as_deref())
        .into_iter()
        .map(|file| dir.join(file))
        .find(|path| path.is_file())
}

/// [`super::super::process_env`]: every variable whose name and value are UTF-8 (the others
/// are left out, as on Unix), with each name in upper case (`PATH`, never `Path`), so the
/// core's lookups and filters by name hold although Windows ignores case in names. When two
/// names differ only in case (`Path` and `PATH`, possible in a block a parent built), the
/// first in the block wins, every time.
pub(in crate::platform) fn process_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = HashMap::new();
    for (k, v) in std::env::vars_os() {
        let (Ok(name), Ok(value)) = (k.into_string(), v.into_string()) else {
            continue;
        };
        env.entry(name.to_ascii_uppercase()).or_insert(value);
    }
    env
}

/// The first full folder of `PATH` that holds the file `name`, joined with it.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
}

/// [`super::super::terminal_shell`]: PowerShell 7 (`pwsh.exe` on `PATH`, else in
/// `%ProgramFiles%\PowerShell\7`) with `-NoLogo`; else Windows PowerShell with `-NoLogo`;
/// else `%ComSpec%` (`cmd.exe`) with no arguments. Git Bash is not offered.
pub(in crate::platform) fn terminal_shell() -> super::super::ShellCommand {
    let no_logo = || vec![OsString::from("-NoLogo")];
    let pwsh = on_path("pwsh.exe").or_else(|| {
        env_dir("ProgramFiles")
            .map(|dir| dir.join(r"PowerShell\7\pwsh.exe"))
            .filter(|file| file.is_file())
    });
    if let Some(program) = pwsh {
        return super::super::ShellCommand {
            program,
            args: no_logo(),
        };
    }
    let system_root = env_dir("SystemRoot");
    let powershell = system_root
        .as_ref()
        .map(|dir| dir.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .filter(|file| file.is_file());
    if let Some(program) = powershell {
        return super::super::ShellCommand {
            program,
            args: no_logo(),
        };
    }
    let program = env_dir("ComSpec")
        .or_else(|| system_root.map(|dir| dir.join(r"System32\cmd.exe")))
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"));
    super::super::ShellCommand {
        program,
        args: Vec::new(),
    }
}

/// The askpass helper's file name, beside the app's own program.
const HELPER_FILE: &str = "perseus-askpass.exe";

/// [`super::super::no_answer_program`], found once: a program that prints nothing and exits
/// non-zero, so no prompt can be answered.
///
/// 1. The askpass helper beside the app's program: a child that must get no answer is given
///    no `PERSEUS_ASKPASS_SOCK` (the runner removes an inherited one and adds it only with a
///    token), and the helper, missing it, prints nothing and exits 1.
/// 2. Else Git for Windows' own `usr\bin\false.exe`, beside the first Git found.
/// 3. Else a program that does not exist, inside the app's empty hooks folder (kept empty by
///    [`super::fs::no_hooks_path`]), or `NUL`, a name no file can have: the prompt fails to
///    start, and Git then fails without asking (`GIT_TERMINAL_PROMPT=0`, and the app's
///    children have no console).
pub(in crate::platform) fn no_answer_program() -> PathBuf {
    static FOUND: OnceLock<PathBuf> = OnceLock::new();
    FOUND.get_or_init(find_no_answer_program).clone()
}

/// The search of [`no_answer_program`].
fn find_no_answer_program() -> PathBuf {
    let helper = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(HELPER_FILE)))
        .filter(|file| file.is_file());
    if let Some(helper) = helper {
        return helper;
    }
    for git in git_candidates().iter().filter(|git| is_executable(git)) {
        // `<root>\cmd\git.exe`, `<root>\bin\git.exe` or `<root>\mingw64\bin\git.exe`.
        for root in git.ancestors().skip(1).take(3) {
            let file = root.join(r"usr\bin\false.exe");
            if file.is_file() {
                return file;
            }
        }
    }
    app_local_dir()
        .map(|dir| dir.join(r"no-hooks\no-answer.exe"))
        .unwrap_or_else(|| PathBuf::from("NUL"))
}

/// The program that copies a file, as Git for Windows' `sh` sees it (its `/bin` is its own
/// `usr\bin`).
pub(in crate::platform) const COPY_PROGRAM: &str = "/bin/cp";
/// The program that prints a file, as Git for Windows' `sh` sees it.
pub(in crate::platform) const CAT_PROGRAM: &str = "/bin/cat";
/// The program that picks a line out of a file, as Git for Windows' `sh` sees it.
pub(in crate::platform) const SED_PROGRAM: &str = "/usr/bin/sed";

/// The most bytes asked of the generator in one call.
const RANDOM_CHUNK: usize = 1 << 20;

/// Fills `buf` from the system's preferred secure random generator (`BCryptGenRandom` with
/// `BCRYPT_USE_SYSTEM_PREFERRED_RNG`).
pub(in crate::platform) fn random_bytes(buf: &mut [u8]) -> io::Result<()> {
    for chunk in buf.chunks_mut(RANDOM_CHUNK) {
        let len: u32 = u32::try_from(chunk.len()).map_err(io::Error::other)?;
        // The system-preferred flag takes no algorithm handle.
        let no_algorithm: BCRYPT_ALG_HANDLE = std::ptr::null_mut();
        // SAFETY: writes exactly `len` bytes into `chunk`, which holds that many.
        let status: NTSTATUS = unsafe {
            BCryptGenRandom(
                no_algorithm,
                chunk.as_mut_ptr(),
                len,
                BCRYPT_USE_SYSTEM_PREFERRED_RNG,
            )
        };
        if status < 0 {
            return Err(io::Error::other(format!(
                "BCryptGenRandom failed with status {status:#010x}"
            )));
        }
    }
    Ok(())
}

/// [`super::super::key_parent`]: the local data folder, which does not roam to other
/// machines with the person's profile (a private key must stay on this one).
pub(in crate::platform) fn key_parent(_config: &Path, local_data: &Path) -> PathBuf {
    local_data.to_path_buf()
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn variable_names_are_upper_case() {
        let env = super::process_env();
        assert!(env.contains_key("PATH"));
        assert!(env.keys().all(|k| *k == k.to_ascii_uppercase()));
    }

    #[test]
    fn only_an_exe_file_is_executable() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["tool.exe", "tool.EXE", "tool.bat", "tool.cmd", "tool"] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        assert!(super::is_executable(&dir.path().join("tool.exe")));
        assert!(super::is_executable(&dir.path().join("tool.EXE")));
        assert!(!super::is_executable(&dir.path().join("tool.bat")));
        assert!(!super::is_executable(&dir.path().join("tool.cmd")));
        assert!(!super::is_executable(&dir.path().join("tool")));
        std::fs::create_dir(dir.path().join("folder.exe")).unwrap();
        assert!(!super::is_executable(&dir.path().join("folder.exe")));
    }

    #[test]
    fn a_program_is_found_with_an_extension_of_pathext() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("meld.cmd"), b"").unwrap();
        let found = super::program_in(dir.path(), "meld").unwrap();
        assert!(
            found
                .to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("meld.cmd")
        );
        assert_eq!(super::program_in(dir.path(), "absent"), None);
    }

    #[test]
    fn git_candidates_are_full_paths_without_duplicates() {
        let found = super::git_candidates();
        assert!(found.iter().all(|p| p.is_absolute()));
        for (i, a) in found.iter().enumerate() {
            assert!(
                !found[i + 1..]
                    .iter()
                    .any(|b| super::rules::same_components(a, b))
            );
        }
    }

    #[test]
    fn the_terminal_shell_is_a_file_that_exists() {
        assert!(super::terminal_shell().program.is_file());
    }

    #[test]
    fn random_bytes_fill_the_buffer() {
        let mut a = [0u8; 64];
        let mut b = [0u8; 64];
        super::random_bytes(&mut a).unwrap();
        super::random_bytes(&mut b).unwrap();
        assert_ne!(a, b);
        super::random_bytes(&mut []).unwrap();
    }

    #[test]
    fn the_key_folder_is_the_local_data_folder() {
        let config = std::path::Path::new(r"C:\Users\a\AppData\Roaming\com.gitperseus.app");
        let local = std::path::Path::new(r"C:\Users\a\AppData\Local\com.gitperseus.app");
        assert_eq!(super::key_parent(config, local), local);
    }
}

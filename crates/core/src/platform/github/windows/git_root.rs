//! Where Git for Windows keeps its own `ssh-keygen`, worked out from the text of the located
//! `git.exe` path alone. Plain text work, with `\` and `/` both taken as separators, and no
//! dependency on Windows, so this file also compiles and runs its tests on any system
//! (`rustc --edition 2024 --test` on this file by path).

/// The folder names that may hold `bin\git.exe` one level below Git's root, compared
/// ignoring ASCII case.
const MINGW_FOLDERS: [&str; 3] = ["mingw64", "mingw32", "clangarm64"];

/// `path` cut at its last separator (`\` or `/`): the part before it and the name after
/// it. `None` when `path` has no separator.
fn split_last(path: &str) -> Option<(&str, &str)> {
    let at: usize = path.rfind(['\\', '/'])?;
    Some((&path[..at], &path[at + 1..]))
}

/// Whether `part` is a drive's name: an ASCII letter and `:`.
fn is_drive(part: &str) -> bool {
    let bytes: &[u8] = part.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Whether `root` is an absolute folder that is neither a drive's root nor a share's root,
/// with no `.` or `..` part: `C:\Git`, `\\server\share\Git`, `\\?\C:\Git` or
/// `\\?\UNC\server\share\Git`, but not `C:`, `C:\`, `C:Git`, `\Git`, `\\server\share`,
/// `\\?\UNC\server\share` or a relative path. Another account may create folders at a drive's
/// root, so a root there is never trusted.
fn is_named_folder(root: &str) -> bool {
    let parts: Vec<&str> = root.split(['\\', '/']).filter(|p| !p.is_empty()).collect();
    if parts.iter().any(|p| *p == "." || *p == "..") {
        return false;
    }
    let bytes: &[u8] = root.as_bytes();
    let unc: bool = bytes.len() >= 2 && matches!(bytes[0], b'\\' | b'/') && bytes[0] == bytes[1];
    if unc {
        if parts.first() == Some(&"?") {
            // `\\?\UNC\server\share\folder` or `\\?\C:\folder`: the prefix, then at least
            // one folder.
            return match parts.get(1) {
                Some(p) if p.eq_ignore_ascii_case("UNC") => parts.len() >= 5,
                Some(p) if is_drive(p) => parts.len() >= 3,
                _ => false,
            };
        }
        // Server, share, then at least one folder.
        return parts.len() >= 3;
    }
    let drive: bool = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    // The drive, then at least one folder.
    drive && parts.len() >= 2
}

/// Git for Windows' `ssh-keygen` for the Git at `git`: `<root>\usr\bin\ssh-keygen.exe`, where
/// `git` is `<root>\cmd\git.exe`, `<root>\bin\git.exe` or `<root>\<mingw>\bin\git.exe`
/// (`<mingw>` one of [`MINGW_FOLDERS`]); names compared ignoring ASCII case. Exactly one root
/// is derived, never a folder above it. `None` for any other layout (a shim folder, a bare
/// name), or when the root is not a named folder ([`is_named_folder`]).
pub(crate) fn ssh_keygen_beside_git(git: &str) -> Option<String> {
    let (dir, file) = split_last(git)?;
    if !file.eq_ignore_ascii_case("git.exe") {
        return None;
    }
    let (up, folder) = split_last(dir)?;
    let root: &str = if folder.eq_ignore_ascii_case("cmd") {
        up
    } else if folder.eq_ignore_ascii_case("bin") {
        match split_last(up) {
            Some((above, name)) if MINGW_FOLDERS.iter().any(|m| name.eq_ignore_ascii_case(m)) => {
                above
            }
            _ => up,
        }
    } else {
        return None;
    };
    if !is_named_folder(root) {
        return None;
    }
    Some(format!("{root}\\usr\\bin\\ssh-keygen.exe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each install layout gives exactly its own root's `usr\bin`, ignoring case; nothing
    /// above Git's root is ever offered; other layouts and unsafe roots give nothing.
    #[test]
    fn git_root_is_derived_from_the_layout_alone() {
        let table: [(&str, Option<&str>); 24] = [
            (
                r"C:\Program Files\Git\cmd\git.exe",
                Some(r"C:\Program Files\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"C:\Program Files\Git\bin\git.exe",
                Some(r"C:\Program Files\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"C:\Program Files\Git\mingw64\bin\git.exe",
                Some(r"C:\Program Files\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"C:\Git\mingw32\bin\git.exe",
                Some(r"C:\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"C:\Git\clangarm64\bin\git.exe",
                Some(r"C:\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"c:\GIT\CMD\GIT.EXE",
                Some(r"c:\GIT\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"C:\Git\MinGW64\Bin\git.exe",
                Some(r"C:\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                "C:/Users/me/AppData/Local/Programs/Git/cmd/git.exe",
                Some(r"C:/Users/me/AppData/Local/Programs/Git\usr\bin\ssh-keygen.exe"),
            ),
            // Git directly under a drive's root: never `C:\usr\...`.
            (
                r"C:\Git\cmd\git.exe",
                Some(r"C:\Git\usr\bin\ssh-keygen.exe"),
            ),
            (r"C:\cmd\git.exe", None),
            (r"C:\bin\git.exe", None),
            (r"C:\mingw64\bin\git.exe", None),
            (r"C:\git.exe", None),
            ("git.exe", None),
            (r"cmd\git.exe", None),
            (
                r"\\server\share\Git\cmd\git.exe",
                Some(r"\\server\share\Git\usr\bin\ssh-keygen.exe"),
            ),
            (r"\\server\share\cmd\git.exe", None),
            (r"C:\Users\me\scoop\shims\git.exe", None),
            (r"\\?\UNC\server\share\cmd\git.exe", None),
            (
                r"\\?\UNC\server\share\Git\cmd\git.exe",
                Some(r"\\?\UNC\server\share\Git\usr\bin\ssh-keygen.exe"),
            ),
            (
                r"\\?\C:\Git\cmd\git.exe",
                Some(r"\\?\C:\Git\usr\bin\ssh-keygen.exe"),
            ),
            (r"\\?\C:\cmd\git.exe", None),
            (r"C:Git\cmd\git.exe", None),
            (r"\Git\cmd\git.exe", None),
        ];
        for (git, want) in table {
            assert_eq!(ssh_keygen_beside_git(git).as_deref(), want, "{git}");
        }
    }

    /// Paths with `..`, another program's name, or an empty part are refused.
    #[test]
    fn odd_paths_give_nothing() {
        for git in [
            r"C:\Git\..\cmd\git.exe",
            r"C:\a\..\Git\cmd\git.exe",
            r"C:\Git\cmd\git.com",
            r"C:\Git\cmd\ssh-keygen.exe",
            r"C:\Git\cmd\\git.exe",
            r"C:\Git\cmd\",
            "",
        ] {
            assert_eq!(ssh_keygen_beside_git(git), None, "{git}");
        }
        // The one derived root is never a folder above it.
        let got = ssh_keygen_beside_git(r"C:\Git\cmd\git.exe").unwrap();
        assert!(!got.starts_with(r"C:\usr"), "{got}");
    }
}

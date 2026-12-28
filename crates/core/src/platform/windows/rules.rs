//! Windows' path and name rules that are plain text work: which names a repository path may
//! hold, comparing paths without regard to letter case, taking the `\\?\` prefix off, the
//! times Git's stat check reads, which errors a file replace retries and the names a program
//! may have. Nothing here calls the system, so the same code is compiled into the tests on
//! every system (`platform/mod.rs` includes this file under `cfg(all(test, not(windows)))`)
//! and its tables run on macOS too. `fs.rs` and `env.rs` call these functions on Windows.
//!
//! Off Windows only the tests reach these functions.
#![cfg_attr(not(windows), allow(dead_code))]

use std::ffi::OsStr;
use std::io;
use std::path::{Component, Path, Prefix};
use std::time::{Duration, SystemTime};

/// Whether `name` may be one component of a repository path on Windows, beyond the common
/// rule (`platform::name_allowed`): Git's `is_valid_win32_path` and `is_ntfs_dotgit`, made
/// stricter where Windows itself is. Refused: an empty name; `\`, `/`, `:` (a drive or an
/// NTFS stream), `<`, `>`, `"`, `|`, `?`, `*` or a control character anywhere; a final `.`
/// or space (Windows drops them, so the name would reach another file); a reserved device
/// name, with or without an extension ([`is_reserved_device_name`]); and every name NTFS
/// reads as `.git` ([`is_ntfs_dotgit`]).
pub(super) fn win_name_allowed(name: &str) -> bool {
    if name.is_empty() || name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    let bad_char = |c: char| {
        matches!(c, '\\' | '/' | ':' | '<' | '>' | '"' | '|' | '?' | '*') || (c as u32) < 0x20
    };
    !name.chars().any(bad_char) && !is_reserved_device_name(name) && !is_ntfs_dotgit(name)
}

/// Whether Windows reads `name` as a device: `CON`, `PRN`, `AUX`, `NUL`, `CONIN$`,
/// `CONOUT$`, `COM` or `LPT` with one digit `0`-`9` or a superscript `¹`, `²`, `³`, in any
/// letter case, alone or followed by spaces and then an extension or a stream (`NUL.txt`,
/// `con .c`, `AUX:x`). Git refuses `COM1`-`COM9` and `LPT1`-`LPT9`; `0` and the superscripts
/// are refused too, as Windows reserves them.
pub(super) fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split(['.', ':']).next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ').to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let Some(rest) = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
    else {
        return false;
    };
    let mut chars = rest.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'),
        _ => false,
    }
}

/// Whether NTFS reads `name` as `.git`: `.git` or its short name `git~<digits>` (Git checks
/// `git~1`; any number is refused here, since another entry may have taken `~1`), in any
/// letter case, followed by nothing but dots and spaces (which Windows drops), or then by
/// `:` (an NTFS stream such as `.git::$INDEX_ALLOCATION`).
pub(super) fn is_ntfs_dotgit(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix(".git") {
        rest
    } else if let Some(rest) = lower.strip_prefix("git~") {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return false;
        }
        &rest[digits..]
    } else {
        return false;
    };
    for c in rest.chars() {
        match c {
            ':' => return true,
            '.' | ' ' => {}
            _ => return false,
        }
    }
    true
}

/// `c` in upper case when Unicode maps it to exactly one character, else `c` itself: a
/// one-to-one fold, as Windows compares names one UTF-16 unit at a time (`ß` is not `SS`).
fn fold(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

/// Whether two names are the same on Windows, letter case aside ([`fold`], character by
/// character). A name that is not valid Unicode (an unpaired surrogate) matches only itself,
/// byte for byte.
pub(super) fn names_equal(a: &OsStr, b: &OsStr) -> bool {
    match (a.to_str(), b.to_str()) {
        (Some(a), Some(b)) => a.chars().map(fold).eq(b.chars().map(fold)),
        _ => a == b,
    }
}

/// Whether two path prefixes name the same drive or share, letter case aside. A `\\?\` form
/// never equals a plain one: the verbatim form keeps names Windows would change (a final dot,
/// a device name), so the two may name different files. [`super::canonical`] never returns
/// a `\\?\` path, so two canonical paths compare as plain ones.
pub(super) fn prefixes_equal(a: Prefix<'_>, b: Prefix<'_>) -> bool {
    match (a, b) {
        (Prefix::Disk(x), Prefix::Disk(y)) | (Prefix::VerbatimDisk(x), Prefix::VerbatimDisk(y)) => {
            x.eq_ignore_ascii_case(&y)
        }
        (Prefix::UNC(s1, h1), Prefix::UNC(s2, h2))
        | (Prefix::VerbatimUNC(s1, h1), Prefix::VerbatimUNC(s2, h2)) => {
            names_equal(s1, s2) && names_equal(h1, h2)
        }
        (Prefix::Verbatim(x), Prefix::Verbatim(y)) | (Prefix::DeviceNS(x), Prefix::DeviceNS(y)) => {
            names_equal(x, y)
        }
        _ => false,
    }
}

/// Whether two components of a path are the same, letter case aside.
fn components_equal(a: Component<'_>, b: Component<'_>) -> bool {
    match (a, b) {
        (Component::Prefix(x), Component::Prefix(y)) => prefixes_equal(x.kind(), y.kind()),
        (Component::RootDir, Component::RootDir)
        | (Component::CurDir, Component::CurDir)
        | (Component::ParentDir, Component::ParentDir) => true,
        (Component::Normal(x), Component::Normal(y)) => names_equal(x, y),
        _ => false,
    }
}

/// Whether `a` and `b` are the same path, component by component ([`Path::components`]:
/// `/` and `\` alike on Windows), letter case aside.
pub(super) fn same_components(a: &Path, b: &Path) -> bool {
    let mut a = a.components();
    let mut b = b.components();
    loop {
        match (a.next(), b.next()) {
            (None, None) => return true,
            (Some(x), Some(y)) if components_equal(x, y) => {}
            _ => return false,
        }
    }
}

/// Whether `path` starts with every component of `prefix`, letter case aside (whole
/// components only, as [`Path::starts_with`]).
pub(super) fn starts_with_components(path: &Path, prefix: &Path) -> bool {
    let mut path = path.components();
    prefix
        .components()
        .all(|want| path.next().is_some_and(|have| components_equal(have, want)))
}

/// The UTF-16 unit of an ASCII character.
const fn unit(c: char) -> u16 {
    c as u16
}

/// `\\?\`, the verbatim prefix.
const VERBATIM: [u16; 4] = [unit('\\'), unit('\\'), unit('?'), unit('\\')];

/// The longest path Windows accepts in any form, in UTF-16 units.
pub(super) const MAX_PATH_UNITS: usize = 32_767;

/// `wide` (a path in UTF-16) without its `\\?\` prefix: `\\?\C:\x` is `C:\x` and
/// `\\?\UNC\srv\share\x` is `\\srv\share\x`; a path without the prefix is returned as it is.
/// `None` for a verbatim path with no plain form (`\\?\Volume{…}\x`, `\\?\GLOBALROOT\…`, a
/// bare `\\?\C:`).
pub(super) fn strip_verbatim(wide: &[u16]) -> Option<Vec<u16>> {
    let Some(rest) = wide.strip_prefix(&VERBATIM[..]) else {
        return Some(wide.to_vec());
    };
    let is = |u: u16, c: char| u == unit(c) || u == unit(c.to_ascii_lowercase());
    if rest.len() >= 4 && is(rest[0], 'U') && is(rest[1], 'N') && is(rest[2], 'C') {
        if rest[3] != unit('\\') {
            return None;
        }
        let mut out = vec![unit('\\'), unit('\\')];
        out.extend_from_slice(&rest[4..]);
        return Some(out);
    }
    let letter =
        |u: u16| (unit('A')..=unit('Z')).contains(&u) || (unit('a')..=unit('z')).contains(&u);
    if rest.len() >= 3 && letter(rest[0]) && rest[1] == unit(':') && rest[2] == unit('\\') {
        return Some(rest.to_vec());
    }
    None
}

/// `wide` in the plain form the app holds ([`strip_verbatim`]), only when that form names the
/// same file: no component is `.` or `..`, ends with a dot or a space, or is a reserved
/// device name (Windows would change each of them when it reads a plain path), and the whole
/// is shorter than [`MAX_PATH_UNITS`]. `None` otherwise: the path can be reached only in its
/// long form.
pub(super) fn plain_form(wide: &[u16]) -> Option<Vec<u16>> {
    let plain = strip_verbatim(wide)?;
    if plain.len() >= MAX_PATH_UNITS {
        return None;
    }
    // Past `\\` (a share) or `C:` (a drive): both are two units.
    let body = plain.get(2..).unwrap_or_default();
    let changed = |part: &[u16]| {
        let name = String::from_utf16_lossy(part);
        name == "."
            || name == ".."
            || name.ends_with('.')
            || name.ends_with(' ')
            || is_reserved_device_name(&name)
    };
    let mut parts = body.split(|u| *u == unit('\\')).filter(|p| !p.is_empty());
    if parts.any(changed) {
        return None;
    }
    Some(plain)
}

/// `time` as seconds and nanoseconds since the Unix epoch, the nanoseconds always in
/// `0..1_000_000_000` (a time before the epoch has negative seconds), saturating at the
/// ends of `i64`.
pub(super) fn epoch_parts(time: SystemTime) -> (i64, i64) {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => (
            i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
            i64::from(after.subsec_nanos()),
        ),
        Err(before) => {
            let before = before.duration();
            let secs = i64::try_from(before.as_secs()).unwrap_or(i64::MAX);
            match before.subsec_nanos() {
                0 => (secs.saturating_neg(), 0),
                nanos => (
                    secs.saturating_neg().saturating_sub(1),
                    1_000_000_000 - i64::from(nanos),
                ),
            }
        }
    }
}

/// `ERROR_ACCESS_DENIED`, as `windows-sys` defines it (`Win32::Foundation`): a file another
/// program (often an antivirus scanner) holds open without sharing delete, or a read-only one.
pub(super) const ERROR_ACCESS_DENIED_CODE: i32 = 5;
/// `ERROR_SHARING_VIOLATION`, as `windows-sys` defines it (`Win32::Foundation`).
pub(super) const ERROR_SHARING_VIOLATION_CODE: i32 = 32;
/// `ERROR_UNABLE_TO_REMOVE_REPLACED`, as `windows-sys` defines it (`Win32::Foundation`):
/// `ReplaceFileW` changed nothing, as the target is held without delete sharing.
pub(super) const ERROR_UNABLE_TO_REMOVE_REPLACED_CODE: i32 = 1175;

/// How long to wait before each retry of a file replace that failed for a moment, in
/// milliseconds: five retries, 620 ms in all, as Git for Windows retries.
pub(super) const RETRY_WAITS_MS: [u64; 5] = [20, 40, 80, 160, 320];

/// Runs `call`, and again after each wait of [`RETRY_WAITS_MS`] (through `sleep`) while it
/// fails with a sharing violation, access denied or `ERROR_UNABLE_TO_REMOVE_REPLACED` (each
/// leaves both files as they were); the last error when every try failed. Any other result is
/// returned at once.
pub(super) fn retry_transient(
    mut call: impl FnMut() -> io::Result<()>,
    mut sleep: impl FnMut(Duration),
) -> io::Result<()> {
    let mut waits = RETRY_WAITS_MS.iter();
    loop {
        match call() {
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(
                        ERROR_ACCESS_DENIED_CODE
                            | ERROR_SHARING_VIOLATION_CODE
                            | ERROR_UNABLE_TO_REMOVE_REPLACED_CODE
                    )
                ) =>
            {
                match waits.next() {
                    Some(ms) => sleep(Duration::from_millis(*ms)),
                    None => return Err(e),
                }
            }
            result => return result,
        }
    }
}

/// The extensions a program name is tried with when `PATHEXT` is not set.
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";

/// The file names Windows would run for the command `name`, in order: `name` alone when it
/// has an extension; else `name` with each extension of `pathext` (the `PATHEXT` variable,
/// [`DEFAULT_PATHEXT`] when unset; entries that do not start with `.` are skipped), then
/// `name` itself.
pub(super) fn program_names(name: &str, pathext: Option<&str>) -> Vec<String> {
    if Path::new(name).extension().is_some() {
        return vec![name.to_string()];
    }
    let mut names: Vec<String> = pathext
        .unwrap_or(DEFAULT_PATHEXT)
        .split(';')
        .map(str::trim)
        .filter(|ext| ext.len() > 1 && ext.starts_with('.'))
        .map(|ext| format!("{name}{ext}"))
        .collect();
    names.push(name.to_string());
    names
}

/// `text` with every `\` turned into `/`: a Windows path as one word of the shell line Git
/// runs (both ssh builds read `C:/Users/…`; a backslash would be an escape to that shell).
pub(super) fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

/// `IsReparseTagNameSurrogate` (winnt.h): bit 29 of a reparse tag, set on every tag that
/// stands for another named file or folder (symbolic links, junctions and mount points, WSL
/// and container links).
const NAME_SURROGATE: u32 = 0x2000_0000;

/// Reparse tags without the name-surrogate bit that are still refused, with their values as
/// `windows-sys` 0.61.2 defines them: `IO_REPARSE_TAG_APPEXECLINK` (an app execution alias,
/// which stands for another program and does not open as a file), `IO_REPARSE_TAG_AF_UNIX`
/// (a socket) and WSL's `IO_REPARSE_TAG_LX_FIFO`, `_LX_CHR` and `_LX_BLK` (a FIFO and two
/// devices: none is file content, and a FIFO could block a read).
const REFUSED_TAGS: [u32; 5] = [
    0x8000_001B,
    0x8000_0023,
    0x8000_0024,
    0x8000_0025,
    0x8000_0026,
];

/// Whether a reparse point with tag `tag` is refused where a link must not be followed: a
/// tag that names another file or folder ([`NAME_SURROGATE`]) or one of [`REFUSED_TAGS`].
/// Every other tag keeps the file's own name and content (a OneDrive or other cloud file,
/// deduplication, WOF compression), and is read like a plain file, as Rust's `is_symlink`
/// and Git for Windows' `lstat` read it.
pub(super) fn reparse_tag_refused(tag: u32) -> bool {
    tag & NAME_SURROGATE != 0 || REFUSED_TAGS.contains(&tag)
}

/// `full` (a full path in UTF-16, as `std::path::absolute` gives it: normalised, `\`
/// separators) in the form a file call accepts at any length, with no NUL: a drive path
/// `C:\…` as `\\?\C:\…`, a share `\\server\share\…` as `\\?\UNC\server\share\…`; a path
/// already in a `\\?\` or `\\.\` form, or any other, as it is. The system does not
/// normalise a `\\?\` path, which is why `full` must be normalised first.
pub(super) fn long_form(full: &[u16]) -> Vec<u16> {
    let starts = |text: &str| full.starts_with(&text.encode_utf16().collect::<Vec<u16>>());
    let letter =
        |u: u16| (unit('A')..=unit('Z')).contains(&u) || (unit('a')..=unit('z')).contains(&u);
    let mut out: Vec<u16> = Vec::with_capacity(full.len() + 8);
    if starts(r"\\?\") || starts(r"\\.\") {
        out.extend_from_slice(full);
    } else if full.len() >= 3 && letter(full[0]) && full[1] == unit(':') && full[2] == unit('\\') {
        out.extend(r"\\?\".encode_utf16());
        out.extend_from_slice(full);
    } else if starts(r"\\") {
        out.extend(r"\\?\UNC\".encode_utf16());
        out.extend_from_slice(&full[2..]);
    } else {
        out.extend_from_slice(full);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::path::{Path, Prefix};
    use std::time::{Duration, SystemTime};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn names_windows_cannot_hold_or_reads_as_another_are_refused() {
        let refused = [
            "",
            "a\\b",
            "..\\x",
            "a/b",
            "a:b",
            "C:",
            "file.txt:stream",
            "a<b",
            "a>b",
            "a\"b",
            "a|b",
            "a?b",
            "a*b",
            "tab\there",
            "nul\0byte",
            "\u{1f}",
            "trailing.",
            "trailing ",
            "x. ",
            ".",
            "..",
            "...",
            "CON",
            "con",
            "Con.txt",
            "con .txt",
            "CON  ",
            "NUL.tar.gz",
            "aux",
            "PRN.c",
            "CONIN$",
            "conout$.log",
            "COM1",
            "com9.txt",
            "COM0",
            "LPT1",
            "lpt5.doc",
            "COM¹",
            "LPT³.txt",
            ".git",
            ".GIT",
            ".git.",
            ".git ",
            ".git. .",
            ".git::$INDEX_ALLOCATION",
            "GIT~1",
            "git~1",
            "git~2",
            "Git~10",
            "git~1.",
        ];
        for name in refused {
            assert!(!super::win_name_allowed(name), "{name:?} was allowed");
        }
    }

    #[test]
    fn ordinary_names_and_near_misses_are_allowed() {
        let allowed = [
            "a",
            "README.md",
            ".gitignore",
            ".gitattributes",
            ".github",
            ".git-blame-ignore-revs",
            ".gitx",
            "git",
            "git~",
            "git~a",
            "git~1x",
            "agit~1",
            "CONSOLE",
            "console.log",
            "CONx",
            "con x.txt",
            "nul_device",
            "auxiliary",
            "COM",
            "COM10",
            "COMA",
            "LPT",
            "LPT12.txt",
            "PRNT",
            " leading space",
            ".hidden",
            "a.b.c",
            "üñî.txt",
            "日本語",
            "emoji 😀",
            "x$y",
        ];
        for name in allowed {
            assert!(super::win_name_allowed(name), "{name:?} was refused");
        }
    }

    #[test]
    fn device_names_are_found_with_spaces_extensions_and_streams() {
        let cases = [
            ("CON", true),
            ("con.", true),
            ("Con :x", true),
            ("NUL ", true),
            ("nul  .x", true),
            ("COM²", true),
            ("COM²x", false),
            ("COM12", false),
            ("CONO", false),
            ("CONOUT", false),
            ("CONOUT$", true),
            ("conin$.x", true),
            (" CON", false),
        ];
        for (name, reserved) in cases {
            assert_eq!(super::is_reserved_device_name(name), reserved, "{name:?}");
        }
    }

    #[test]
    fn every_ntfs_spelling_of_dot_git_is_found() {
        let cases = [
            (".git", true),
            (".Git", true),
            (".git...", true),
            (".git . ", true),
            (".git:", true),
            (".git::$DATA", true),
            ("GIT~1", true),
            ("git~3 .", true),
            ("git~1:x", true),
            (".gitx", false),
            (".git x", false),
            ("git~", false),
            ("git~x", false),
            ("git", false),
            ("xgit~1", false),
            (".gi", false),
        ];
        for (name, dotgit) in cases {
            assert_eq!(super::is_ntfs_dotgit(name), dotgit, "{name:?}");
        }
    }

    #[test]
    fn names_compare_without_case_one_character_at_a_time() {
        let cases = [
            ("abc", "ABC", true),
            ("Users", "users", true),
            ("ÄÖÜ", "äöü", true),
            ("Straße", "STRASSE", false),
            ("straße", "STRAßE", true),
            ("a", "b", false),
            ("ab", "a", false),
            ("", "", true),
        ];
        for (a, b, same) in cases {
            assert_eq!(
                super::names_equal(OsStr::new(a), OsStr::new(b)),
                same,
                "{a:?} {b:?}"
            );
        }
    }

    #[test]
    fn prefixes_compare_by_kind_and_without_case() {
        let os = OsStr::new;
        let cases = [
            (Prefix::Disk(b'C'), Prefix::Disk(b'c'), true),
            (Prefix::Disk(b'C'), Prefix::Disk(b'D'), false),
            (Prefix::VerbatimDisk(b'c'), Prefix::VerbatimDisk(b'C'), true),
            (Prefix::Disk(b'C'), Prefix::VerbatimDisk(b'C'), false),
            (
                Prefix::UNC(os("Server"), os("Share")),
                Prefix::UNC(os("SERVER"), os("share")),
                true,
            ),
            (
                Prefix::UNC(os("server"), os("a")),
                Prefix::UNC(os("server"), os("b")),
                false,
            ),
            (
                Prefix::UNC(os("s"), os("h")),
                Prefix::VerbatimUNC(os("s"), os("h")),
                false,
            ),
            (Prefix::Verbatim(os("x")), Prefix::Verbatim(os("X")), true),
            (
                Prefix::DeviceNS(os("pipe")),
                Prefix::DeviceNS(os("PIPE")),
                true,
            ),
            (
                Prefix::DeviceNS(os("pipe")),
                Prefix::Verbatim(os("pipe")),
                false,
            ),
        ];
        for (a, b, same) in cases {
            assert_eq!(super::prefixes_equal(a, b), same, "{a:?} {b:?}");
        }
    }

    /// The component walk, on this system's paths (`/`); prefixes are covered above.
    #[test]
    fn paths_compare_and_contain_by_whole_components_without_case() {
        let same = [
            ("/Users/A/repo", "/users/a/REPO", true),
            ("/a/b/", "/a/b", true),
            ("/a/./b", "/a/b", true),
            ("/a/b", "/a/b/c", false),
            ("/a/bc", "/a/b", false),
            ("a/b", "/a/b", false),
            ("/a/../b", "/b", false),
        ];
        for (a, b, want) in same {
            assert_eq!(
                super::same_components(Path::new(a), Path::new(b)),
                want,
                "{a:?} {b:?}"
            );
        }
        let starts = [
            ("/Repo/.GIT/hooks", "/repo/.git", true),
            ("/repo/.git", "/repo/.git", true),
            ("/repo/.github", "/repo/.git", false),
            ("/repo", "/repo/.git", false),
            ("/anything", "", true),
            ("/a/b", "/", true),
            ("a/b", "/a", false),
        ];
        for (path, prefix, want) in starts {
            assert_eq!(
                super::starts_with_components(Path::new(path), Path::new(prefix)),
                want,
                "{path:?} {prefix:?}"
            );
        }
    }

    #[test]
    fn the_verbatim_prefix_comes_off_drives_and_shares_only() {
        let cases = [
            (r"\\?\C:\Users\a", Some(r"C:\Users\a")),
            (r"\\?\c:\", Some(r"c:\")),
            (r"\\?\UNC\srv\share\x", Some(r"\\srv\share\x")),
            (r"\\?\unc\srv\share", Some(r"\\srv\share")),
            (r"C:\plain", Some(r"C:\plain")),
            (r"\\srv\share\x", Some(r"\\srv\share\x")),
            (r"\\?\Volume{0b1c}\x", None),
            (r"\\?\GLOBALROOT\Device\x", None),
            (r"\\?\C:", None),
            (r"\\?\UNCx\srv", None),
            (r"\\?\", None),
        ];
        for (path, want) in cases {
            assert_eq!(
                super::strip_verbatim(&wide(path)),
                want.map(wide),
                "{path:?}"
            );
        }
    }

    #[test]
    fn a_long_form_path_with_no_plain_equal_is_refused() {
        let cases = [
            (r"\\?\C:\Users\a\repo", Some(r"C:\Users\a\repo")),
            (r"\\?\UNC\srv\share\repo", Some(r"\\srv\share\repo")),
            (r"\\?\C:\repo\name.", None),
            (r"\\?\C:\repo\name \x", None),
            (r"\\?\C:\repo\CON", None),
            (r"\\?\C:\repo\nul.txt\x", None),
            (r"\\?\C:\repo\..\x", None),
            (r"\\?\C:\repo\.\x", None),
            (r"\\?\C:\repo\.git", Some(r"C:\repo\.git")),
            (r"\\?\C:\", Some(r"C:\")),
        ];
        for (path, want) in cases {
            assert_eq!(super::plain_form(&wide(path)), want.map(wide), "{path:?}");
        }
        let mut long = wide(r"\\?\C:\");
        long.extend(std::iter::repeat_n(u16::from(b'a'), super::MAX_PATH_UNITS));
        assert_eq!(super::plain_form(&long), None);
    }

    #[test]
    fn times_split_into_seconds_and_nanoseconds_on_both_sides_of_the_epoch() {
        let epoch = SystemTime::UNIX_EPOCH;
        // Windows' `SystemTime` counts in steps of 100 ns: every case is a whole step.
        let cases = [
            (epoch, (0, 0)),
            (epoch + Duration::new(5, 300), (5, 300)),
            (epoch - Duration::new(5, 0), (-5, 0)),
            (epoch - Duration::new(5, 300), (-6, 999_999_700)),
            (epoch - Duration::new(0, 100), (-1, 999_999_900)),
        ];
        for (time, want) in cases {
            assert_eq!(super::epoch_parts(time), want, "{time:?}");
        }
    }

    #[test]
    fn a_replace_is_retried_five_times_on_sharing_errors_only() {
        let mut calls = 0;
        let mut waited = Vec::new();
        let result = super::retry_transient(
            || {
                calls += 1;
                Err(std::io::Error::from_raw_os_error(
                    super::ERROR_SHARING_VIOLATION_CODE,
                ))
            },
            |d| waited.push(d.as_millis()),
        );
        assert_eq!(
            result.unwrap_err().raw_os_error(),
            Some(super::ERROR_SHARING_VIOLATION_CODE)
        );
        assert_eq!(calls, 6);
        assert_eq!(waited, [20, 40, 80, 160, 320]);

        let mut calls = 0;
        let result = super::retry_transient(
            || {
                calls += 1;
                match calls {
                    1 => Err(std::io::Error::from_raw_os_error(
                        super::ERROR_ACCESS_DENIED_CODE,
                    )),
                    _ => Ok(()),
                }
            },
            |_| {},
        );
        assert!(result.is_ok());
        assert_eq!(calls, 2);

        // ReplaceFileW's "nothing changed" is retried too.
        let mut calls = 0;
        let result = super::retry_transient(
            || {
                calls += 1;
                match calls {
                    1 => Err(std::io::Error::from_raw_os_error(
                        super::ERROR_UNABLE_TO_REMOVE_REPLACED_CODE,
                    )),
                    _ => Ok(()),
                }
            },
            |_| {},
        );
        assert!(result.is_ok());
        assert_eq!(calls, 2);

        let mut calls = 0;
        let result = super::retry_transient(
            || {
                calls += 1;
                Err(std::io::Error::from_raw_os_error(2))
            },
            |_| panic!("no wait for another error"),
        );
        assert_eq!(result.unwrap_err().raw_os_error(), Some(2));
        assert_eq!(calls, 1);

        // A refusal with no system code (a link on the path, as `open_no_follow` gives it)
        // is returned at once.
        let mut calls = 0;
        let result = super::retry_transient(
            || {
                calls += 1;
                Err(std::io::Error::other("a link or junction is in the path"))
            },
            |_| panic!("no wait for a refusal"),
        );
        assert!(result.unwrap_err().raw_os_error().is_none());
        assert_eq!(calls, 1);
    }

    #[test]
    fn program_names_try_each_pathext_entry_then_the_bare_name() {
        assert_eq!(
            super::program_names("vimdiff", None),
            [
                "vimdiff.COM",
                "vimdiff.EXE",
                "vimdiff.BAT",
                "vimdiff.CMD",
                "vimdiff"
            ]
        );
        assert_eq!(
            super::program_names("meld", Some(".EXE; .cmd;;bad;.")),
            ["meld.EXE", "meld.cmd", "meld"]
        );
        assert_eq!(super::program_names("tool.exe", None), ["tool.exe"]);
    }

    #[test]
    fn only_reparse_points_that_name_another_file_or_are_no_file_are_refused() {
        let cases = [
            (0xA000_000C, true),  // IO_REPARSE_TAG_SYMLINK
            (0xA000_0003, true),  // IO_REPARSE_TAG_MOUNT_POINT (a junction)
            (0xA000_001D, true),  // IO_REPARSE_TAG_LX_SYMLINK
            (0x8000_001B, true),  // IO_REPARSE_TAG_APPEXECLINK
            (0x8000_0023, true),  // IO_REPARSE_TAG_AF_UNIX
            (0x8000_0024, true),  // IO_REPARSE_TAG_LX_FIFO
            (0x8000_0025, true),  // IO_REPARSE_TAG_LX_CHR
            (0x8000_0026, true),  // IO_REPARSE_TAG_LX_BLK
            (0x9000_001A, false), // IO_REPARSE_TAG_CLOUD
            (0x9000_301A, false), // IO_REPARSE_TAG_CLOUD_3 (OneDrive)
            (0x8000_0017, false), // IO_REPARSE_TAG_WOF
            (0x8000_0013, false), // IO_REPARSE_TAG_DEDUP
        ];
        for (tag, refused) in cases {
            assert_eq!(super::reparse_tag_refused(tag), refused, "{tag:#x}");
        }
    }

    #[test]
    fn a_path_takes_the_long_form_any_file_call_accepts() {
        let cases = [
            (r"C:\Users\a\f.txt", r"\\?\C:\Users\a\f.txt"),
            (r"d:\", r"\\?\d:\"),
            (r"\\srv\share\x", r"\\?\UNC\srv\share\x"),
            (r"\\?\C:\already", r"\\?\C:\already"),
            (r"\\?\UNC\srv\s", r"\\?\UNC\srv\s"),
            (r"\\.\pipe\x", r"\\.\pipe\x"),
            (r"relative\x", r"relative\x"),
            ("C:", "C:"),
        ];
        for (full, want) in cases {
            assert_eq!(super::long_form(&wide(full)), wide(want), "{full:?}");
        }
    }

    #[test]
    fn a_shell_word_path_uses_forward_slashes() {
        assert_eq!(
            super::forward_slashes(
                r"C:\Users\a\AppData\Local\com.gitperseus.app\ssh\perseus_ed25519"
            ),
            "C:/Users/a/AppData/Local/com.gitperseus.app/ssh/perseus_ed25519"
        );
        assert_eq!(super::forward_slashes("already/plain"), "already/plain");
    }
}

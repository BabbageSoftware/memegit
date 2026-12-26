//! Windows' forms of the rules the shared core applies to a repository's files, names and
//! paths, to the environment's variable names, to the app's key path in the one shell line,
//! and to the undo's sentences. Each is one line over a text rule `mod.rs` keeps for every
//! system (`windows_path_form`, `windows_identity_path_allowed`, `windows_env_name_key`,
//! `path_allowed`), so the rule itself is tested on every system; `mod.rs` reaches these as
//! `os::…`.

use std::borrow::Cow;
use std::path::Path;

/// [`super::super::compares_executable_bit`]: only when `core.fileMode` is true, as Git for
/// Windows compares it (it writes `false` there at `init` and `clone`).
pub(in crate::platform) fn compares_executable_bit(file_mode: bool) -> bool {
    file_mode
}

/// [`super::super::working_file_executable`]: never; a Windows file has no executable bit,
/// and Git for Windows' `lstat` reports none.
pub(in crate::platform) fn working_file_executable(_path: &Path) -> bool {
    false
}

/// [`super::super::LINKS_MAY_BE_FILES`]: yes; with `core.symlinks` not true (Git for
/// Windows' default) Git checks a link entry out as a file holding the link's text.
pub(in crate::platform) const LINKS_MAY_BE_FILES: bool = true;

/// [`super::super::MAKING_LINKS_MAY_BE_REFUSED`]: yes; making a link needs Developer Mode
/// or an elevated process.
pub(in crate::platform) const MAKING_LINKS_MAY_BE_REFUSED: bool = true;

/// [`super::super::canonical_starts_with`]: the drive or share without ASCII case, every
/// later component byte for byte. A path that is not UTF-8 is never inside (fails closed).
pub(in crate::platform) fn canonical_starts_with(path: &Path, prefix: &Path) -> bool {
    match (path.to_str(), prefix.to_str()) {
        (Some(path), Some(prefix)) => super::super::windows_canonical_starts_with(path, prefix),
        _ => false,
    }
}

/// [`super::super::canonical_same`]: [`canonical_starts_with`] both ways.
pub(in crate::platform) fn canonical_same(a: &Path, b: &Path) -> bool {
    canonical_starts_with(a, b) && canonical_starts_with(b, a)
}

/// [`super::super::listed_path_matches`]: the two paths in one normal form (separators,
/// the drive letter's case, no `\\?\`), compared whole.
pub(in crate::platform) fn listed_path_matches(listed: &str, asked: &str) -> bool {
    super::super::windows_path_form(listed) == super::super::windows_path_form(asked)
}

/// [`super::super::path_allowed`]'s separators: `\` is one on Windows as well as `/`.
pub(in crate::platform) const NAME_SEPARATORS: &[char] = &['/', '\\'];

/// [`super::super::listed_path_allowed`]: the same rule as a path from the interface.
pub(in crate::platform) fn listed_path_allowed(rel: &str) -> bool {
    super::super::path_allowed(rel)
}

/// [`super::super::env_name_key`]: upper-cased; Windows' variable names ignore case.
pub(in crate::platform) fn env_name_key(name: &str) -> Cow<'_, str> {
    Cow::Owned(super::super::windows_env_name_key(name))
}

/// [`super::super::identity_path_rule`]: a drive path with `/` separators only.
pub(in crate::platform) fn identity_path_rule(text: &str) -> bool {
    super::super::windows_identity_path_allowed(text)
}

/// [`super::super::REFUSES_WITHOUT_HOOKS_PATH`]: yes; the empty hooks folder can hold
/// something, and the person is told rather than losing the sign-in without a word.
pub(in crate::platform) const REFUSES_WITHOUT_HOOKS_PATH: bool = true;

/// [`super::super::UNDO_KEYS`]: Control-Z.
pub(in crate::platform) const UNDO_KEYS: &str = "Ctrl+Z";

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn a_worktree_path_matches_in_git_s_form_and_the_disk_s_form_only_whole() {
        let listed = r"C:\Users\a\wt";
        for asked in [
            r"C:\Users\a\wt",
            "C:/Users/a/wt",
            r"c:\Users\a\wt",
            r"\\?\C:\Users\a\wt",
        ] {
            assert!(super::listed_path_matches(listed, asked), "{asked}");
        }
        for asked in [
            r"C:\Users\a\wt\x",
            r"C:\Users\a",
            r"C:\users\a\wt",
            r"C:\Users\a\wt\",
        ] {
            assert!(!super::listed_path_matches(listed, asked), "{asked}");
        }
    }

    #[test]
    fn the_settings_decide_the_bit_and_the_links() {
        assert!(super::compares_executable_bit(true));
        assert!(!super::compares_executable_bit(false));
        assert!(!super::working_file_executable(Path::new(r"C:\x\tool.exe")));
        assert!(super::canonical_starts_with(
            Path::new(r"C:\code\r\x"),
            Path::new(r"c:\code\r")
        ));
        assert!(!super::canonical_starts_with(
            Path::new(r"C:\code\R\secret"),
            Path::new(r"C:\code\r")
        ));
    }

    #[test]
    fn a_backslash_separates_and_every_part_is_checked() {
        for rel in [r"..\x", r"a\..\..\x", r"a\.git\config", r"a\\b"] {
            assert!(!super::listed_path_allowed(rel), "{rel}");
        }
        assert!(super::listed_path_allowed(r"a\b.txt"));
    }

    #[test]
    fn variable_names_compare_without_case() {
        assert_eq!(super::env_name_key("git_dir"), "GIT_DIR");
        assert_eq!(super::env_name_key("Path"), "PATH");
    }
}

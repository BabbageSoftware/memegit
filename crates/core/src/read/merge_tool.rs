//! The merge tool named in the person's Git settings, read in-process on demand, and the
//! settings of `git mergetool` the core must know before it runs it.

use crate::Repo;

/// The merge tool `merge.tool` names, as Git resolves it for this repository (every scope
/// Git reads, the repository's own value winning), read fresh each call. `None` when it
/// is unset, when the repository cannot be read, or when the name is not in the strict
/// shape: ASCII letters, digits, `.`, `_` and `-`, not starting with `-`.
pub fn merge_tool(repo: &Repo) -> Option<String> {
    let gix = repo.gix_for_read().ok()?;
    let config = gix.config_snapshot();
    let name = config.plumbing().string_by("merge", None, "tool")?;
    let bytes: &[u8] = &name;
    let name = std::str::from_utf8(bytes).ok()?;
    valid_tool_name(name).then(|| name.to_string())
}

/// Whether `name` has the strict shape of a tool name.
fn valid_tool_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The settings of `git mergetool` the core must know before it runs `tool`:
/// `mergetool.keepBackup` and `mergetool.writeToTemp`, each true only when the settings
/// say so (unset, or unreadable, counts as false), and `mergetool.<tool>.cmd` and
/// `.path`, when set and not empty (Git ignores an empty one).
pub(crate) struct ToolSettings {
    /// `mergetool.keepBackup` is true; when false, the run passes `keepBackup=false` to Git.
    pub keep_backup: bool,
    /// `mergetool.writeToTemp` is true: Git's copies of the file are out of the working
    /// tree.
    pub write_to_temp: bool,
    /// `mergetool.<tool>.cmd`, decoded lossily: the person's own command, never run by the
    /// core (Git runs it); only its first word is looked for, to tell whether it can start.
    pub cmd: Option<String>,
    /// `mergetool.<tool>.path`, decoded lossily: only looked for, never run by the core.
    pub path: Option<String>,
}

/// `ToolSettings` for `tool`, read in-process and fresh each call, every scope Git reads;
/// all false and `None` when the repository cannot be read.
pub(crate) fn tool_settings(repo: &Repo, tool: &str) -> ToolSettings {
    let Ok(gix) = repo.gix_for_read() else {
        return ToolSettings {
            keep_backup: false,
            write_to_temp: false,
            cmd: None,
            path: None,
        };
    };
    let config = gix.config_snapshot();
    let text = |key: &str| {
        let value = config
            .plumbing()
            .string_by("mergetool", Some(tool.into()), key)?;
        let value = String::from_utf8_lossy(&value).into_owned();
        (!value.is_empty()).then_some(value)
    };
    ToolSettings {
        keep_backup: config.boolean("mergetool.keepBackup") == Some(true),
        write_to_temp: config.boolean("mergetool.writeToTemp") == Some(true),
        cmd: text("cmd"),
        path: text("path"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shape_is_strict() {
        for good in ["opendiff", "my-tool_2.x", "A9", "a-"] {
            assert!(valid_tool_name(good), "{good}");
        }
        for bad in ["", "-x", "a b", "a;b", "a/b", "é", "a\nb", "$x", "a'b"] {
            assert!(!valid_tool_name(bad), "{bad:?}");
        }
    }
}

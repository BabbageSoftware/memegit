//! The merge tool named in the person's Git settings, read in-process on demand, and the
//! two settings of `git mergetool` the core must know before it runs it.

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

/// `mergetool.keepBackup` and `mergetool.writeToTemp`, each true only when the settings
/// say so (unset, or unreadable, counts as false).
pub(crate) struct ToolSettings {
    pub keep_backup: bool,
    pub write_to_temp: bool,
}

pub(crate) fn tool_settings(repo: &Repo) -> ToolSettings {
    let Ok(gix) = repo.gix_for_read() else {
        return ToolSettings {
            keep_backup: false,
            write_to_temp: false,
        };
    };
    let config = gix.config_snapshot();
    ToolSettings {
        keep_backup: config.boolean("mergetool.keepBackup") == Some(true),
        write_to_temp: config.boolean("mergetool.writeToTemp") == Some(true),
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

//! Unit tests only: the environment of every Git process a unit test starts, built from
//! nothing (never from this process's environment), from the same list as `tests/common`'s
//! `git_env` builds it for the integration tests. Nothing of the developer's (a `GIT_DIR`,
//! `GIT_SSH_COMMAND`, `GIT_TRACE`, an askpass program, a proxy, their own `HOME` and
//! configuration) reaches a unit test's Git.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

#[path = "../tests/common/clean_git_env.rs"]
mod list;

/// `tests/common/clean_git_env.rs`'s list (the one the integration tests and the fixtures
/// tool use) with `HOME` at `home` (a folder of the test's own) and no global
/// configuration (`/dev/null`). A test that needs more adds it at the call.
pub(crate) fn git_env(home: &Path) -> HashMap<String, String> {
    list::clean_git_env(home, Path::new("/dev/null"))
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string_lossy().into_owned()))
        .collect()
}

/// `git` in `dir` with [`git_env`] only, `dir` as its home.
pub(crate) fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear().envs(git_env(dir)).current_dir(dir);
    cmd
}

#[test]
fn the_environment_is_built_from_nothing() {
    let home = Path::new("/nowhere/home");
    let env = git_env(home);
    let mut keys: Vec<&str> = env.keys().map(String::as_str).collect();
    keys.sort_unstable();
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut expected = vec![
        "GIT_ALLOW_PROTOCOL",
        "GIT_CONFIG_GLOBAL",
        "GIT_CONFIG_NOSYSTEM",
        "GIT_TERMINAL_PROMPT",
        "HOME",
        "LC_MESSAGES",
        "PATH",
        "XDG_CONFIG_HOME",
    ];
    // Windows: a program needs `SystemRoot` to open a network socket.
    #[cfg(windows)]
    {
        expected.insert(7, "SystemRoot");
    }
    assert_eq!(keys, expected);
    assert_eq!(env["HOME"], "/nowhere/home");
    // Joined to `HOME` with the system's own separator.
    let under_home = format!("/nowhere/home{}", std::path::MAIN_SEPARATOR);
    assert!(env["XDG_CONFIG_HOME"].starts_with(&under_home));
    assert_eq!(env["GIT_CONFIG_GLOBAL"], "/dev/null");
}

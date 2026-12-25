//! Unit tests only: the environment of every Git process a unit test starts, built from
//! nothing (never from this process's environment), as `tests/common`'s `git_env` builds
//! it for the integration tests. Nothing of the developer's (a `GIT_DIR`,
//! `GIT_SSH_COMMAND`, `GIT_TRACE`, an askpass program, a proxy, their own `HOME` and
//! configuration) reaches a unit test's Git.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

/// `PATH` (this process's, so `git` is found), `HOME` at `home` (a folder of the test's
/// own) and `XDG_CONFIG_HOME` at a folder under it that does not exist, no global or
/// system configuration, no terminal prompt, local folders only and Git's messages in
/// English; nothing else. A test that needs more adds it at the call.
pub(crate) fn git_env(home: &Path) -> HashMap<String, String> {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    [
        ("PATH", std::env::var("PATH").expect("PATH is set")),
        ("HOME", path(home)),
        ("XDG_CONFIG_HOME", path(&home.join(".no-config"))),
        ("GIT_CONFIG_GLOBAL", "/dev/null".into()),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ("GIT_TERMINAL_PROMPT", "0".into()),
        ("GIT_ALLOW_PROTOCOL", "file".into()),
        ("LC_MESSAGES", "C".into()),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_string(), value))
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
    assert_eq!(
        keys,
        [
            "GIT_ALLOW_PROTOCOL",
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_NOSYSTEM",
            "GIT_TERMINAL_PROMPT",
            "HOME",
            "LC_MESSAGES",
            "PATH",
            "XDG_CONFIG_HOME",
        ]
    );
    assert_eq!(env["HOME"], "/nowhere/home");
    assert!(env["XDG_CONFIG_HOME"].starts_with("/nowhere/home/"));
    assert_eq!(env["GIT_CONFIG_GLOBAL"], "/dev/null");
}

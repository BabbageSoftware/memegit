//! The one list of the variables a Git started by a test or by the fixtures tool gets,
//! built from nothing (never from this process's environment). Standard library only, so
//! three places include this one file: `tests/common` (the core's integration tests and
//! the askpass tests), the core's unit tests (`src/test_env.rs`) and the fixtures tool.

use std::ffi::OsString;
use std::path::Path;

/// `PATH` (this process's, so `git` is found), `HOME` at `home`, `XDG_CONFIG_HOME` at a
/// folder under it that is never made (so no `git/config`, `ignore` or `attributes` is
/// found there), `GIT_CONFIG_GLOBAL` at `global_config` (a file of the caller's own, or
/// `/dev/null`), no system configuration, no terminal prompt, local folders only and Git's
/// messages in English; on Windows `SystemRoot` as well. Nothing else of the person's (a
/// `GIT_DIR`, `GIT_SSH_COMMAND`, `GIT_TRACE`, an askpass program, a proxy, their own
/// `HOME`) is in it.
pub fn clean_git_env(home: &Path, global_config: &Path) -> Vec<(&'static str, OsString)> {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut env = vec![
        ("PATH", std::env::var_os("PATH").unwrap_or_default()),
        ("HOME", home.into()),
        ("XDG_CONFIG_HOME", home.join(".no-config").into()),
        ("GIT_CONFIG_GLOBAL", global_config.into()),
        ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ("GIT_TERMINAL_PROMPT", "0".into()),
        ("GIT_ALLOW_PROTOCOL", "file".into()),
        ("LC_MESSAGES", "C".into()),
    ];
    // Windows: `SystemRoot` too, without which a program cannot open a network socket
    // (Git's HTTP to a test's local listener fails to connect).
    #[cfg(windows)]
    {
        env.push((
            "SystemRoot",
            std::env::var_os("SystemRoot").unwrap_or_default(),
        ));
    }
    env
}

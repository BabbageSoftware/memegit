//! Tests only: the environment of every Git the app crate's tests start, and of every
//! environment map a test hands to the app's own code (the writer), built from nothing
//! (never from this process's environment), from the core's one list
//! (`crates/core/tests/common/clean_git_env.rs`, included by path as the fixtures tool
//! and the core's unit tests include it). Nothing of the developer's (a `GIT_DIR`,
//! `GIT_SSH_COMMAND`, `GIT_TRACE`, an askpass program, a proxy, their own `HOME`,
//! `~/.gitconfig` and `~/.ssh`) reaches a test's Git. A test that needs more adds it at
//! the call.

use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

#[path = "../../crates/core/tests/common/clean_git_env.rs"]
mod list;

/// The one list with `HOME` at `home` (a folder of the test's own) and
/// `GIT_CONFIG_GLOBAL` at `global_config` (the test's own file, or `/dev/null`), as a map:
/// for a Git a test starts and for the writer's [`memegit_core::write::EnvSource::fixed`].
pub(crate) fn git_env(home: &Path, global_config: &Path) -> HashMap<String, String> {
    list::clean_git_env(home, global_config)
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string_lossy().into_owned()))
        .collect()
}

/// [`git_env`] with `extra` added after it (a test's own identity, a protocol it needs).
pub(crate) fn git_env_with(
    home: &Path,
    global_config: &Path,
    extra: &[(&str, &str)],
) -> HashMap<String, String> {
    let mut env = git_env(home, global_config);
    env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    env
}

/// A fixed identity, for a test whose Git commits.
pub(crate) const IDENTITY: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "Test"),
    ("GIT_AUTHOR_EMAIL", "test@example.com"),
    ("GIT_COMMITTER_NAME", "Test"),
    ("GIT_COMMITTER_EMAIL", "test@example.com"),
];

/// `git` in `dir` with [`git_env`] only: `dir` as its home, no global configuration.
pub(crate) fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear()
        .envs(git_env(dir, Path::new("/dev/null")))
        .current_dir(dir);
    cmd
}

/// `git` with `env` only (a map from [`git_env`] or [`git_env_with`]), in `dir`.
pub(crate) fn git_with(dir: &Path, env: &HashMap<String, String>) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear().envs(env).current_dir(dir);
    cmd
}

/// Set (to the hostile home) only in the child that
/// [`a_test_s_git_never_sees_the_developer_s_environment`] starts.
const HOSTILE: &str = "MEMEGIT_APP_TEST_HOSTILE_HOME";

/// Every hostile value contains this, so one search finds any that got through.
const MARK: &str = "hostile-a3f9";

/// This test program run again as a child whose own process environment is hostile: a
/// `GIT_DIR` pointing at another repository, a `GIT_CONFIG_GLOBAL` and a `HOME` whose
/// configuration holds a marker `user.name` and an alias, `GIT_AUTHOR_NAME`, `GIT_TRACE=1`,
/// `GIT_SSH_COMMAND`, configuration passed in variables. The helpers' Git sees none of it:
/// see [`hostile_environment_in_child`]. (The app's own code under test is not covered:
/// it opens repositories reading this process's environment, as the app does.)
#[test]
fn a_test_s_git_never_sees_the_developer_s_environment() {
    let hostile = tempfile::tempdir().unwrap();
    let home = hostile.path().canonicalize().unwrap();
    let config = format!(
        "[user]\n\tname = {MARK}\n\temail = {MARK}@example.com\n[alias]\n\tst = !echo {MARK}\n"
    );
    let global = home.join(format!("{MARK}-global"));
    std::fs::write(&global, &config).unwrap();
    std::fs::write(home.join(".gitconfig"), &config).unwrap();
    std::fs::create_dir_all(home.join(".config/git")).unwrap();
    std::fs::write(home.join(".config/git/config"), &config).unwrap();
    let other = home.join(format!("{MARK}.git"));
    let init = git(&home)
        .args(["init", "-q", "--bare"])
        .arg(&other)
        .output()
        .unwrap();
    assert!(init.status.success(), "{init:?}");
    let name = match module_path!().split_once("::") {
        Some((_, inner)) => format!("{inner}::hostile_environment_in_child"),
        None => "hostile_environment_in_child".to_string(),
    };
    let out = Command::new(std::env::current_exe().unwrap())
        .args([name.as_str(), "--exact", "--ignored"])
        .env_remove("GIT_CONFIG_NOSYSTEM")
        .env(HOSTILE, &home)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_CONFIG_GLOBAL", &global)
        .env("GIT_DIR", &other)
        .env("GIT_WORK_TREE", &home)
        .env("GIT_AUTHOR_NAME", MARK)
        .env("GIT_AUTHOR_EMAIL", format!("{MARK}@example.com"))
        .env("GIT_TRACE", "1")
        .env("GIT_SSH_COMMAND", format!("{MARK}-ssh"))
        .env("GIT_ASKPASS", format!("{MARK}-askpass"))
        .env("GIT_CONFIG_PARAMETERS", format!("'user.name'='{MARK}'"))
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "user.email")
        .env("GIT_CONFIG_VALUE_0", format!("{MARK}@example.com"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stdout}\n{stderr}");
    // A name that matches no test also exits 0: the child must have run the check.
    assert!(stdout.contains("1 passed"), "{stdout}");
}

/// The check [`a_test_s_git_never_sees_the_developer_s_environment`] runs in its hostile
/// child. Outside one it runs nothing and fails, so it never passes having checked nothing.
#[test]
#[ignore = "run by a_test_s_git_never_sees_the_developer_s_environment in a child"]
fn hostile_environment_in_child() {
    let Some(hostile) = std::env::var_os(HOSTILE) else {
        panic!("run only by a_test_s_git_never_sees_the_developer_s_environment");
    };
    assert!(std::env::var("GIT_TRACE").is_ok(), "the child is hostile");
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    assert!(!dir.starts_with(&hostile));
    let run = |cmd: &mut Command| -> String {
        let out = cmd.output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{stderr}");
        // GIT_TRACE=1 would write `trace:` lines to standard error.
        assert!(!stderr.contains("trace"), "{stderr}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };

    // `git(dir)`: the repository is the test's (not GIT_DIR's), and it reads only the
    // repository's own configuration; its commit has the repository's identity.
    run(git(&dir).args(["init", "-q", "-b", "main"]));
    assert_eq!(
        run(git(&dir).args(["rev-parse", "--absolute-git-dir"])),
        dir.join(".git").display().to_string()
    );
    run(git(&dir).args(["config", "user.name", "Mine"]));
    run(git(&dir).args(["config", "user.email", "mine@example.com"]));
    run(git(&dir).args(["config", "alias.showenv", "!env"]));
    let config = run(git(&dir).args(["config", "--list", "--show-scope"]));
    assert!(!config.contains(MARK), "{config}");
    for line in config.lines() {
        assert!(line.starts_with("local\t"), "{config}");
    }
    run(git(&dir).args(["commit", "-q", "--allow-empty", "-m", "one"]));
    assert_eq!(
        run(git(&dir).args(["log", "-1", "--format=%an <%ae> %cn <%ce>"])),
        "Mine <mine@example.com> Mine <mine@example.com>"
    );
    assert!(
        !git(&dir).arg("st").output().unwrap().status.success(),
        "the hostile alias is not seen"
    );

    // What Git hands on to the programs it starts, through both helpers.
    let home = dir.join("home");
    std::fs::create_dir(&home).unwrap();
    for (what, shown) in [
        ("git", run(git(&dir).arg("showenv"))),
        (
            "git_with",
            run(git_with(
                &dir,
                &git_env_with(&home, Path::new("/dev/null"), &IDENTITY),
            )
            .arg("showenv")),
        ),
    ] {
        let env: HashMap<&str, &str> = shown.lines().filter_map(|l| l.split_once('=')).collect();
        for (key, value) in &env {
            assert!(!value.contains(MARK), "{what}: {key}={value}");
        }
        for key in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_TRACE",
            "GIT_SSH_COMMAND",
            "GIT_ASKPASS",
            "GIT_CONFIG_PARAMETERS",
            "GIT_CONFIG_COUNT",
            HOSTILE,
        ] {
            assert!(!env.contains_key(key), "{what}: {key}={}", env[key]);
        }
        assert!(Path::new(env["HOME"]).starts_with(&dir), "{what}: {env:?}");
    }
}

/// The search behind the rule: in the app crate's sources, a Git is started with
/// `Command::new("git")` only here, and no environment map is built from this process's
/// (`std::env::vars()`) anywhere: every test's Git and every map a test hands the writer
/// come from [`git_env`].
#[test]
fn only_this_helper_starts_git_and_no_test_copies_the_process_environment() {
    let needles = [
        concat!("Command::new(", "\"git\")"),
        concat!("env::", "vars()"),
    ];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    let mut dirs = vec![src.clone()];
    while let Some(d) = dirs.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "rs") || path.ends_with("test_git.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (n, line) in text.lines().enumerate() {
                if needles.iter().any(|needle| line.contains(needle)) {
                    found.push(format!("{}:{}: {}", path.display(), n + 1, line.trim()));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

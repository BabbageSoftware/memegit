//! The test helpers themselves: `TestRepo`'s repository setup, and the clean environment
//! every Git process a test starts gets (built from nothing, never from this process's
//! environment), so nothing of the developer's reaches a test's Git.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::process::Command;

use crate::common::{self, TestRepo};

/// `TestRepo::new` writes its three keys into `.git/config` itself; the file is byte
/// for byte what `git init` and three `git config` processes leave.
#[test]
fn a_new_test_repository_s_config_is_what_three_git_config_processes_leave() {
    let t = TestRepo::new();
    let by_processes = tempfile::tempdir().unwrap();
    let dir = by_processes.path().join("repo");
    std::fs::create_dir(&dir).unwrap();
    let home = by_processes.path().join("home");
    let git = |args: &[&str]| {
        let ok = common::git_command(&home)
            .args(args)
            .current_dir(&dir)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "commit.gpgsign", "false"]);

    let written = std::fs::read(t.path().join(".git/config")).unwrap();
    let expected = std::fs::read(dir.join(".git/config")).unwrap();
    assert_eq!(
        String::from_utf8_lossy(&written),
        String::from_utf8_lossy(&expected)
    );
    assert_eq!(written, expected);
}

/// The same for a clone: [`TestRepo::clone_from`] writes the same three keys the same way.
#[test]
fn a_cloned_test_repository_s_config_is_what_three_git_config_processes_leave() {
    let remote = TestRepo::new_bare();
    let t = TestRepo::clone_from(&remote);
    let by_processes = tempfile::tempdir().unwrap();
    let home = by_processes.path().join("home");
    let git = |dir: &Path, args: &[&str]| {
        let out = common::git_command(&home)
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    };
    git(by_processes.path(), &["clone", "-q", &remote.url(), "repo"]);
    let dir = by_processes.path().join("repo");
    git(&dir, &["config", "user.name", "Test"]);
    git(&dir, &["config", "user.email", "test@example.com"]);
    git(&dir, &["config", "commit.gpgsign", "false"]);

    let written = std::fs::read(t.path().join(".git/config")).unwrap();
    let expected = std::fs::read(dir.join(".git/config")).unwrap();
    // As text first, so a failure shows the two files readably; then byte for byte.
    assert_eq!(
        String::from_utf8_lossy(&written),
        String::from_utf8_lossy(&expected)
    );
    assert_eq!(written, expected);
}

/// The variables [`TestRepo::clean_env`] holds: these and nothing else.
const CLEAN_KEYS: [&str; 8] = [
    "GIT_ALLOW_PROTOCOL",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_TERMINAL_PROMPT",
    "HOME",
    "LC_MESSAGES",
    "PATH",
    "XDG_CONFIG_HOME",
];

#[test]
fn the_clean_environment_holds_only_its_own_variables_inside_the_test_s_folder() {
    let t = TestRepo::new();
    let env = t.clean_env();
    assert_eq!(
        env.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from(CLEAN_KEYS)
    );
    let root = t.path().parent().unwrap();
    for key in ["HOME", "XDG_CONFIG_HOME", "GIT_CONFIG_GLOBAL"] {
        assert!(Path::new(&env[key]).starts_with(root), "{key}={}", env[key]);
    }
    assert_eq!(env["PATH"], std::env::var("PATH").unwrap());
    assert_eq!(env["GIT_CONFIG_NOSYSTEM"], "1");
    assert_eq!(env["GIT_ALLOW_PROTOCOL"], "file");

    // A variable a test adds on purpose is named at the call, after the clean set.
    let with = t.clean_env_with(&[common::ALLOW_LOCAL_HTTP, ("GIT_SSH_COMMAND", "x")]);
    assert_eq!(with["GIT_ALLOW_PROTOCOL"], "file:http");
    assert_eq!(with["GIT_SSH_COMMAND"], "x");
    assert_eq!(with.len(), CLEAN_KEYS.len() + 1);

    let free = common::git_env(root, Path::new("/dev/null"));
    assert_eq!(
        free.keys().map(String::as_str).collect::<BTreeSet<_>>(),
        BTreeSet::from(CLEAN_KEYS)
    );
    assert_eq!(free["GIT_CONFIG_GLOBAL"], "/dev/null");
}

/// Set (to the hostile home) only in the child that
/// [`a_test_s_git_never_sees_the_developer_s_environment`] starts.
const HOSTILE: &str = "PERSEUS_TEST_HOSTILE_HOME";

/// Every hostile value contains this, so one search finds any that got through.
const MARK: &str = "hostile-7c1e";

/// This program run again as a child whose own process
/// environment holds the developer's worst: `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`,
/// `GIT_SSH_COMMAND`, `GIT_TRACE=1`, askpass programs, proxies, configuration passed in
/// variables, `SSH_AUTH_SOCK`, and a `GIT_CONFIG_GLOBAL`, `HOME` and `XDG_CONFIG_HOME`
/// whose configuration holds an alias, `core.hooksPath`, a required `filter.lfs`, a
/// `user.name`, `status.showUntrackedFiles=no` and a `core.excludesFile` that ignores
/// `u-*.txt`. The helpers' Git, the writer's Git, both status routes, the in-process
/// reads and `Repo::init` (in `repo.rs`'s clean child) see none of it: see
/// [`hostile_environment_in_child`]. Not covered: a repository the core opens itself
/// inside a write (a clone's result, a worktree read), which reads this process's
/// environment as the app's does.
#[test]
fn a_test_s_git_never_sees_the_developer_s_environment() {
    let hostile = tempfile::tempdir().unwrap();
    let home = perseus_core::platform::canonical(hostile.path()).unwrap();
    let config = format!(
        "[alias]\n\tst = !echo {MARK}\n[core]\n\thooksPath = {home}/{MARK}-hooks\n\
         [filter \"lfs\"]\n\tclean = false {MARK}\n\tsmudge = false {MARK}\n\
         \trequired = true\n[user]\n\tname = {MARK}\n\temail = {MARK}@example.com\n\
         [status]\n\tshowUntrackedFiles = no\n[core]\n\texcludesFile = {home}/{MARK}-ignore\n",
        home = home.display()
    );
    std::fs::write(home.join(format!("{MARK}-ignore")), "u-*.txt\n").unwrap();
    let global = home.join(format!("{MARK}-global"));
    std::fs::write(&global, &config).unwrap();
    std::fs::write(home.join(".gitconfig"), &config).unwrap();
    std::fs::create_dir_all(home.join(".config/git")).unwrap();
    std::fs::write(home.join(".config/git/config"), &config).unwrap();
    let other = home.join(format!("{MARK}.git"));
    let init = common::git_output(&home, &["init", "-q", "--bare", other.to_str().unwrap()]);
    assert!(init.status.success());
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            common::test_name(module_path!(), "hostile_environment_in_child").as_str(),
            "--exact",
            "--ignored",
        ])
        .env_remove("GIT_CONFIG_NOSYSTEM")
        .env("GIT_CONFIG_GLOBAL", &global)
        .env("SSH_AUTH_SOCK", home.join(format!("{MARK}-agent")))
        .env(HOSTILE, &home)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("GIT_DIR", &other)
        .env("GIT_WORK_TREE", &home)
        .env("GIT_INDEX_FILE", home.join(format!("{MARK}-index")))
        .env("GIT_SSH_COMMAND", format!("{MARK}-ssh"))
        .env("GIT_SSH", format!("{MARK}-ssh"))
        .env("GIT_TRACE", "1")
        .env("GIT_TRACE_PACKET", "1")
        .env("GIT_ASKPASS", format!("{MARK}-askpass"))
        .env("SSH_ASKPASS", format!("{MARK}-askpass"))
        .env("http_proxy", format!("http://{MARK}:9"))
        .env("HTTPS_PROXY", format!("http://{MARK}:9"))
        .env("all_proxy", format!("http://{MARK}:9"))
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

/// `NAME=value` lines (the output of `env`) as a map.
fn parse_env(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Panics unless `env`, the environment a Git of a test handed on, holds nothing of the
/// hostile environment and its home is inside `root`. (Git sets some variables itself for
/// what it starts, `GIT_INDEX_FILE` for a hook among them, and the core's runner sets its
/// own askpass and SSH command, and its own settings through `GIT_CONFIG_COUNT`
/// (`submodule.recurse=false`, held gc's): those may be there, never with a hostile value
/// or another setting. `core` says the run went through the core's runner.)
fn assert_clean(env: &HashMap<String, String>, root: &Path, what: &str, core: bool) {
    for (key, value) in env {
        assert!(!value.contains(MARK), "{what}: {key}={value}");
        if key.starts_with("GIT_CONFIG_KEY_") {
            assert!(core, "{what}: {key}={value}");
            let runners = ["submodule.recurse", "gc.auto", "maintenance.auto"];
            assert!(runners.contains(&value.as_str()), "{what}: {key}={value}");
        }
    }
    let core_sets = [
        "GIT_SSH_COMMAND",
        "GIT_ASKPASS",
        "SSH_ASKPASS",
        "GIT_CONFIG_COUNT",
    ];
    for key in [
        "GIT_WORK_TREE",
        "GIT_SSH_COMMAND",
        "GIT_SSH",
        "GIT_TRACE",
        "GIT_TRACE_PACKET",
        "GIT_ASKPASS",
        "SSH_ASKPASS",
        "http_proxy",
        "HTTPS_PROXY",
        "all_proxy",
        "SSH_AUTH_SOCK",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        HOSTILE,
    ] {
        if core && core_sets.contains(&key) {
            continue;
        }
        assert!(!env.contains_key(key), "{what}: {key}={}", env[key]);
    }
    assert!(Path::new(&env["HOME"]).starts_with(root), "{what}: {env:?}");
}

/// The check [`a_test_s_git_never_sees_the_developer_s_environment`] runs in its hostile
/// child. Outside one it runs nothing and fails, so it never passes having checked nothing.
#[test]
#[ignore = "run by a_test_s_git_never_sees_the_developer_s_environment in a child"]
fn hostile_environment_in_child() {
    let Some(hostile) = std::env::var_os(HOSTILE) else {
        panic!("run only by a_test_s_git_never_sees_the_developer_s_environment");
    };
    let hostile = Path::new(&hostile);
    assert!(std::env::var("GIT_TRACE").is_ok(), "the child is hostile");

    // The helpers' own Git: the repository is the test's (not GIT_DIR's), and it reads
    // only the repository's own configuration.
    let t = TestRepo::new();
    let root = t.path().parent().unwrap().to_path_buf();
    t.write("a.bin", b"one\n");
    t.write(".gitattributes", b"*.bin filter=lfs\n");
    t.commit("one");
    assert_eq!(
        t.git(&["rev-parse", "--absolute-git-dir"]),
        t.path().join(".git").display().to_string()
    );
    let config = t.git(&["config", "--list", "--show-scope"]);
    assert!(!config.contains(MARK), "{config}");
    for line in config.lines() {
        assert!(line.starts_with("local\t"), "{config}");
    }
    assert_eq!(
        t.git(&["log", "-1", "--format=%an <%ae> %cn <%ce>"]),
        "Test <test@example.com> Test <test@example.com>"
    );
    assert!(!t.try_git(&["st"]), "the hostile alias is not seen");
    t.commit_at("two", 1_000_000_000);

    // What Git hands on to the programs it starts (a shell alias of the repository's own).
    t.git(&["config", "alias.showenv", "!env"]);
    assert_clean(
        &parse_env(&t.git(&["showenv"])),
        &root,
        "TestRepo::git",
        false,
    );
    let free_home = root.join("free-home");
    let out = common::git_command(&free_home)
        .args(["showenv"])
        .current_dir(t.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_clean(
        &parse_env(&String::from_utf8_lossy(&out.stdout)),
        &root,
        "common::git_command",
        false,
    );

    // The writer's Git (through the core's runner): a hook records what it was given.
    let seen = root.join("hook-env");
    t.hook(
        "pre-commit",
        &format!("#!/bin/sh\nenv > '{}'\n", seen.display()),
    );
    let (writer, _) = t.writer();
    t.write("b.txt", b"b\n");
    t.git(&["add", "b.txt"]);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(writer.commit("three", false)).unwrap();
    let hook_env = parse_env(&std::fs::read_to_string(&seen).unwrap());
    assert_clean(&hook_env, &root, "TestRepo::writer", true);

    // In-process reads and the status read: the hostile required `filter.lfs` (whose
    // program is `false`) is never seen, so the status reads clean.
    t.write("a.bin", b"two\n");
    let status = common::status(&t.repo()).unwrap();
    assert_eq!(
        status
            .unstaged
            .iter()
            .map(|f| f.path.as_str())
            .collect::<Vec<_>>(),
        ["a.bin"],
        "{status:?}"
    );

    // Both status routes and the in-process read list an untracked file the hostile
    // global configuration ignores (`core.excludesFile`) and hides
    // (`status.showUntrackedFiles=no`).
    t.write("u-1.txt", b"u\n");
    let untracked = |status: perseus_core::read::status::Status| -> bool {
        status.unstaged.iter().any(|f| f.path == "u-1.txt")
    };
    assert!(
        untracked(common::status_by_git(&t).unwrap()),
        "the plain Git route"
    );
    assert!(
        untracked(common::status(&t.repo()).unwrap()),
        "the runner's route"
    );
    let gix = perseus_core::read::status::status_with_gix(&t.repo()).unwrap();
    assert!(untracked(gix), "the in-process read");

    // `Repo::init`'s Git (it runs in a clean child of its own): the hostile `GIT_DIR` does
    // not make it initialise another repository.
    crate::repo::init_creates_a_repository_that_opens();
    assert!(hostile.join(".gitconfig").exists());
}

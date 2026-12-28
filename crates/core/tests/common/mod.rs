//! `TestRepo`: a real Git repository in a temporary folder, built with the `git` on `PATH`.
#![allow(dead_code)] // each test file uses a different part of the helper

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use perseus_core::Repo;
use perseus_core::oplog::OpLog;
use perseus_core::write::{EnvSource, GitRunner, RepoWriter};

/// A repository in its own temporary folder, removed on drop.
///
/// Every Git it starts gets [`TestRepo::clean_env`] only: no system config, an empty
/// global config and a home of its own, so the user's settings (hooks, signing, default
/// branch) and environment cannot change what a test sees.
pub struct TestRepo {
    _root: tempfile::TempDir,
    path: PathBuf,
    global_config: PathBuf,
    /// `HOME` and `XDG_CONFIG_HOME` of every Git it starts: see [`git_env`].
    home: PathBuf,
    /// See [`TestRepo::reading_process_config`].
    process_config: bool,
}

/// Git may reach local folders only: no `http`, `https`, `ssh` or `git` address, so no
/// test can reach a network host through Git. In [`git_env`] (its list holds the same
/// value), so in every test Git helper, and in [`TestRepo::isolation_env`].
pub const ONLY_FILES: (&str, &str) = ("GIT_ALLOW_PROTOCOL", "file");

/// The opt-out of [`ONLY_FILES`] for a test that talks to a local HTTP listener on
/// 127.0.0.1 ([`http_401_server`], [`silent_http_server`]): `http` too, never `https`.
pub const ALLOW_LOCAL_HTTP: (&str, &str) = ("GIT_ALLOW_PROTOCOL", "file:http");

/// The opt-out of [`ONLY_FILES`] for a test whose `ssh` is a stand-in program on `PATH`
/// that connects nowhere: `ssh` too.
pub const ALLOW_STAND_IN_SSH: (&str, &str) = ("GIT_ALLOW_PROTOCOL", "file:ssh");

/// The name the test harness lists test `name` under when it is defined in the module
/// whose path is `module` (pass `module_path!()`): the module path without the program's
/// own name, then `name`. For running one test in a child of this program with `--exact`:
/// in `tests/it` a test in `flow_ops.rs` is `flow_ops::name`, in a program of its own
/// it is `name`.
pub fn test_name(module: &str, name: &str) -> String {
    match module.split_once("::") {
        Some((_, inner)) => format!("{inner}::{name}"),
        None => name.to_string(),
    }
}

mod clean_git_env;

/// The environment of every Git process a test starts, built from nothing (never from
/// this process's environment): [`clean_git_env::clean_git_env`] (the one list, which the
/// unit tests and the fixtures tool share) with `HOME` at `home` (a folder of the test's
/// own; created if missing) and `GIT_CONFIG_GLOBAL` at `global_config` (the test's own
/// file, or `/dev/null`). Local folders only ([`ONLY_FILES`]). Nothing else of the
/// developer's (a `GIT_DIR`, `GIT_SSH_COMMAND`, `GIT_TRACE`, an askpass program, a proxy,
/// their own `HOME`) reaches a Git started with it. A test that needs more adds it at the
/// call: [`TestRepo::clean_env_with`].
pub fn git_env(home: &Path, global_config: &Path) -> HashMap<String, String> {
    std::fs::create_dir_all(home).expect("create the test's home");
    clean_git_env::clean_git_env(home, global_config)
        .into_iter()
        .map(|(key, value)| (key.to_string(), value.to_string_lossy().into_owned()))
        .collect()
}

/// `git` with [`git_env`] only (`home` as its home, `/dev/null` as its global
/// configuration), for a Git a test starts outside a [`TestRepo`].
pub fn git_command(home: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_clear().envs(git_env(home, Path::new("/dev/null")));
    cmd
}

/// Runs `git args` in `dir` with [`git_env`] only (a home made for this run, no global
/// configuration) and returns its output: for a Git a test starts outside a [`TestRepo`]
/// (on a fixture, on a folder it made by hand).
pub fn git_output(dir: &Path, args: &[&str]) -> std::process::Output {
    let home = tempfile::tempdir().expect("create temp dir");
    git_command(home.path())
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git")
}

/// `(key, value)` as owned strings, for an environment list.
pub fn pair((key, value): (&str, &str)) -> (String, String) {
    (key.to_string(), value.to_string())
}

impl TestRepo {
    /// An empty repository on branch `main`, with a test identity.
    pub fn new() -> Self {
        let root = tempfile::tempdir().expect("create temp dir");
        let base = perseus_core::platform::canonical(root.path()).expect("canonicalize temp dir");
        let path = base.join("repo");
        let global_config = base.join("gitconfig");
        std::fs::create_dir(&path).expect("create repo dir");
        std::fs::write(&global_config, "").expect("write empty global config");
        let repo = Self {
            _root: root,
            path,
            global_config,
            home: base.join("home"),
            process_config: false,
        };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.add_identity();
        repo
    }

    /// Sets `user.name`, `user.email` and `commit.gpgsign` in the repository's own
    /// configuration with one write in place of three `git config` processes,
    /// leaving the file byte for byte as they would: `git init` and `git clone` leave
    /// neither section, so both are appended, in the order Git would add them.
    fn add_identity(&self) {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(self.path.join(".git/config"))
            .and_then(|mut file| {
                file.write_all(
                    b"[user]\n\tname = Test\n\temail = test@example.com\n\
                      [commit]\n\tgpgsign = false\n",
                )
            })
            .expect("write .git/config");
    }

    /// The working tree root (canonical).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The repository opened through the core, reading no configuration but its own
    /// ([`Repo::open_isolated`]): the developer's global configuration (a `filter.lfs.*`)
    /// cannot change what an in-process read sees.
    pub fn repo(&self) -> Repo {
        if self.process_config {
            return Repo::open(&self.path).expect("open test repo");
        }
        Repo::open_isolated(&self.path).expect("open test repo")
    }

    /// This repository with its in-process reads ([`TestRepo::repo`], and so its
    /// writers') reading the configuration this process's environment names, as the
    /// app's do ([`Repo::open`]), in place of the repository's own only. Only for a test
    /// that reads the global configuration on purpose, in a process whose environment it
    /// chose: a child of this program started with [`TestRepo::clean_env`] or [`git_env`]
    /// (an isolated child), or a program of its own that sets the variables.
    pub fn reading_process_config(mut self) -> Self {
        self.process_config = true;
        self
    }

    /// `git` in the working tree with [`TestRepo::clean_env`] only.
    fn command(&self) -> Command {
        let mut cmd = Command::new("git");
        cmd.env_clear()
            .envs(self.clean_env())
            .current_dir(&self.path);
        cmd
    }

    /// Writes `contents` to `rel`, creating parent folders.
    pub fn write(&self, rel: &str, contents: &[u8]) {
        let file = self.path.join(rel);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(file, contents).expect("write file");
    }

    /// Runs `git args` in the working tree and returns trimmed stdout; panics on failure.
    pub fn git(&self, args: &[&str]) -> String {
        let out = self.command().args(args).output().expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// The variables that keep a `git` child away from the user's system and global
    /// config and let it reach local folders only ([`ONLY_FILES`]): part of
    /// [`TestRepo::clean_env`], which every Git a test starts gets in full. On their own
    /// only as data (the global file's path, variables a runner command adds to its
    /// clean environment); never as an environment on top of this process's.
    pub fn isolation_env(&self) -> Vec<(String, String)> {
        vec![
            pair(ONLY_FILES),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
            (
                "GIT_CONFIG_GLOBAL".into(),
                self.global_config.to_string_lossy().into_owned(),
            ),
        ]
    }

    /// The environment of every Git this repository's helpers, writers and runners start:
    /// [`git_env`] with a home of the test's own and this repository's global
    /// configuration file. Built from nothing: nothing of the developer's (a `GIT_DIR`, a
    /// `GIT_TRACE`, a proxy, their `HOME`) reaches a run started with it.
    pub fn clean_env(&self) -> HashMap<String, String> {
        git_env(&self.home, &self.global_config)
    }

    /// [`TestRepo::clean_env`] plus `extra`, named at the call (after the clean set, so an
    /// opt-out such as [`ALLOW_LOCAL_HTTP`] wins).
    pub fn clean_env_with(&self, extra: &[(&str, &str)]) -> HashMap<String, String> {
        let mut env = self.clean_env();
        env.extend(extra.iter().copied().map(pair));
        env
    }

    /// Installs `script` as the executable hook `name` (for example `pre-commit`).
    pub fn hook(&self, name: &str, script: &str) {
        let file = self.path.join(".git/hooks").join(name);
        write_executable(&file, script);
    }

    /// Runs `git args` with `input` on its standard input and returns trimmed stdout;
    /// panics on failure.
    pub fn git_with_stdin(&self, args: &[&str], input: &[u8]) -> String {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run git");
        child
            .stdin
            .take()
            .expect("stdin")
            .write_all(input)
            .expect("write stdin");
        let out = child.wait_with_output().expect("wait for git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// Commits nothing new with `msg`, authored and committed at `seconds` since the Unix
    /// epoch; returns the new commit's id.
    pub fn commit_at(&self, msg: &str, seconds: i64) -> String {
        let date = format!("{seconds} +0000");
        let out = self
            .command()
            .args(["commit", "-q", "--allow-empty", "-m", msg])
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .output()
            .expect("run git");
        assert!(
            out.status.success(),
            "git commit failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        self.git(&["rev-parse", "HEAD"])
    }

    /// Runs `git args` in the working tree with the same isolated config; `true` when it
    /// succeeds. For commands expected to stop part way, such as a conflicting merge.
    pub fn try_git(&self, args: &[&str]) -> bool {
        self.command()
            .args(args)
            .env("GIT_EDITOR", "true")
            .output()
            .expect("run git")
            .status
            .success()
    }

    /// A write queue on this repository whose `git` children see [`TestRepo::clean_env`]
    /// only, with the operation log it records to.
    pub fn writer(&self) -> (RepoWriter, Arc<OpLog>) {
        self.writer_with_env(&[])
    }

    /// [`TestRepo::writer`] whose children also see `extra`
    /// ([`TestRepo::clean_env_with`]).
    pub fn writer_with_env(&self, extra: &[(&str, &str)]) -> (RepoWriter, Arc<OpLog>) {
        let env = self.clean_env_with(extra);
        let oplog = Arc::new(OpLog::new(|_| {}));
        let git = perseus_core::platform::locate_git().expect("locate git");
        let runner = GitRunner::new(git, EnvSource::fixed(env), oplog.clone(), None, None);
        (RepoWriter::new(self.repo(), Arc::new(runner), 1), oplog)
    }

    /// Stages everything and commits with `msg`; returns the new commit's id.
    pub fn commit(&self, msg: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "--allow-empty", "-m", msg]);
        self.git(&["rev-parse", "HEAD"])
    }
}

/// The status of `repo` as GitPerseus reads it, with this process's Git and [`git_env`]
/// (a home of its own, made for the read, and no global configuration).
pub fn status(repo: &Repo) -> perseus_core::Result<perseus_core::read::status::Status> {
    let home = tempfile::tempdir().expect("create temp dir");
    let git = perseus_core::read::status::GitStatus {
        git: perseus_core::platform::locate_git().expect("locate git"),
        env: EnvSource::fixed(git_env(home.path(), Path::new("/dev/null"))),
    };
    perseus_core::read::status::status(repo, &git)
}

/// `git status` as GitPerseus's plain Git route runs it ([`status_with_git`]), with
/// [`TestRepo::clean_env`] in place of this process's environment
/// ([`status_with_git_env`]).
///
/// [`status_with_git`]: perseus_core::read::status::status_with_git
/// [`status_with_git_env`]: perseus_core::read::status::status_with_git_env
pub fn status_by_git(t: &TestRepo) -> perseus_core::Result<perseus_core::read::status::Status> {
    perseus_core::read::status::status_with_git_env(
        &t.repo(),
        &perseus_core::platform::locate_git().expect("locate git"),
        &t.clean_env(),
    )
}

/// Creates a symbolic link at `link` (any path) pointing at `target`, as written.
pub fn symlink(target: &str, link: &Path) {
    let ok = Command::new("ln")
        .arg("-s")
        .arg(target)
        .arg(link)
        .status()
        .expect("run ln")
        .success();
    assert!(ok, "ln -s {target} {}", link.display());
}

/// Whether `file` has its executable bit set, as `test -x` sees it.
pub fn is_executable(file: &Path) -> bool {
    Command::new("test")
        .arg("-x")
        .arg(file)
        .status()
        .expect("run test")
        .success()
}

/// Writes `script` to `file` and marks it executable (on Windows, which has no executable
/// bit, only writes it: Git for Windows runs a hook by its `#!` line).
pub fn write_executable(file: &Path, script: &str) {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).expect("create parent dirs");
    }
    std::fs::write(file, script).expect("write script");
    #[cfg(unix)]
    {
        let ok = Command::new("chmod")
            .arg("+x")
            .arg(file)
            .status()
            .expect("run chmod")
            .success();
        assert!(ok, "chmod +x {}", file.display());
    }
}

impl TestRepo {
    /// Runs `git args` and returns its standard output exactly as printed; panics on failure.
    pub fn git_bytes(&self, args: &[&str]) -> Vec<u8> {
        let out = self.command().args(args).output().expect("run git");
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    /// The bytes the index holds for `rel`.
    pub fn index_content(&self, rel: &str) -> Vec<u8> {
        self.git_bytes(&["cat-file", "blob", &format!(":{rel}")])
    }

    /// The bytes on disk at `rel`.
    pub fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.path.join(rel)).expect("read file")
    }
}

impl TestRepo {
    /// An empty bare repository on branch `main`, to push to and fetch from over
    /// `file://` (see [`TestRepo::url`]). Its working-tree methods do not apply.
    pub fn new_bare() -> Self {
        let root = tempfile::tempdir().expect("create temp dir");
        let base = perseus_core::platform::canonical(root.path()).expect("canonicalize temp dir");
        let path = base.join("remote.git");
        let global_config = base.join("gitconfig");
        std::fs::create_dir(&path).expect("create repo dir");
        std::fs::write(&global_config, "").expect("write empty global config");
        let repo = Self {
            _root: root,
            path,
            global_config,
            home: base.join("home"),
            process_config: false,
        };
        repo.git(&["init", "-q", "--bare", "-b", "main"]);
        repo
    }

    /// A clone of `remote` (made with `git clone` and the isolated config), with a test
    /// identity, its own empty global config, and `origin` pointing at `remote`.
    pub fn clone_from(remote: &TestRepo) -> Self {
        let root = tempfile::tempdir().expect("create temp dir");
        let base = perseus_core::platform::canonical(root.path()).expect("canonicalize temp dir");
        let path = base.join("repo");
        let global_config = base.join("gitconfig");
        let home = base.join("home");
        std::fs::write(&global_config, "").expect("write empty global config");
        let out = Command::new("git")
            .args(["clone", "-q", &remote.url(), "repo"])
            .current_dir(&base)
            .env_clear()
            .envs(git_env(&home, &global_config))
            .output()
            .expect("run git clone");
        assert!(
            out.status.success(),
            "git clone failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let repo = Self {
            _root: root,
            path,
            global_config,
            home,
            process_config: false,
        };
        repo.add_identity();
        repo
    }

    /// This repository's `file://` URL (on Windows `file:///C:/…`, the form a drive's
    /// path takes in one).
    pub fn url(&self) -> String {
        if cfg!(windows) {
            format!(
                "file:///{}",
                self.path.display().to_string().replace('\\', "/")
            )
        } else {
            format!("file://{}", self.path.display())
        }
    }

    /// A runner whose `git` children see [`TestRepo::clean_env`] only, with the operation
    /// log it records to; for commands that run outside a repository, such as a clone.
    pub fn runner(&self) -> (Arc<GitRunner>, Arc<OpLog>) {
        self.runner_with_env(&[])
    }

    /// [`TestRepo::runner`] whose children also see `extra`
    /// ([`TestRepo::clean_env_with`]).
    pub fn runner_with_env(&self, extra: &[(&str, &str)]) -> (Arc<GitRunner>, Arc<OpLog>) {
        let env = self.clean_env_with(extra);
        let oplog = Arc::new(OpLog::new(|_| {}));
        let git = perseus_core::platform::locate_git().expect("locate git");
        let runner = GitRunner::new(git, EnvSource::fixed(env), oplog.clone(), None, None);
        (Arc::new(runner), oplog)
    }
}

/// A local HTTP server, on 127.0.0.1 only, that answers every request with `401` and
/// `WWW-Authenticate: Basic`, so Git asks for credentials. Returns its port. Runs until
/// the test process ends.
pub fn http_401_server() -> u16 {
    http_401_server_recording().0
}

/// [`http_401_server`] that also records every request header line it receives (an
/// `Authorization` header among them), in arrival order.
pub fn http_401_server_recording() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("local addr").port();
    let headers = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = headers.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            // Reads the request up to the blank line that ends its headers.
            while matches!(reader.read_line(&mut line), Ok(1..)) && line != "\r\n" {
                seen.lock().unwrap().push(line.trim_end().to_string());
                line.clear();
            }
            let _ = reader.get_mut().write_all(
                b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"\r\n\
                  Content-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    });
    (port, headers)
}

/// A local HTTP server, on 127.0.0.1 only, that serves the files under `root` (a bare
/// repository after `git update-server-info`, for Git's "dumb" HTTP protocol) and never
/// asks for credentials, as GitHub serves a public repository. Records one line per
/// request, in arrival order: `GET <path> auth=<Basic|none>` (the header's scheme only).
/// Returns its port. Runs until the test process ends.
pub fn file_http_server(root: &Path) -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("local addr").port();
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = requests.clone();
    let root = root.to_path_buf();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            let _ = reader.read_line(&mut first);
            let mut auth = "none".to_string();
            let mut line = String::new();
            while matches!(reader.read_line(&mut line), Ok(1..)) && line != "\r\n" {
                if let Some(value) = line.strip_prefix("Authorization: ") {
                    auth = value.split(' ').next().unwrap_or("").to_string();
                }
                line.clear();
            }
            let path = first.split(' ').nth(1).unwrap_or("/").to_string();
            seen.lock().unwrap().push(format!("GET {path} auth={auth}"));
            let rel = path.split('?').next().unwrap_or("").trim_start_matches('/');
            let body = (!rel.split('/').any(|part| part == ".."))
                .then(|| std::fs::read(root.join(rel)).ok())
                .flatten();
            let stream = reader.get_mut();
            let _ = match body {
                Some(bytes) => stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            bytes.len()
                        )
                        .as_bytes(),
                    )
                    .and_then(|()| stream.write_all(&bytes)),
                None => stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                ),
            };
        }
    });
    (port, requests)
}

/// A local HTTP server, on 127.0.0.1 only, that accepts connections and never answers,
/// so a Git command talking to it waits until it is cancelled. Returns its port.
pub fn silent_http_server() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("local addr").port();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            held.push(stream);
        }
    });
    port
}

/// Everything an undo must put back, for "compare everything again".
#[derive(Debug, PartialEq, Eq)]
pub struct RepoState {
    /// `git symbolic-ref -q HEAD`, else `git rev-parse HEAD`, else `unborn`.
    pub head: String,
    /// `git for-each-ref --format=%(refname) %(objectname)`.
    pub refs: Vec<String>,
    /// `git reflog show --format=%H refs/stash` when `refs/stash` exists.
    pub stash: Vec<String>,
    /// `git config --local --get-regexp ^branch\.` lines, or empty.
    pub branch_config: Vec<String>,
    /// `git ls-files -s -z` entries.
    pub index: Vec<String>,
    /// Every path under the working tree except `.git`, ignored ones included: `'f'` for a
    /// file or `'l'` for a symbolic link (its bytes are then the link's text), the
    /// executable bit, and the bytes.
    pub files: std::collections::BTreeMap<String, (char, bool, Vec<u8>)>,
}

impl TestRepo {
    /// Runs `git args`; its trimmed standard output when it succeeds, else `None`.
    fn git_ok(&self, args: &[&str]) -> Option<String> {
        let out = self.command().args(args).output().expect("run git");
        out.status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).trim_end().to_string())
    }

    /// The state an undo must put back: see [`RepoState`].
    pub fn state(&self) -> RepoState {
        let lines = |text: String| -> Vec<String> {
            text.lines()
                .filter(|l| !l.is_empty())
                .map(str::to_string)
                .collect()
        };
        let head = self
            .git_ok(&["symbolic-ref", "-q", "HEAD"])
            .or_else(|| self.git_ok(&["rev-parse", "--verify", "-q", "HEAD"]))
            .unwrap_or_else(|| "unborn".to_string());
        let refs = lines(self.git(&["for-each-ref", "--format=%(refname) %(objectname)"]));
        let stash = match self.git_ok(&["rev-parse", "--verify", "-q", "refs/stash"]) {
            Some(_) => lines(self.git(&["reflog", "show", "--format=%H", "refs/stash"])),
            None => Vec::new(),
        };
        let branch_config = self
            .git_ok(&["config", "--local", "--get-regexp", r"^branch\."])
            .map(lines)
            .unwrap_or_default();
        let index = self
            .git_bytes(&["ls-files", "-s", "-z"])
            .split(|b| *b == 0)
            .filter(|e| !e.is_empty())
            .map(|e| String::from_utf8_lossy(e).into_owned())
            .collect();
        let mut files = std::collections::BTreeMap::new();
        walk(&self.path, &self.path, &mut files);
        RepoState {
            head,
            refs,
            stash,
            branch_config,
            index,
            files,
        }
    }
}

/// Adds every file and symbolic link under `dir` to `files`, by its path relative to
/// `root`; never enters `root/.git` and never follows a link.
fn walk(
    root: &Path,
    dir: &Path,
    files: &mut std::collections::BTreeMap<String, (char, bool, Vec<u8>)>,
) {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    for entry in std::fs::read_dir(dir).expect("read folder") {
        let entry = entry.expect("read folder entry");
        let path = entry.path();
        if dir == root && entry.file_name() == ".git" {
            continue;
        }
        let meta = std::fs::symlink_metadata(&path).expect("look at entry");
        let rel = path
            .strip_prefix(root)
            .expect("inside the root")
            .to_string_lossy()
            .into_owned();
        if meta.file_type().is_symlink() {
            let text = std::fs::read_link(&path).expect("read link");
            files.insert(
                rel,
                ('l', false, text.to_string_lossy().into_owned().into_bytes()),
            );
        } else if meta.is_dir() {
            walk(root, &path, files);
        } else {
            #[cfg(unix)]
            let executable = meta.permissions().mode() & 0o111 != 0;
            // Windows has no executable bit in the file system.
            #[cfg(not(unix))]
            let executable = false;
            files.insert(
                rel,
                ('f', executable, std::fs::read(&path).expect("read file")),
            );
        }
    }
}

/// The target's number from `writer.steps()`, then `writer.undo_run(number)`; panics when
/// there is no `UndoTarget::Step`.
pub async fn undo_newest(
    writer: &RepoWriter,
) -> perseus_core::Result<perseus_core::steps::UndoDone> {
    match writer.steps().target {
        perseus_core::steps::UndoTarget::Step { number, .. } => writer.undo_run(number).await,
        other => panic!("no step to undo: {other:?}"),
    }
}

/// `writer.steps().steps[0]` (the newest step).
pub fn newest(writer: &RepoWriter) -> perseus_core::steps::StepInfo {
    writer.steps().steps.into_iter().next().expect("a step")
}

//! The app's own SSH key reaches a Git command that talks to a `github.com` SSH address,
//! as `GIT_SSH_COMMAND=ssh -o 'IdentityFile="<key>"'`, and only then: never when the
//! person has `GIT_SSH_COMMAND` (or `GIT_SSH`) or `core.sshCommand`, never for another
//! host, never without the key.
//!
//! No network: `ssh` on the children's `PATH` is a stand-in that writes its arguments to
//! a file and fails, so Git stops right after starting it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::common::{TestRepo, write_executable};
use memegit_core::oplog::OpLog;
use memegit_core::platform::locate_git;
use memegit_core::write::remote_ops::{self, PullMode};
use memegit_core::write::{CancelToken, EnvSource, GitRunner, RepoWriter};

struct World {
    _tmp: tempfile::TempDir,
    repo: TestRepo,
    /// Where the stand-in `ssh` writes each argument, one per line.
    log: PathBuf,
    /// The app's key, in a folder whose path has a space, as on macOS.
    key: PathBuf,
    env: HashMap<String, String>,
}

impl World {
    fn new() -> World {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let bin = base.join("bin");
        std::fs::create_dir(&bin).unwrap();
        let log = base.join("ssh-args");
        write_executable(
            &bin.join("ssh"),
            &format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >> '{}'\necho 'fatal: stand-in ssh' >&2\nexit 255\n",
                log.display()
            ),
        );
        let dir = base.join("Application Support").join("memegit").join("ssh");
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("memegit_ed25519");
        let repo = TestRepo::new();
        repo.commit("one");
        let mut env: HashMap<String, String> = std::env::vars().collect();
        env.remove("GIT_SSH_COMMAND");
        env.remove("GIT_SSH");
        env.extend(repo.isolation_env());
        // Its `ssh` is the stand-in below, which connects nowhere.
        env.extend([crate::common::pair(crate::common::ALLOW_STAND_IN_SSH)]);
        let path = format!(
            "{}:{}",
            bin.display(),
            env.get("PATH").cloned().unwrap_or_default()
        );
        env.insert("PATH".into(), path);
        World {
            _tmp: tmp,
            repo,
            log,
            key,
            env,
        }
    }

    fn with_key(self) -> World {
        std::fs::write(&self.key, "not a real key").unwrap();
        self
    }

    fn runner(&self) -> Arc<GitRunner> {
        let runner = GitRunner::new(
            locate_git().unwrap(),
            EnvSource::fixed(self.env.clone()),
            Arc::new(OpLog::new(|_| {})),
            None,
            None,
        );
        runner.use_ssh_key(self.key.clone());
        Arc::new(runner)
    }

    fn writer(&self) -> RepoWriter {
        RepoWriter::new(self.repo.repo(), self.runner(), 1)
    }

    /// The arguments the stand-in `ssh` got, over every run.
    fn ssh_args(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn identity_arg(&self) -> String {
        format!("IdentityFile=\"{}\"", self.key.display())
    }

    /// Whether ssh was started at all, and whether with the app's key.
    fn offered_key(&self) -> bool {
        let args = self.ssh_args();
        assert!(!args.is_empty(), "ssh never ran");
        args.contains(&self.identity_arg())
    }
}

/// Makes `origin`'s branch of the same name the upstream of `branch`.
fn track(w: &World, branch: &str) {
    w.repo
        .git(&["config", &format!("branch.{branch}.remote"), "origin"]);
    w.repo.git(&[
        "config",
        &format!("branch.{branch}.merge"),
        &format!("refs/heads/{branch}"),
    ]);
}

fn ignore() -> impl Fn(memegit_core::write::progress::Progress) + Send + 'static {
    |_| {}
}

async fn fetch(w: &World) {
    let err = w
        .writer()
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert!(err.message.contains("stand-in ssh"), "{}", err.message);
}

#[tokio::test]
async fn fetch_from_a_github_ssh_remote_offers_the_key_quoted_for_the_shell() {
    let w = World::new().with_key();
    assert!(w.key.to_str().unwrap().contains(' '));
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    fetch(&w).await;
    let args = w.ssh_args();
    // The shell gave ssh one argument: the option with the path in ssh's own quotes.
    let at = args
        .iter()
        .position(|a| *a == w.identity_arg())
        .expect("key offered");
    assert_eq!(args[at - 1], "-o");
    assert!(args.iter().any(|a| a.contains("github.com")));
}

#[tokio::test]
async fn every_github_ssh_form_counts_and_other_addresses_do_not() {
    for (url, offered) in [
        ("ssh://git@github.com/octo/repo.git", true),
        ("git@GitHub.com:octo/repo", true),
        ("git@gitlab.com:octo/repo.git", false),
        ("github-work:octo/repo.git", false),
        ("git@github.com.evil.example:octo/repo.git", false),
    ] {
        let w = World::new().with_key();
        w.repo.git(&["remote", "add", "origin", url]);
        fetch(&w).await;
        assert_eq!(w.offered_key(), offered, "{url}");
    }
}

#[tokio::test]
async fn no_key_no_identity() {
    let w = World::new();
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    fetch(&w).await;
    assert!(!w.offered_key());
}

#[tokio::test]
async fn the_persons_git_ssh_command_wins() {
    for var in ["GIT_SSH_COMMAND", "GIT_SSH"] {
        let mut w = World::new().with_key();
        let value = if var == "GIT_SSH" {
            "ssh"
        } else {
            "ssh -o User=mine"
        };
        w.env.insert(var.into(), value.into());
        w.repo
            .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
        fetch(&w).await;
        assert!(!w.offered_key(), "{var}");
        if var == "GIT_SSH_COMMAND" {
            assert!(w.ssh_args().contains(&"User=mine".to_string()));
        }
    }
}

#[tokio::test]
async fn the_persons_core_ssh_command_wins() {
    let w = World::new().with_key();
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    w.repo
        .git(&["config", "core.sshCommand", "ssh -o User=configured"]);
    fetch(&w).await;
    assert!(!w.offered_key());
    assert!(w.ssh_args().contains(&"User=configured".to_string()));
}

#[tokio::test]
async fn fetch_all_push_and_pull_count_too() {
    let w = World::new().with_key();
    let local = TestRepo::new_bare();
    w.repo.git(&["remote", "add", "aaa", &local.url()]);
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    track(&w, "main");
    let writer = w.writer();
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert!(w.offered_key());
    std::fs::remove_file(&w.log).unwrap();

    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert!(w.offered_key());
    std::fs::remove_file(&w.log).unwrap();

    writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert!(w.offered_key());
}

#[tokio::test]
async fn a_push_url_on_github_counts() {
    let w = World::new().with_key();
    let local = TestRepo::new_bare();
    w.repo.git(&["remote", "add", "origin", &local.url()]);
    w.repo.git(&[
        "remote",
        "set-url",
        "--push",
        "origin",
        "git@github.com:octo/repo.git",
    ]);
    track(&w, "main");
    w.writer()
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert!(w.offered_key());
}

#[tokio::test]
async fn clone_counts_too() {
    let w = World::new().with_key();
    let dest = w.log.parent().unwrap().join("cloned");
    remote_ops::clone(
        &w.runner(),
        "git@github.com:octo/repo.git",
        &dest,
        ignore(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert!(w.offered_key());
    assert!(!Path::new(&dest).exists());
}

#[tokio::test]
async fn pulling_or_pushing_another_branch_counts_too() {
    let w = World::new().with_key();
    w.repo.git(&["branch", "feature"]);
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    track(&w, "feature");
    let writer = w.writer();
    // Not the current branch: the fetch inside the fast-forward pull.
    let err = writer
        .pull_branch(
            None,
            "feature",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("stand-in ssh"), "{}", err.message);
    assert!(w.offered_key());
    assert!(w.ssh_args().iter().any(|a| a.contains("octo/repo")));
    std::fs::remove_file(&w.log).unwrap();

    writer
        .push(
            None,
            Some("feature"),
            None,
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert!(w.offered_key());
}

#[tokio::test]
async fn pulling_another_branch_from_elsewhere_adds_nothing() {
    let w = World::new().with_key();
    w.repo.git(&["branch", "feature"]);
    w.repo
        .git(&["remote", "add", "origin", "git@gitlab.com:octo/repo.git"]);
    track(&w, "feature");
    w.writer()
        .pull_branch(
            None,
            "feature",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert!(!w.offered_key());
}

/// A background fetch, which fails at the stand-in `ssh`.
async fn background_fetch(w: &World) {
    use memegit_core::write::background_fetch::BackgroundFetch;
    match w.writer().background_fetch(None, &CancelToken::new()).await {
        BackgroundFetch::Failed(e) => assert!(e.message.contains("stand-in ssh"), "{e:?}"),
        other => panic!("{other:?}"),
    }
}

/// Whether ssh was started in batch mode.
fn batch_mode(w: &World) -> bool {
    w.ssh_args().contains(&"BatchMode=yes".to_string())
}

#[tokio::test]
async fn a_background_fetch_from_github_with_a_key_carries_batch_mode_and_the_key() {
    let w = World::new().with_key();
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    background_fetch(&w).await;
    assert!(batch_mode(&w));
    assert!(w.offered_key());
    let args = w.ssh_args();
    let at = args.iter().position(|a| *a == w.identity_arg()).unwrap();
    assert_eq!(args[at - 1], "-o");
}

#[tokio::test]
async fn a_background_fetch_without_a_key_carries_batch_mode_only() {
    let w = World::new();
    w.repo
        .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
    background_fetch(&w).await;
    assert!(batch_mode(&w));
    assert!(!w.offered_key());
}

#[tokio::test]
async fn a_background_fetch_leaves_the_persons_ssh_command_untouched() {
    for var in ["GIT_SSH_COMMAND", "core.sshCommand"] {
        let mut w = World::new().with_key();
        w.repo
            .git(&["remote", "add", "origin", "git@github.com:octo/repo.git"]);
        if var == "GIT_SSH_COMMAND" {
            w.env.insert(var.into(), "ssh -o User=mine".into());
        } else {
            w.repo.git(&["config", var, "ssh -o User=mine"]);
        }
        background_fetch(&w).await;
        assert!(w.ssh_args().contains(&"User=mine".to_string()), "{var}");
        assert!(!batch_mode(&w), "{var}");
        assert!(!w.offered_key(), "{var}");
    }
}

#[tokio::test]
async fn a_background_fetch_from_elsewhere_carries_batch_mode_only() {
    let w = World::new().with_key();
    w.repo
        .git(&["remote", "add", "origin", "git@gitlab.com:octo/repo.git"]);
    background_fetch(&w).await;
    assert!(batch_mode(&w));
    assert!(!w.offered_key());
}

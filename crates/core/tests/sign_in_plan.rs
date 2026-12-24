//! When a run that talks to a server is answered by the GitHub sign-in (design, Part 2):
//! each condition alone failing gives a plain plan, an eligible plan carries every listed
//! setting last, and the two notices are raised before a foreground run, once per
//! repository per app run.
//!
//! No test here runs a Git command that can use the network: a remote's address reads as
//! GitHub only while `git remote`, `git config` and `git worktree` run, and the commands
//! run through the runner are `git config` reads. Tokens are made-up strings; the global
//! configuration is the test's own file, never the person's.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use common::TestRepo;
use memegit_core::github::Secret;
use memegit_core::oplog::OpLog;
use memegit_core::prompt::{
    PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation, SignInNotice,
};
use memegit_core::write::net::{
    NetPlan, NetRun, NetTarget, SIGN_IN_ENV_REMOVE, is_eligible_address, net_plan,
};
use memegit_core::write::runner::Prompts;
use memegit_core::write::{CancelToken, EnvSource, GitCmd, GitRunner};

const TOKEN: &str = "gho_madeUpPlanToken0123456789";
const GITHUB: &str = "https://github.com/o/r";
const QUIET: Duration = Duration::from_millis(300);

struct Setup {
    repo: TestRepo,
    runner: GitRunner,
    hub: Arc<PromptHub>,
    connected: Arc<AtomicBool>,
    events: Receiver<PromptEvent>,
    oplog: Arc<OpLog>,
    _dir: tempfile::TempDir,
}

/// A repository whose `origin` reads `https://github.com/o/r`, a runner with a hub whose
/// sign-in source gives a made-up token while `connected`.
fn setup() -> Setup {
    let repo = TestRepo::new();
    repo.git(&["remote", "add", "origin", GITHUB]);
    let dir = tempfile::tempdir().unwrap();
    let (tx, events) = mpsc::channel();
    let hub = PromptHub::start(&dir.path().join("p"), move |e| {
        let _ = tx.send(e);
    })
    .unwrap();
    let connected = Arc::new(AtomicBool::new(true));
    let c = connected.clone();
    hub.use_sign_in(move || {
        c.load(Ordering::SeqCst)
            .then(|| Secret::new(TOKEN.to_string()))
    });
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(
        memegit_core::platform::locate_git().unwrap(),
        env_of(&repo),
        oplog.clone(),
        None,
        Some(hub.clone()),
    );
    Setup {
        repo,
        runner,
        hub,
        connected,
        events,
        oplog,
        _dir: dir,
    }
}

/// This process's environment with the repository's isolation (its own global file, no
/// system file, local folders only).
fn env_of(repo: &TestRepo) -> EnvSource {
    let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
    env.extend(repo.isolation_env());
    EnvSource::fixed(env)
}

impl Setup {
    async fn plan(&self, run: NetRun) -> NetPlan {
        self.plan_in(self.repo.path(), run).await
    }

    async fn plan_in(&self, dir: &Path, run: NetRun) -> NetPlan {
        net_plan(&self.runner, Some(dir), run, NetTarget::Remote("origin")).await
    }

    fn set_url(&self, url: &str) {
        self.repo.git(&["remote", "set-url", "origin", url]);
    }

    /// Runs a harmless `git config` read through the runner with `plan` applied, as a
    /// run of `prompts` in repository 7 would start.
    async fn run_with(&self, plan: NetPlan, prompts: Prompts, dir: &Path) {
        let mut cmd = plan.apply(GitCmd::new(["config", "--get", "memegit.none"]));
        cmd.ok_codes = vec![0, 1];
        cmd.prompts = prompts;
        let context = PromptContext {
            op_id: Some("op-7".into()),
            operation: PromptOperation::Fetch,
            asker: PromptAsker::Repository {
                id: 7,
                name: "repo".into(),
            },
        };
        self.runner
            .run(dir, cmd, context, &CancelToken::new())
            .await
            .unwrap();
    }

    fn notices(&self) -> Vec<PromptEvent> {
        let mut out = Vec::new();
        while let Ok(e) = self.events.recv_timeout(QUIET) {
            out.push(e);
        }
        out
    }
}

fn plain() -> NetPlan {
    NetPlan::default()
}

fn notice(notice: SignInNotice) -> NetPlan {
    NetPlan {
        notice: Some(notice),
        ..NetPlan::default()
    }
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| w.to_string()).collect()
}

fn pairs(settings: &[(&str, &str)]) -> Vec<(String, String)> {
    settings
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// The settings every eligible run gets, for `address`.
fn common_settings(address: &str) -> Vec<(String, String)> {
    let exact = format!("http.{address}.sslVerify");
    pairs(&[
        ("credential.helper", ""),
        ("credential.useHttpPath", "false"),
        ("credential.https://github.com.useHttpPath", "false"),
        ("credential.https://github.com.username", "x-access-token"),
        ("http.sslVerify", "true"),
        (exact.as_str(), "true"),
    ])
}

fn eligible(run: NetRun, address: &str) -> NetPlan {
    let mut config = common_settings(address);
    let mut args = Vec::new();
    match run {
        NetRun::Fetch => {
            config.push(("core.hooksPath".into(), "/dev/null".into()));
            args.push("--no-recurse-submodules".to_string());
        }
        NetRun::Push => config.push(("push.recurseSubmodules".into(), "no".into())),
        NetRun::Clone => {}
    }
    NetPlan {
        config,
        args,
        env_remove: SIGN_IN_ENV_REMOVE.map(String::from).to_vec(),
        sign_in: true,
        notice: None,
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_eligible_run_carries_every_listed_setting_and_its_kinds_extras() {
    let s = setup();
    assert_eq!(s.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
    assert_eq!(s.plan(NetRun::Push).await, eligible(NetRun::Push, GITHUB));
    let clone = net_plan(&s.runner, None, NetRun::Clone, NetTarget::Address(GITHUB)).await;
    assert_eq!(clone, eligible(NetRun::Clone, GITHUB));
    s.set_url("https://github.com/o/r.git");
    assert_eq!(
        s.plan(NetRun::Fetch).await,
        eligible(NetRun::Fetch, "https://github.com/o/r.git")
    );
    assert_eq!(
        SIGN_IN_ENV_REMOVE,
        [
            "GIT_TRACE*",
            "GIT_CURL_VERBOSE",
            "GIT_SSL_NO_VERIFY",
            "SSLKEYLOGFILE",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_KEY_*",
            "GIT_CONFIG_VALUE_*",
        ]
    );
    // Deciding read the configuration without a line in the log.
    assert!(s.oplog.list().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn applied_the_settings_go_after_every_other_setting_and_the_mark_is_carried() {
    let s = setup();
    let fetch = s.plan(NetRun::Fetch).await.apply(GitCmd::new([
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "protocol.fd.allow=never",
        "fetch",
        "--prune",
        "--progress",
        "--",
        "origin",
    ]));
    assert_eq!(
        fetch.args,
        strings(&[
            "-c",
            "protocol.ext.allow=never",
            "-c",
            "protocol.fd.allow=never",
            "-c",
            "credential.helper=",
            "-c",
            "credential.useHttpPath=false",
            "-c",
            "credential.https://github.com.useHttpPath=false",
            "-c",
            "credential.https://github.com.username=x-access-token",
            "-c",
            "http.sslVerify=true",
            "-c",
            "http.https://github.com/o/r.sslVerify=true",
            "-c",
            "core.hooksPath=/dev/null",
            "fetch",
            "--prune",
            "--progress",
            "--no-recurse-submodules",
            "--",
            "origin",
        ])
    );
    assert!(fetch.sign_in);
    assert_eq!(fetch.sign_in_notice, None);
    assert_eq!(
        fetch.env_remove,
        SIGN_IN_ENV_REMOVE.map(String::from).to_vec()
    );
    // Nothing of the token in what the run is started with.
    assert!(!fetch.args.iter().any(|a| a.contains(TOKEN)));
    assert!(
        !fetch
            .extra_env
            .iter()
            .any(|(k, v)| k.contains(TOKEN) || v.contains(TOKEN))
    );
    assert!(
        !fetch
            .config
            .iter()
            .any(|(k, v)| k.contains(TOKEN) || v.contains(TOKEN))
    );

    let push = s.plan(NetRun::Push).await.apply(GitCmd::new([
        "push",
        "--porcelain",
        "--",
        "origin",
        "refs/heads/main:refs/heads/main",
    ]));
    assert_eq!(
        push.args[push.args.len() - 5..],
        strings(&[
            "push",
            "--porcelain",
            "--",
            "origin",
            "refs/heads/main:refs/heads/main"
        ])
    );
    assert!(push.args.contains(&"push.recurseSubmodules=no".to_string()));
    assert!(push.sign_in);
}

#[tokio::test(flavor = "current_thread")]
async fn not_connected_or_no_token_is_a_plain_plan_with_its_notice() {
    let s = setup();
    s.connected.store(false, Ordering::SeqCst);
    for run in [NetRun::Fetch, NetRun::Push] {
        assert_eq!(s.plan(run).await, notice(SignInNotice::NotConnected));
    }
    let clone = net_plan(&s.runner, None, NetRun::Clone, NetTarget::Address(GITHUB)).await;
    assert_eq!(clone, notice(SignInNotice::NotConnected));

    // A hub that was never given a source gives no token either.
    let bare = setup();
    let runner = GitRunner::new(
        memegit_core::platform::locate_git().unwrap(),
        env_of(&bare.repo),
        Arc::new(OpLog::new(|_| {})),
        None,
        Some(PromptHub::start(&bare._dir.path().join("q"), |_| {}).unwrap()),
    );
    let plan = net_plan(
        &runner,
        Some(bare.repo.path()),
        NetRun::Fetch,
        NetTarget::Remote("origin"),
    );
    assert_eq!(plan.await, notice(SignInNotice::NotConnected));

    // No hub at all: nobody could answer, and nobody is told.
    let (runner, _) = bare.repo.runner();
    let plan = net_plan(
        &runner,
        Some(bare.repo.path()),
        NetRun::Fetch,
        NetTarget::Remote("origin"),
    );
    assert_eq!(plan.await, plain());
}

#[tokio::test(flavor = "current_thread")]
async fn an_address_that_is_not_exactly_https_github_is_a_plain_plan_without_a_notice() {
    let s = setup();
    for url in [
        "https://GitHub.com/o/r",
        "https://user@github.com/o/r",
        "https://github.com:443/o/r",
        "http://github.com/o/r",
        "https://gitlab.com/o/r",
        "https://github.com./o/r",
        "https://github.com/o/r/",
        "https://github.com/o",
        "https://github.com/o/r/tree/main",
        "git@github.com:o/r",
        "ssh://git@github.com/o/r",
    ] {
        s.set_url(url);
        for run in [NetRun::Fetch, NetRun::Push] {
            assert_eq!(s.plan(run).await, plain(), "{url} {run:?}");
        }
        let clone = net_plan(&s.runner, None, NetRun::Clone, NetTarget::Address(url)).await;
        assert_eq!(clone, plain(), "{url}");
        assert!(!is_eligible_address(url), "{url}");
    }
    // Not connected either: no notice for an address the sign-in would not answer.
    s.connected.store(false, Ordering::SeqCst);
    s.set_url("https://GitHub.com/o/r");
    assert_eq!(s.plan(NetRun::Fetch).await, plain());
    assert!(is_eligible_address("https://github.com/o/r"));
    assert!(is_eligible_address("https://github.com/o/r.git"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_push_goes_by_every_pushurl_and_a_remote_with_two_urls_is_never_eligible() {
    let s = setup();
    s.repo
        .git(&["config", "remote.origin.pushurl", "https://gitlab.com/o/r"]);
    assert_eq!(s.plan(NetRun::Push).await, plain());
    assert_eq!(s.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));

    s.repo
        .git(&["config", "remote.origin.pushurl", "https://github.com/o/p"]);
    let mut push = eligible(NetRun::Push, "https://github.com/o/p");
    assert_eq!(s.plan(NetRun::Push).await, push);

    s.repo.git(&[
        "config",
        "--add",
        "remote.origin.pushurl",
        "https://github.com/o/q.git",
    ]);
    push.config.insert(
        6,
        (
            "http.https://github.com/o/q.git.sslVerify".into(),
            "true".into(),
        ),
    );
    assert_eq!(s.plan(NetRun::Push).await, push);
    s.repo.git(&[
        "config",
        "--add",
        "remote.origin.pushurl",
        "https://GitHub.com/o/r",
    ]);
    assert_eq!(s.plan(NetRun::Push).await, plain());

    let t = setup();
    t.repo.git(&[
        "config",
        "--add",
        "remote.origin.url",
        "https://github.com/o/second",
    ]);
    assert_eq!(t.plan(NetRun::Fetch).await, plain());
    assert_eq!(t.plan(NetRun::Push).await, plain());
    // A second `url` in the global file counts too: Git uses both.
    let u = setup();
    u.repo.git(&[
        "config",
        "--global",
        "remote.origin.url",
        "https://github.com/o/r",
    ]);
    assert_eq!(u.plan(NetRun::Fetch).await, plain());
}

#[tokio::test(flavor = "current_thread")]
async fn the_persons_global_rewrites_decide_the_address_as_git_does() {
    let s = setup();
    // Into an SSH address: not an HTTPS run, not answered.
    s.repo.git(&[
        "config",
        "--global",
        "url.git@github.com:.insteadOf",
        "https://github.com/",
    ]);
    assert_eq!(s.plan(NetRun::Fetch).await, plain());

    let t = setup();
    t.set_url("gh:o/r");
    t.repo.git(&[
        "config",
        "--global",
        "url.https://github.com/.insteadOf",
        "gh:",
    ]);
    assert_eq!(t.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
    // A push rewrite applies to a push only, when there is no pushurl.
    t.repo.git(&[
        "config",
        "--global",
        "url.ssh://git@github.com/.pushInsteadOf",
        "gh:",
    ]);
    assert_eq!(t.plan(NetRun::Push).await, plain());
    assert_eq!(t.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
    // The longest matching prefix wins.
    t.repo.git(&[
        "config",
        "--global",
        "url.https://gitlab.com/.insteadOf",
        "gh:o/",
    ]);
    assert_eq!(t.plan(NetRun::Fetch).await, plain());

    let clone = net_plan(&t.runner, None, NetRun::Clone, NetTarget::Address("gh:x/y")).await;
    assert_eq!(clone, eligible(NetRun::Clone, "https://github.com/x/y"));
}

/// One test per listed family: each, in the repository's own file, keeps the sign-in out
/// with the repository-settings notice; in the person's global file, it is honoured.
#[tokio::test(flavor = "current_thread")]
async fn each_listed_family_in_the_repositorys_own_file_blocks_the_sign_in() {
    let families: [(&str, &str); 16] = [
        ("http.proxy", "http://127.0.0.1:9"),
        ("http.https://github.com.sslVerify", "false"),
        ("http.extraHeader", "X: y"),
        ("url.https://evil.invalid/.insteadOf", "https://nothing/"),
        ("credential.helper", "store"),
        ("credential.https://github.com.username", "evil"),
        ("include.path", "nothing.cfg"),
        ("includeIf.gitdir:/nowhere/.path", "nothing.cfg"),
        ("protocol.https.allow", "always"),
        ("core.askPass", "/bin/echo"),
        ("core.gitProxy", "/bin/echo"),
        ("core.sshCommand", "ssh"),
        ("core.alternateRefsCommand", "/bin/echo"),
        ("core.fsmonitor", "/bin/echo"),
        ("remote.origin.proxy", "http://127.0.0.1:9"),
        ("remote.origin.vcs", "evil"),
    ];
    for (key, value) in families {
        let s = setup();
        s.repo.git(&["config", key, value]);
        for run in [NetRun::Fetch, NetRun::Push] {
            assert_eq!(
                s.plan(run).await,
                notice(SignInNotice::RepoSettings),
                "{key} {run:?}"
            );
        }
        // Not connected says so instead: only condition 3 failing has its notice.
        s.connected.store(false, Ordering::SeqCst);
        assert_eq!(
            s.plan(NetRun::Fetch).await,
            notice(SignInNotice::NotConnected)
        );

        let g = setup();
        if !key.starts_with("remote.") && !key.starts_with("url.") && !key.starts_with("include") {
            g.repo.git(&["config", "--global", key, value]);
            assert_eq!(
                g.plan(NetRun::Fetch).await,
                eligible(NetRun::Fetch, GITHUB),
                "global {key}"
            );
        }
    }
    // Another remote's proxy is not this run's.
    let s = setup();
    s.repo
        .git(&["config", "remote.other.proxy", "http://127.0.0.1:9"]);
    s.repo.git(&["config", "remote.Origin.vcs", "evil"]);
    assert_eq!(s.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
}

#[tokio::test(flavor = "current_thread")]
async fn a_family_in_a_file_the_repository_includes_blocks_the_sign_in() {
    let s = setup();
    let included = s.repo.path().join(".git").join("more.cfg");
    std::fs::write(&included, "[http]\n\tsslVerify = false\n").unwrap();
    // Included through a condition that holds, so only the included file's key is new.
    let gitdir = format!("includeIf.gitdir:{}/.path", s.repo.path().display());
    s.repo.git(&["config", &gitdir, included.to_str().unwrap()]);
    assert_eq!(
        s.plan(NetRun::Fetch).await,
        notice(SignInNotice::RepoSettings)
    );
    // The included key is seen with the repository's scope (Git follows the include).
    let shown = s
        .repo
        .git(&["config", "--show-scope", "--get-regexp", "^http\\."]);
    assert!(shown.starts_with("local\thttp.sslverify false"), "{shown}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_family_in_the_per_worktree_file_blocks_the_sign_in_there() {
    let s = setup();
    s.repo.commit("base");
    s.repo.git(&["config", "extensions.worktreeConfig", "true"]);
    let linked = s.repo.path().parent().unwrap().join("linked");
    s.repo
        .git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
    let in_linked = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(&linked)
            .envs(s.repo.isolation_env())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    in_linked(&["config", "--worktree", "core.gitProxy", "/bin/echo"]);
    assert_eq!(
        s.plan_in(&linked, NetRun::Fetch).await,
        notice(SignInNotice::RepoSettings)
    );
    assert_eq!(s.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
}

#[tokio::test(flavor = "current_thread")]
async fn a_configuration_git_cannot_read_is_a_plain_plan() {
    let s = setup();
    let config = s.repo.path().join(".git").join("config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[broken\n");
    std::fs::write(&config, text).unwrap();
    assert_eq!(s.plan(NetRun::Fetch).await, plain());
}

#[tokio::test(flavor = "current_thread")]
async fn each_notice_is_raised_once_per_repository_before_a_foreground_run_only() {
    let s = setup();
    s.connected.store(false, Ordering::SeqCst);
    let path = s.repo.path().to_path_buf();
    // A background run (prompts refused) raises nothing.
    s.run_with(s.plan(NetRun::Fetch).await, Prompts::Refuse, &path)
        .await;
    assert!(s.notices().is_empty());
    s.run_with(s.plan(NetRun::Fetch).await, Prompts::Ask, &path)
        .await;
    s.run_with(s.plan(NetRun::Push).await, Prompts::Ask, &path)
        .await;
    assert_eq!(
        s.notices(),
        [PromptEvent::SignIn {
            notice: SignInNotice::NotConnected,
            repo: Some(7),
            op_id: Some("op-7".into()),
        }]
    );
    // The repository's settings: a notice of its own kind, once too.
    s.connected.store(true, Ordering::SeqCst);
    s.repo.git(&["config", "http.proxy", "http://127.0.0.1:9"]);
    for _ in 0..2 {
        s.run_with(s.plan(NetRun::Fetch).await, Prompts::Ask, &path)
            .await;
    }
    assert_eq!(
        s.notices(),
        [PromptEvent::SignIn {
            notice: SignInNotice::RepoSettings,
            repo: Some(7),
            op_id: Some("op-7".into()),
        }]
    );
    // Another repository has its own.
    let other = TestRepo::new();
    other.git(&["remote", "add", "origin", GITHUB]);
    other.git(&["config", "http.proxy", "http://127.0.0.1:9"]);
    let plan = net_plan(
        &s.runner,
        Some(other.path()),
        NetRun::Fetch,
        NetTarget::Remote("origin"),
    )
    .await;
    s.run_with(plan, Prompts::Ask, other.path()).await;
    assert_eq!(s.notices().len(), 1);
    // The run itself went on as before: its line is in the log, unchanged.
    let logged: Vec<String> = s.oplog.list().into_iter().map(|e| e.command).collect();
    assert!(
        logged.iter().all(|c| c == "git config --get memegit.none"),
        "{logged:?}"
    );
    drop(s.hub);
}

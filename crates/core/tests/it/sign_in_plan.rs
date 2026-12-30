//! When a run that talks to a server is answered by the GitHub sign-in (design, Part 2):
//! each condition alone failing gives a plain plan, an eligible plan carries every listed
//! setting last, and the two notices are raised before a foreground run, once per
//! repository per app run.
//!
//! No test here runs a Git command that can use the network: a remote's address reads as
//! GitHub only while `git remote`, `git config` and `git worktree` run, and the commands
//! run through the runner are `git config` reads. Tokens are made-up strings; the global
//! configuration is the test's own file, never the person's.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use crate::common::TestRepo;
use memegit_core::github::Secret;
use memegit_core::oplog::OpLog;
use memegit_core::prompt::{
    PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation, SignInNotice,
};
use memegit_core::write::net::{
    NetPlan, NetRun, NetTarget, SIGN_IN_ENV_REMOVE, check_out_cloned, is_eligible_address, net_plan,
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
    setup_with(|_| Vec::new())
}

/// [`setup`] whose runner's environment also holds what `extra` gives for the repository
/// (as the login shell's environment reaches the app's Git).
fn setup_with(extra: impl Fn(&TestRepo) -> Vec<(String, String)>) -> Setup {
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
    let mut env = repo.clean_env();
    env.extend(extra(&repo));
    let runner = GitRunner::new(
        memegit_core::platform::locate_git().unwrap(),
        EnvSource::fixed(env),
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

/// An environment built from nothing but `PATH`, a `HOME` of the test's own and the
/// repository's isolation (its own global file, no system file, local folders only).
fn env_of(repo: &TestRepo) -> EnvSource {
    EnvSource::fixed(repo.clean_env())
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
    let ssl = format!("http.{address}.sslVerify");
    let proactive = format!("http.{address}.proactiveAuth");
    let empty = format!("http.{address}.emptyAuth");
    let headers = format!("http.{address}.extraHeader");
    pairs(&[
        ("credential.helper", ""),
        ("credential.useHttpPath", "false"),
        ("credential.https://github.com.useHttpPath", "false"),
        ("credential.https://github.com.username", "x-access-token"),
        ("core.fsmonitor", "false"),
        ("http.sslVerify", "true"),
        ("http.proactiveAuth", "basic"),
        ("http.emptyAuth", "false"),
        ("http.extraHeader", ""),
        (ssl.as_str(), "true"),
        (proactive.as_str(), "basic"),
        (empty.as_str(), "false"),
        (headers.as_str(), ""),
    ])
}

/// The value of `core.hooksPath` under which no hook runs: `/dev/null` on Unix; on Windows
/// an empty folder of the app's own.
fn no_hooks() -> String {
    memegit_core::platform::no_hooks_path()
        .unwrap()
        .display()
        .to_string()
}

/// What keeps auto-maintenance out of an eligible fetch and clone.
fn no_maintenance() -> Vec<(String, String)> {
    pairs(&[("maintenance.auto", "false"), ("gc.auto", "0")])
}

fn eligible(run: NetRun, address: &str) -> NetPlan {
    let mut config = common_settings(address);
    let mut args = Vec::new();
    match run {
        NetRun::Fetch => {
            config.push(("core.hooksPath".into(), no_hooks()));
            config.extend(no_maintenance());
            args.push("--no-recurse-submodules".to_string());
        }
        NetRun::Push => config.push(("push.recurseSubmodules".into(), "no".into())),
        NetRun::Clone => {
            config.push(("core.hooksPath".into(), no_hooks()));
            config.extend(no_maintenance());
            args.push("--no-checkout".to_string());
            args.push("--no-recurse-submodules".to_string());
        }
    }
    NetPlan {
        config,
        args,
        env_remove: SIGN_IN_ENV_REMOVE.map(String::from).to_vec(),
        sign_in: true,
        notice: None,
        refusal: None,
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
    // `/dev/null` on Unix; on Windows an empty folder of the app's own.
    let hooks = format!(
        "core.hooksPath={}",
        memegit_core::platform::no_hooks_path().unwrap().display()
    );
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
            "core.fsmonitor=false",
            "-c",
            "http.sslVerify=true",
            "-c",
            "http.proactiveAuth=basic",
            "-c",
            "http.emptyAuth=false",
            "-c",
            "http.extraHeader=",
            "-c",
            "http.https://github.com/o/r.sslVerify=true",
            "-c",
            "http.https://github.com/o/r.proactiveAuth=basic",
            "-c",
            "http.https://github.com/o/r.emptyAuth=false",
            "-c",
            "http.https://github.com/o/r.extraHeader=",
            "-c",
            hooks.as_str(),
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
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
    // The second address's four settings follow the first's, before the push's own.
    let second = pairs(&[
        ("http.https://github.com/o/q.git.sslVerify", "true"),
        ("http.https://github.com/o/q.git.proactiveAuth", "basic"),
        ("http.https://github.com/o/q.git.emptyAuth", "false"),
        ("http.https://github.com/o/q.git.extraHeader", ""),
    ]);
    let at = push.config.len() - 1;
    push.config.splice(at..at, second);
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

/// The settings tools commonly leave in a repository's own file (a credential helper, a
/// proxy, an extra header from a CI checkout, a filesystem monitor, maintenance from
/// `git maintenance register`, includes, rewrites that do not touch the run's address, …)
/// no longer keep the sign-in out: the sign-in's own settings go last and win, so the run
/// is eligible, with exactly the settings it gets anywhere else.
#[tokio::test(flavor = "current_thread")]
async fn settings_the_sign_in_overrides_do_not_block_it_in_the_repositorys_own_file() {
    let allowed: [(&str, &str); 25] = [
        ("http.proxy", "http://127.0.0.1:9"),
        ("http.https://github.com.sslVerify", "false"),
        ("http.extraHeader", "X: y"),
        (
            "http.https://github.com/.extraheader",
            "AUTHORIZATION: basic eHh4",
        ),
        ("http.sslBackend", "schannel"),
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
        ("core.fsmonitor", "true"),
        ("remote.origin.proxy", "http://127.0.0.1:9"),
        ("remote.other.uploadpack", "/bin/echo"),
        ("remote.origin.receivepack", "/bin/echo"),
        ("remote.a.b.uploadpack", "/bin/echo"),
        ("gc.recentObjectsHook", "/bin/echo"),
        ("maintenance.auto", "false"),
        ("maintenance.strategy", "incremental"),
        ("trace2.envVars", "HOME"),
        ("core.hooksPath", "my-hooks"),
    ];
    for (key, value) in allowed {
        let s = setup();
        s.repo.git(&["config", key, value]);
        for run in [NetRun::Fetch, NetRun::Push] {
            assert_eq!(s.plan(run).await, eligible(run, GITHUB), "{key} {run:?}");
        }
    }
}

/// What the sign-in's settings put last really wins over the repository's own file, as Git
/// reads it for the run's address: certificate checks on, no extra header, no monitor, no
/// credential helper, the sign-in's username.
#[tokio::test(flavor = "current_thread")]
async fn the_sign_ins_settings_win_over_the_repositorys_own_file() {
    let s = setup();
    for (key, value) in [
        ("http.https://github.com/o/r/.sslVerify", "false"),
        ("http.https://github.com/.sslVerify", "false"),
        (
            "http.https://github.com/.extraheader",
            "AUTHORIZATION: basic eHh4",
        ),
        ("http.extraheader", "X: y"),
        ("core.fsmonitor", "true"),
        ("credential.helper", "store"),
        ("credential.https://github.com.username", "evil"),
    ] {
        s.repo.git(&["config", "--add", key, value]);
    }
    let plan = s.plan(NetRun::Fetch).await;
    assert_eq!(plan, eligible(NetRun::Fetch, GITHUB));
    let mut args: Vec<String> = Vec::new();
    for (k, v) in &plan.config {
        args.push("-c".into());
        args.push(format!("{k}={v}"));
    }
    let read = |more: &[&str]| {
        let mut all: Vec<&str> = args.iter().map(String::as_str).collect();
        all.extend_from_slice(more);
        let out = std::process::Command::new("git")
            .args(&all)
            .current_dir(s.repo.path())
            .env_clear()
            .envs(s.repo.clean_env())
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert_eq!(
        read(&["config", "--get-urlmatch", "http.sslverify", GITHUB]),
        "true\n"
    );
    assert_eq!(
        read(&["config", "--get-urlmatch", "http.extraheader", GITHUB]),
        "\n"
    );
    assert_eq!(read(&["config", "--get", "core.fsmonitor"]), "false\n");
    assert_eq!(
        read(&[
            "config",
            "--get-urlmatch",
            "credential.username",
            "https://github.com"
        ]),
        "x-access-token\n"
    );
    // The last helper is the emptied list's reset.
    let helpers = read(&["config", "--get-all", "credential.helper"]);
    assert!(helpers.ends_with("store\n\n"), "{helpers:?}");
}

/// A setting the sign-in cannot take back, in the repository's own file, keeps it out with
/// the repository-settings notice (fetch and push); only that failing has its notice.
#[tokio::test(flavor = "current_thread")]
async fn a_setting_it_cannot_take_back_has_the_repository_settings_notice() {
    let s = setup();
    s.repo
        .git(&["config", "http.sslCAInfo", "/somewhere/ca.pem"]);
    for run in [NetRun::Fetch, NetRun::Push] {
        assert_eq!(
            s.plan(run).await,
            notice(SignInNotice::RepoSettings),
            "{run:?}"
        );
    }
    // Not connected says so instead.
    s.connected.store(false, Ordering::SeqCst);
    assert_eq!(
        s.plan(NetRun::Fetch).await,
        notice(SignInNotice::NotConnected)
    );
}

/// `GIT_CONFIG` naming an empty file in the environment the app
/// hands on does not hide the repository's own settings from the sign-in's configuration
/// read (the runner removes it, as the fetch or push that follows ignores it): a blocking
/// `http.sslCAInfo` in the repository's own file still blocks.
#[tokio::test(flavor = "current_thread")]
async fn git_config_in_the_environment_does_not_hide_a_blocking_setting() {
    let s = setup_with(|repo| {
        let empty = repo.path().parent().unwrap().join("empty-config");
        std::fs::write(&empty, b"").unwrap();
        vec![("GIT_CONFIG".into(), empty.to_string_lossy().into_owned())]
    });
    s.repo
        .git(&["config", "http.sslCAInfo", "/somewhere/ca.pem"]);
    for run in [NetRun::Fetch, NetRun::Push] {
        assert_eq!(
            s.plan(run).await,
            notice(SignInNotice::RepoSettings),
            "{run:?}"
        );
    }
}

/// A key of condition 3, set in the repository's own file: the run is plain with the
/// repository-settings notice (fetch and push); set in the person's global file instead,
/// the fetch is eligible (only the repository's own files are distrusted).
async fn assert_blocks_only_in_the_repositorys_own_file(key: &str, value: &str) {
    let s = setup();
    s.repo.git(&["config", key, value]);
    for run in [NetRun::Fetch, NetRun::Push] {
        assert_eq!(
            s.plan(run).await,
            notice(SignInNotice::RepoSettings),
            "{key} {run:?}"
        );
    }
    let g = setup();
    g.repo.git(&["config", "--global", key, value]);
    let global = g.plan(NetRun::Fetch).await;
    assert_eq!(global, eligible(NetRun::Fetch, GITHUB), "global {key}");
}

/// One test per setting the sign-in cannot take back in the repository's own file:
/// certificates trusted beyond the system's, a partial clone, a remote helper, bundle URIs.
macro_rules! blocks_in_the_repositorys_own_file {
    ($($name:ident: $key:expr => $value:expr;)*) => {$(
        #[tokio::test(flavor = "current_thread")]
        async fn $name() {
            assert_blocks_only_in_the_repositorys_own_file($key, $value).await;
        }
    )*};
}

blocks_in_the_repositorys_own_file! {
    ssl_ca_info_blocks: "http.sslCAInfo" => "/somewhere/ca.pem";
    ssl_ca_path_blocks: "http.sslCAPath" => "/somewhere/certs";
    an_addresss_ssl_ca_info_blocks: "http.https://github.com/.sslCAInfo" => "/somewhere/ca.pem";
    extensions_partial_clone_blocks: "extensions.partialClone" => "other";
    another_remotes_promisor_blocks: "remote.other.promisor" => "true";
    another_remotes_partial_clone_filter_blocks: "remote.other.partialCloneFilter" => "blob:none";
    another_remotes_vcs_blocks: "remote.other.vcs" => "evil";
    a_dotted_remote_names_vcs_blocks: "remote.a.b.vcs" => "evil";
    fetch_bundle_uri_blocks: "fetch.bundleURI" => "https://github.com/o/r/bundle";
    transfer_bundle_uri_blocks: "transfer.bundleURI" => "true";
    a_key_under_bundle_blocks: "bundle.one.uri" => "https://github.com/o/r/bundle";
}

#[tokio::test(flavor = "current_thread")]
async fn a_repositorys_own_hooks_path_and_other_remotes_url_do_not_block() {
    let s = setup();
    s.repo.git(&["config", "core.hooksPath", "my-hooks"]);
    s.repo
        .git(&["config", "remote.other.url", "/somewhere/else"]);
    s.repo.git(&["config", "gc.auto", "1"]);
    assert_eq!(s.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
}

#[tokio::test(flavor = "current_thread")]
async fn a_git_older_than_2_46_gets_a_plain_plan_and_no_notice() {
    assert_eq!(memegit_core::write::net::MIN_SIGN_IN_GIT, (2, 46, 0));
    let s = setup();
    for (version, eligible_plan) in [((2, 45, 9), false), ((2, 46, 0), true)] {
        let real = memegit_core::platform::locate_git().unwrap();
        let git = memegit_core::platform::GitLocation {
            path: real.path,
            version,
        };
        let runner = GitRunner::new(
            git,
            env_of(&s.repo),
            s.oplog.clone(),
            None,
            Some(s.hub.clone()),
        );
        let fetch = net_plan(
            &runner,
            Some(s.repo.path()),
            NetRun::Fetch,
            NetTarget::Remote("origin"),
        )
        .await;
        let want = if eligible_plan {
            eligible(NetRun::Fetch, GITHUB)
        } else {
            plain()
        };
        assert_eq!(fetch, want, "{version:?}");
        // Not even the not-connected notice: the sign-in is not offered at all.
        s.connected.store(false, Ordering::SeqCst);
        let clone = net_plan(&runner, None, NetRun::Clone, NetTarget::Address(GITHUB)).await;
        let want = if eligible_plan {
            notice(SignInNotice::NotConnected)
        } else {
            plain()
        };
        assert_eq!(clone, want, "{version:?}");
        s.connected.store(true, Ordering::SeqCst);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_family_in_a_file_the_repository_includes_blocks_the_sign_in() {
    let s = setup();
    let included = s.repo.path().join(".git").join("more.cfg");
    std::fs::write(&included, "[http]\n\tsslCAInfo = /somewhere/ca.pem\n").unwrap();
    // An include does not block by itself: only the included file's key does.
    s.repo
        .git(&["config", "include.path", included.to_str().unwrap()]);
    assert_eq!(
        s.plan(NetRun::Fetch).await,
        notice(SignInNotice::RepoSettings)
    );
    // The included key is seen with the repository's scope (Git follows the include).
    let shown = s
        .repo
        .git(&["config", "--show-scope", "--get-regexp", "^http\\."]);
    assert!(
        shown.starts_with("local\thttp.sslcainfo /somewhere/ca.pem"),
        "{shown}"
    );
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
            .env_clear()
            .envs(s.repo.clean_env())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    in_linked(&[
        "config",
        "--worktree",
        "http.sslCAInfo",
        "/somewhere/ca.pem",
    ]);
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
    s.repo
        .git(&["config", "http.sslCAInfo", "/somewhere/ca.pem"]);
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
    other.git(&["config", "http.sslCAInfo", "/somewhere/ca.pem"]);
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

/// A push is never a sign-in run when a program of the repository's runs inside it: an
/// entry named `pre-push` or `reference-transaction` in the hooks folder Git uses (its
/// own, a local `core.hooksPath`, the person's global one), executable or not. Its notice
/// is raised once per repository, before a foreground push only; a fetch stays eligible.
#[tokio::test(flavor = "current_thread")]
async fn a_push_hook_in_the_hooks_folder_git_uses_keeps_the_push_plain_with_its_notice() {
    let hooks_notice = notice(SignInNotice::PushHooks);
    // Git's sample files (`pre-push.sample`) are not hooks.
    let s = setup();
    assert!(s.repo.path().join(".git/hooks/pre-push.sample").exists());
    assert_eq!(s.plan(NetRun::Push).await, eligible(NetRun::Push, GITHUB));

    for hook in ["pre-push", "reference-transaction"] {
        let s = setup();
        std::fs::write(
            s.repo.path().join(".git/hooks").join(hook),
            "not executable",
        )
        .unwrap();
        assert_eq!(s.plan(NetRun::Push).await, hooks_notice, "{hook}");
        assert_eq!(s.plan(NetRun::Fetch).await, eligible(NetRun::Fetch, GITHUB));
    }

    // A local `core.hooksPath`, relative to the working tree (husky's).
    let s = setup();
    std::fs::create_dir(s.repo.path().join(".husky")).unwrap();
    crate::common::write_executable(&s.repo.path().join(".husky/pre-push"), "#!/bin/sh\n");
    s.repo.git(&["config", "core.hooksPath", ".husky"]);
    assert_eq!(s.plan(NetRun::Push).await, hooks_notice);
    // The same folder without the hook: eligible (`core.hooksPath` is not a listed family).
    std::fs::remove_file(s.repo.path().join(".husky/pre-push")).unwrap();
    assert_eq!(s.plan(NetRun::Push).await, eligible(NetRun::Push, GITHUB));

    // The person's global `core.hooksPath` (the test's own global file).
    let s = setup();
    let global_hooks = s._dir.path().join("global-hooks");
    std::fs::create_dir(&global_hooks).unwrap();
    std::fs::write(global_hooks.join("reference-transaction"), "").unwrap();
    s.repo.git(&[
        "config",
        "--global",
        "core.hooksPath",
        global_hooks.to_str().unwrap(),
    ]);
    assert_eq!(s.plan(NetRun::Push).await, hooks_notice);

    // Both the settings and a hook: the settings' notice wins.
    let s = setup();
    std::fs::write(s.repo.path().join(".git/hooks/pre-push"), "").unwrap();
    s.repo
        .git(&["config", "http.sslCAInfo", "/somewhere/ca.pem"]);
    assert_eq!(
        s.plan(NetRun::Push).await,
        notice(SignInNotice::RepoSettings)
    );
    // Not connected: that notice instead.
    s.connected.store(false, Ordering::SeqCst);
    assert_eq!(
        s.plan(NetRun::Push).await,
        notice(SignInNotice::NotConnected)
    );

    // Raised once per repository, before a foreground push only.
    let s = setup();
    std::fs::write(s.repo.path().join(".git/hooks/pre-push"), "").unwrap();
    let path = s.repo.path().to_path_buf();
    s.run_with(s.plan(NetRun::Push).await, Prompts::Refuse, &path)
        .await;
    assert!(s.notices().is_empty());
    for _ in 0..2 {
        s.run_with(s.plan(NetRun::Push).await, Prompts::Ask, &path)
            .await;
    }
    assert_eq!(
        s.notices(),
        [PromptEvent::SignIn {
            notice: SignInNotice::PushHooks,
            repo: Some(7),
            op_id: Some("op-7".into()),
        }]
    );
}

/// What a finished clone looks like, to compare a two-run clone with a normal one.
fn clone_state(dir: &Path) -> Vec<String> {
    let git = |args: &[&str]| {
        let out = crate::common::git_output(dir, args);
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    vec![
        git(&[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=all",
        ]),
        git(&["rev-parse", "HEAD"]),
        git(&["symbolic-ref", "HEAD"]),
        git(&["rev-parse", "--abbrev-ref", "@{upstream}"]),
        // Mode, object and path of every entry the index holds.
        git(&["ls-files", "--stage"]),
    ]
}

fn clone_context() -> PromptContext {
    PromptContext {
        op_id: Some("op-c".into()),
        operation: PromptOperation::Clone,
        asker: PromptAsker::Clone {
            folder: "copy".into(),
            address: GITHUB.into(),
        },
    }
}

/// An eligible clone is two runs: the clone with the plan (`--no-checkout`, no hooks, no
/// submodules), then a plain `git reset --hard` that checks the files out. Run here
/// against a LOCAL repository: the plan is decided for the GitHub address, the clone
/// command goes to a local folder.
#[tokio::test(flavor = "current_thread")]
async fn an_eligible_clone_is_the_clone_without_checkout_then_a_plain_checkout() {
    let s = setup();
    let source = TestRepo::new();
    source.write("a.txt", b"a\n");
    source.write("d/b.txt", b"b\n");
    source.commit("base");
    source.git(&["branch", "other"]);
    let plan = net_plan(&s.runner, None, NetRun::Clone, NetTarget::Address(GITHUB)).await;
    assert!(plan.sign_in);
    let parent = memegit_core::platform::canonical(s._dir.path()).unwrap();
    let dest = parent.join("copy");
    let local = source.path().to_str().unwrap().to_string();
    let cmd = plan.apply(GitCmd::new([
        "clone",
        "--progress",
        "--",
        local.as_str(),
        dest.to_str().unwrap(),
    ]));
    s.runner
        .run(&parent, cmd, clone_context(), &CancelToken::new())
        .await
        .unwrap();
    // Nothing checked out by the first run.
    assert!(!dest.join("a.txt").exists());
    check_out_cloned(&s.runner, &dest, clone_context(), &CancelToken::new())
        .await
        .unwrap();
    let normal = parent.join("normal");
    let status = std::process::Command::new("git")
        .args([
            "clone",
            "-q",
            "--",
            local.as_str(),
            normal.to_str().unwrap(),
        ])
        .env_clear()
        .envs(source.clean_env())
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(clone_state(&dest), clone_state(&normal));
    assert_eq!(std::fs::read(dest.join("d/b.txt")).unwrap(), b"b\n");
    // Both command lines are in the log.
    let logged: Vec<String> = s.oplog.list().into_iter().map(|e| e.command).collect();
    assert_eq!(logged.len(), 2, "{logged:?}");
    assert!(logged[0].contains(" clone --progress --no-checkout --no-recurse-submodules -- "));
    // `/dev/null` on Unix; on Windows an empty folder of the app's own.
    let hooks = format!(
        "core.hooksPath={}",
        memegit_core::platform::no_hooks_path().unwrap().display()
    );
    assert!(logged[0].contains(&hooks));
    assert_eq!(logged[1], "git reset --hard --quiet");
}

#[tokio::test(flavor = "current_thread")]
async fn a_clone_of_an_empty_repository_has_nothing_to_check_out() {
    let s = setup();
    let empty = TestRepo::new_bare();
    let parent = memegit_core::platform::canonical(s._dir.path()).unwrap();
    let dest = parent.join("copy");
    let status = std::process::Command::new("git")
        .args([
            "clone",
            "-q",
            "--no-checkout",
            "--",
            &empty.url(),
            dest.to_str().unwrap(),
        ])
        .env_clear()
        .envs(empty.clean_env())
        .output()
        .unwrap();
    assert!(status.status.success());
    check_out_cloned(&s.runner, &dest, clone_context(), &CancelToken::new())
        .await
        .unwrap();
    assert!(s.oplog.list().is_empty(), "no checkout ran");
}

#[tokio::test(flavor = "current_thread")]
async fn a_checkout_that_fails_says_the_repository_was_cloned_and_keeps_the_folder() {
    let s = setup();
    let source = TestRepo::new();
    source.write("a.txt", b"a\n");
    source.commit("base");
    let parent = memegit_core::platform::canonical(s._dir.path()).unwrap();
    let dest = parent.join("copy");
    let status = std::process::Command::new("git")
        .args([
            "clone",
            "-q",
            "--no-checkout",
            "--",
            source.path().to_str().unwrap(),
            dest.to_str().unwrap(),
        ])
        .env_clear()
        .envs(source.clean_env())
        .status()
        .unwrap();
    assert!(status.success());
    // Another Git process holds the index.
    std::fs::write(dest.join(".git/index.lock"), "").unwrap();
    let err = check_out_cloned(&s.runner, &dest, clone_context(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, memegit_core::ErrorKind::GitFailed);
    assert_eq!(
        err.message,
        format!(
            "The repository was cloned into {}, but its files could not be checked out.",
            dest.display()
        )
    );
    assert!(err.detail.unwrap_or_default().contains("index.lock"));
    assert!(err.log_entry.is_some());
    assert!(dest.join(".git").is_dir(), "the folder is kept");
}

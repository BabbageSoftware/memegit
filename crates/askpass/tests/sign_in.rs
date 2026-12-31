//! The GitHub sign-in answering Git's HTTPS question, end to end through the real helper:
//! Git started with an eligible plan asks once and gets the token from the hub, with no
//! dialog; no credential helper at any level is run; a program asking after that answer
//! gets nothing; a refused or unexpected question ends the run with the design's notice;
//! and the token's bytes (raw or in base64) reach no log line, error or event.
//!
//! No Git command here can reach a network host: Git's question is raised with
//! `git credential fill` (it contacts nothing), the push and the clone go to a local
//! folder, and the fetches that spend the answer first talk to a listener on 127.0.0.1 the
//! test starts; a remote's address reads as GitHub only while the plan is decided. Every
//! Git run has `GIT_ALLOW_PROTOCOL=file`, or `file:http` in a test with that listener. The
//! token is a made-up string. The environment of every run is built from nothing but
//! `PATH`, a `HOME` of the test's own and the isolation variables.

#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use common::{ALLOW_LOCAL_HTTP, TestRepo, file_http_server, write_executable};
use perseus_core::github::Secret;
use perseus_core::oplog::OpLog;
use perseus_core::platform::locate_git;
use perseus_core::prompt::{PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation};
use perseus_core::write::net::{NetPlan, NetRun, NetTarget, net_plan};
use perseus_core::write::runner::{PUSH_DENIED, Prompts, SIGN_IN_FAILED};
use perseus_core::write::{CancelToken, EnvSource, GitCmd, GitOutput, GitRunner};
use perseus_core::{CoreError, ErrorKind};

const HELPER: &str = env!("CARGO_BIN_EXE_perseus-askpass");
const QUIET: Duration = Duration::from_millis(300);

/// Made up; never a real token.
const TOKEN: &str = "gho_madeUpEndToEndToken0123456789ABCDEF";
const GITHUB: &str = "https://github.com/o/r";

/// What `git credential fill` is given: Git's own request for github.com's password.
const GITHUB_REQUEST: &[u8] = b"protocol=https\nhost=github.com\n\n";

struct Setup {
    repo: TestRepo,
    runner: Arc<GitRunner>,
    hub: Arc<PromptHub>,
    connected: Arc<AtomicBool>,
    events: Receiver<PromptEvent>,
    oplog: Arc<OpLog>,
    /// A folder of the test's own for scripts and what they write.
    work: PathBuf,
    _dir: tempfile::TempDir,
}

/// A repository whose `origin` reads `https://github.com/o/r`; a runner with the real
/// helper and a hub whose sign-in source gives the made-up token while `connected`; the
/// runner's environment also carries `extra`.
fn setup(extra: &[(&str, &str)]) -> Setup {
    let repo = TestRepo::new();
    repo.git(&["remote", "add", "origin", GITHUB]);
    let dir = tempfile::tempdir().unwrap();
    let work = perseus_core::platform::canonical(dir.path())
        .unwrap()
        .join("work");
    std::fs::create_dir(&work).unwrap();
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
    // Built from nothing: no `GIT_TRACE` or proxy of the developer's reaches a run.
    let mut env: HashMap<String, String> = repo.clean_env();
    env.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = Arc::new(GitRunner::new(
        locate_git().unwrap(),
        EnvSource::fixed(env),
        oplog.clone(),
        Some(HELPER.into()),
        Some(hub.clone()),
    ));
    Setup {
        repo,
        runner,
        hub,
        connected,
        events,
        oplog,
        work,
        _dir: dir,
    }
}

fn block_on<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(f)
}

fn context(operation: PromptOperation) -> PromptContext {
    PromptContext {
        op_id: Some("op-1".into()),
        operation,
        asker: PromptAsker::Repository {
            id: 1,
            name: "repo".into(),
        },
    }
}

/// `git credential fill` asking for github.com's password, its output (the credential)
/// kept out of the log, as a fetch's never holds it.
fn credential_fill(request: &[u8]) -> GitCmd {
    let mut cmd = GitCmd::new(["credential", "fill"]);
    cmd.stdin = Some(request.to_vec());
    cmd.log_output_as = Some("(the credential Git was given)".into());
    cmd
}

/// The standard base64 of `bytes`, for searching text for a token in an `Authorization`
/// header.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The forms of the token a leak would show: raw, in base64 alone, and as the base64 of
/// `x-access-token:TOKEN` an `Authorization: Basic` header carries (each without its
/// padding, so a shifted encoding inside longer text is found too).
fn token_forms() -> Vec<String> {
    let basic = format!("x-access-token:{TOKEN}");
    vec![
        TOKEN.to_string(),
        base64(TOKEN.as_bytes()).trim_end_matches('=').to_string(),
        base64(basic.as_bytes()).trim_end_matches('=').to_string(),
    ]
}

impl Setup {
    async fn plan(&self, run: NetRun) -> NetPlan {
        net_plan(
            &self.runner,
            Some(self.repo.path()),
            run,
            NetTarget::Remote("origin"),
        )
        .await
    }

    /// [`Setup::plan`] for a stand-in command (`git credential fill`, an alias) in place of
    /// the run's own: its settings, removals and mark, without the arguments that belong
    /// to `git fetch` only (`--no-recurse-submodules`).
    async fn stand_in(&self, run: NetRun) -> NetPlan {
        NetPlan {
            args: Vec::new(),
            ..self.plan(run).await
        }
    }

    /// Runs `cmd` in `dir` as a run of `operation` would be run.
    async fn run_in(
        &self,
        dir: &Path,
        cmd: GitCmd,
        operation: PromptOperation,
    ) -> Result<GitOutput, CoreError> {
        self.runner
            .run(dir, cmd, context(operation), &CancelToken::new())
            .await
    }

    fn events(&self) -> Vec<PromptEvent> {
        let mut out = Vec::new();
        while let Ok(e) = self.events.recv_timeout(QUIET) {
            out.push(e);
        }
        out
    }

    /// No prompt was shown and none is waiting.
    fn assert_no_dialog(&self) {
        let events = self.events();
        assert!(
            events
                .iter()
                .all(|e| !matches!(e, PromptEvent::Requested(_))),
            "{events:?}"
        );
        assert!(self.hub.pending().is_empty());
    }

    /// The token, in none of its forms, in the log or in `texts`.
    fn assert_nowhere(&self, texts: &[String]) {
        let mut seen: Vec<String> = texts.to_vec();
        for entry in self.oplog.list() {
            seen.push(entry.command);
            seen.push(entry.output);
        }
        for text in &seen {
            for form in token_forms() {
                assert!(!text.contains(&form), "the token ({form}) is in {text:?}");
            }
        }
    }

    /// A script in the work folder.
    fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.work.join(name);
        write_executable(&path, &format!("#!/bin/sh\n{body}\n"));
        // Git runs a configured program through `sh`, which reads `\` as an escape: on
        // Windows the path is given with `/`, which Windows takes too.
        if cfg!(windows) {
            return PathBuf::from(path.to_string_lossy().replace('\\', "/"));
        }
        path
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.work.join(name)).unwrap_or_default()
    }
}

#[test]
fn an_eligible_run_gets_the_token_as_the_answer_to_its_one_question_with_no_dialog() {
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    assert!(plan.sign_in);
    let out = block_on(s.run_in(
        s.repo.path(),
        plan.apply(credential_fill(GITHUB_REQUEST)),
        PromptOperation::Fetch,
    ))
    .unwrap();
    let credential = String::from_utf8(out.stdout).unwrap();
    assert!(
        credential.contains("username=x-access-token\n"),
        "{credential}"
    );
    assert!(
        credential.contains(&format!("password={TOKEN}\n")),
        "only Git's own output holds it"
    );
    assert!(!out.prompt_refused);
    s.assert_no_dialog();
    s.assert_nowhere(&[out.stderr]);
}

#[test]
fn a_recording_credential_helper_at_every_level_is_never_run() {
    let s = setup(&[]);
    // Decided on the clean repository: a local helper would make the run plain.
    let plan = block_on(s.stand_in(NetRun::Fetch));
    assert!(plan.sign_in);
    let calls = s.work.join("calls.log");
    let rec = s.script(
        "rec.sh",
        &format!("echo \"$0 $1\" >> '{}'", calls.display()),
    );
    let rec = rec.to_str().unwrap();
    // Global: plain, for the host, for the host with a path, by a wildcard.
    for key in [
        "credential.helper",
        "credential.https://github.com.helper",
        "credential.https://github.com/o/r.helper",
        "credential.https://*.com.helper",
    ] {
        s.repo.git(&["config", "--global", "--add", key, rec]);
    }
    s.repo.git(&[
        "config",
        "--global",
        "credential.https://github.com/o.useHttpPath",
        "true",
    ]);
    // Local, for the host, and in a file the local file includes.
    s.repo.git(&["config", "--add", "credential.helper", rec]);
    s.repo
        .git(&["config", "credential.https://github.com.helper", rec]);
    let included = s.work.join("included.cfg");
    std::fs::write(&included, format!("[credential]\n\thelper = {rec}\n")).unwrap();
    s.repo
        .git(&["config", "include.path", included.to_str().unwrap()]);
    // Per worktree, in a linked worktree where the run starts.
    s.repo.commit("base");
    s.repo.git(&["config", "extensions.worktreeConfig", "true"]);
    let linked = s.work.join("linked");
    s.repo
        .git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
    let status = std::process::Command::new("git")
        .args(["config", "--worktree", "credential.helper", rec])
        .current_dir(&linked)
        .env_clear()
        .envs(s.repo.clean_env())
        .status()
        .unwrap();
    assert!(status.success());
    // Each level is in force without the plan: Git runs every one of them.
    let mut without = credential_fill(GITHUB_REQUEST);
    without.extra_env = vec![("GIT_ASKPASS".to_string(), "/usr/bin/false".to_string())];
    without.prompts = Prompts::Refuse;
    let _ = block_on(s.run_in(&linked, without, PromptOperation::Fetch));
    let before = std::fs::read_to_string(&calls).unwrap();
    assert!(before.lines().count() >= 7, "{before}");
    std::fs::write(&calls, "").unwrap();

    // With the plan's settings; also one more set through configuration in the
    // environment that the run is given.
    let mut cmd = plan.apply(credential_fill(GITHUB_REQUEST));
    cmd.extra_env = vec![
        ("GIT_CONFIG_COUNT".into(), "1".into()),
        (
            "GIT_CONFIG_KEY_0".into(),
            "credential.https://github.com.helper".into(),
        ),
        ("GIT_CONFIG_VALUE_0".into(), rec.into()),
    ];
    let out = block_on(s.run_in(&linked, cmd, PromptOperation::Fetch)).unwrap();
    let credential = String::from_utf8(out.stdout).unwrap();
    assert!(
        credential.contains(&format!("password={TOKEN}\n")),
        "{credential}"
    );
    assert_eq!(std::fs::read_to_string(&calls).unwrap(), "", "a helper ran");
    s.assert_no_dialog();
}

#[test]
fn a_hook_asking_after_the_runs_one_answer_gets_nothing() {
    let s = setup(&[]);
    s.repo.commit("base");
    let plan = block_on(s.plan(NetRun::Push));
    assert!(plan.sign_in);
    // From here on the remote is a local folder: the push below can reach nothing else.
    let bare = TestRepo::new_bare();
    s.repo.git(&["remote", "set-url", "origin", &bare.url()]);
    let (first, second, code) = (
        s.work.join("first.txt"),
        s.work.join("second.txt"),
        s.work.join("code.txt"),
    );
    // Installed after the decision: with it in place the push would not be eligible
    // (`sign_in_plan.rs`). This checks the hub alone, should a program inside a sign-in run
    // ask anyway.
    // The hook first asks as Git's connection would (spending the run's one answer), then
    // runs the prompt helper itself with the exact question.
    s.repo.hook(
        "pre-push",
        &format!(
            "#!/bin/sh\nprintf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > '{}'\n\
             \"$GIT_ASKPASS\" \"Password for 'https://x-access-token@github.com': \" > '{}'\n\
             echo $? > '{}'\nexit 0\n",
            first.display(),
            second.display(),
            code.display()
        ),
    );
    let cmd = plan.apply(GitCmd::new([
        "push",
        "--porcelain",
        "--",
        "origin",
        "refs/heads/main:refs/heads/main",
    ]));
    let out = block_on(s.run_in(s.repo.path(), cmd, PromptOperation::Push)).unwrap();
    assert_eq!(out.code, 0);
    assert!(s.read("first.txt").contains(&format!("password={TOKEN}")));
    assert_eq!(s.read("second.txt"), "", "the hook got the token");
    assert_eq!(s.read("code.txt").trim(), "1");
    s.assert_no_dialog();
    s.assert_nowhere(&[out.stderr]);
}

#[test]
fn a_refused_or_unexpected_question_fails_the_run_with_the_notice_and_no_dialog() {
    // The sign-in gone between the decision and Git's question (a disconnect, a Keychain
    // that refuses).
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    assert!(plan.sign_in);
    s.connected.store(false, Ordering::SeqCst);
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(credential_fill(GITHUB_REQUEST)),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::SignInFailed);
    assert_eq!(err.message, SIGN_IN_FAILED);
    assert_eq!(
        err.message,
        "GitPerseus could not sign in to GitHub for this run. Connect again, or ask the \
         organisation to allow GitPerseus."
    );
    assert_eq!(err.detail, None, "nothing of Git's");
    assert!(err.log_entry.is_some());
    s.assert_no_dialog();

    // A question that is not the exact one: another host spelling.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(credential_fill(b"protocol=https\nhost=github.com.\n\n")),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::SignInFailed);
    s.assert_no_dialog();
    s.assert_nowhere(&[err.message, err.detail.unwrap_or_default()]);
}

#[test]
fn a_background_run_is_answered_silently_when_eligible_and_refused_as_today_when_plain() {
    let s = setup(&[]);
    // Background fetch sets its prompts to refused after the plan is applied.
    let mut cmd = block_on(s.stand_in(NetRun::Fetch)).apply(credential_fill(GITHUB_REQUEST));
    cmd.prompts = Prompts::Refuse;
    let out = block_on(s.run_in(s.repo.path(), cmd, PromptOperation::Fetch)).unwrap();
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains(&format!("password={TOKEN}\n"))
    );
    s.assert_no_dialog();

    s.connected.store(false, Ordering::SeqCst);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    assert!(!plan.sign_in);
    let mut cmd = plan.apply(credential_fill(GITHUB_REQUEST));
    cmd.prompts = Prompts::Refuse;
    let err = block_on(s.run_in(s.repo.path(), cmd, PromptOperation::Fetch)).unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    // No dialog and, from a background run, no notice either.
    assert!(s.events().is_empty());
}

#[test]
fn a_plain_run_still_asks_the_person() {
    let s = setup(&[]);
    s.connected.store(false, Ordering::SeqCst);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    assert!(!plan.sign_in);
    let runner = s.runner.clone();
    let dir = s.repo.path().to_path_buf();
    let mut cmd = plan.apply(credential_fill(GITHUB_REQUEST));
    cmd.args
        .splice(0..0, ["-c".to_string(), "credential.helper=".to_string()]);
    let run = std::thread::spawn(move || {
        block_on(runner.run(
            &dir,
            cmd,
            context(PromptOperation::Fetch),
            &CancelToken::new(),
        ))
    });
    let request = loop {
        match s
            .events
            .recv_timeout(Duration::from_secs(20))
            .expect("an event")
        {
            PromptEvent::Requested(r) => break r,
            PromptEvent::SignIn { .. } => continue,
            other => panic!("{other:?}"),
        }
    };
    assert!(
        request
            .text
            .starts_with("Username for 'https://github.com'"),
        "{}",
        request.text
    );
    s.hub.answer(request.prompt_id, None);
    let err = run.join().unwrap().unwrap_err();
    assert_eq!(err.kind, ErrorKind::PromptRefused);
}

#[test]
fn traces_injected_settings_and_key_logs_are_removed_and_the_token_is_in_no_environment() {
    let s = setup(&[
        ("GIT_TRACE", "1"),
        ("GIT_TRACE_CURL", "1"),
        ("GIT_TRACE2_EVENT", "1"),
        ("GIT_TRACE_REDACT", "0"),
        ("GIT_CURL_VERBOSE", "1"),
        ("GIT_SSL_NO_VERIFY", "1"),
        ("SSLKEYLOGFILE", "/tmp/perseus-never-written.keys"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "http.proxy"),
        ("GIT_CONFIG_VALUE_0", "http://127.0.0.1:9"),
        ("PERSEUS_SIGN_IN_TEST_KEPT", "yes"),
    ]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    assert!(plan.sign_in);
    let env_out = s.work.join("env.txt");
    let answer = s.work.join("answer.txt");
    // A shell alias, as a program inside the run: what it inherits, and Git's answer.
    let alias = format!(
        "alias.t=!env > '{}'; printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > '{}'",
        env_out.display(),
        answer.display()
    );
    let mut cmd = plan.apply(GitCmd::new(["-c", alias.as_str(), "t"]));
    cmd.ok_codes = vec![0];
    let out = block_on(s.run_in(s.repo.path(), cmd, PromptOperation::Fetch)).unwrap();
    let env = s.read("env.txt");
    for gone in [
        "GIT_TRACE=",
        "GIT_TRACE_CURL=",
        "GIT_TRACE_REDACT=",
        "GIT_CURL_VERBOSE=",
        "GIT_SSL_NO_VERIFY=",
        "SSLKEYLOGFILE=",
    ] {
        assert!(!env.lines().any(|l| l.starts_with(gone)), "{gone} kept");
    }
    // The injected setting (`http.proxy`) is gone: the only setting through the environment
    // is the runner's own `submodule.recurse=false`, numbered alone. Anything else fails.
    let mut settings: Vec<&str> = env
        .lines()
        .filter(|l| {
            ["GIT_CONFIG_COUNT=", "GIT_CONFIG_KEY_", "GIT_CONFIG_VALUE_"]
                .iter()
                .any(|p| l.starts_with(p))
        })
        .collect();
    settings.sort_unstable();
    assert_eq!(
        settings,
        [
            "GIT_CONFIG_COUNT=1",
            "GIT_CONFIG_KEY_0=submodule.recurse",
            "GIT_CONFIG_VALUE_0=false",
        ],
        "{env}"
    );
    assert!(!env.contains("http.proxy"), "{env}");
    assert!(!env.contains("127.0.0.1:9"), "{env}");
    // Trace2 is switched off by the runner for every run: present only as `0`.
    for off in ["GIT_TRACE2=", "GIT_TRACE2_EVENT=", "GIT_TRACE2_PERF="] {
        for line in env.lines().filter(|l| l.starts_with(off)) {
            assert_eq!(line, format!("{off}0"));
        }
    }
    assert!(env.contains("PERSEUS_SIGN_IN_TEST_KEPT=yes"));
    assert!(s.read("answer.txt").contains(&format!("password={TOKEN}")));
    // The run's environment, command line and output hold the token in no form.
    s.assert_nowhere(&[
        env,
        out.stderr,
        String::from_utf8_lossy(&out.stdout).into_owned(),
    ]);
    let events: Vec<String> = s.events().iter().map(|e| format!("{e:?}")).collect();
    s.assert_nowhere(&events);
    assert!(events.is_empty(), "{events:?}");
}

/// A stand-in for Git's transport: answered with the token (it asks Git's question through
/// `git credential fill`, unless `ask` is false), then prints `words` and fails as Git does.
fn failing_after(ask: bool, words: &str) -> GitCmd {
    let asking = if ask {
        "printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > /dev/null; "
    } else {
        ""
    };
    let alias = format!("alias.t=!f() {{ {asking}echo \"{words}\" >&2; exit 128; }}; f");
    GitCmd::new(["-c".to_string(), alias, "t".to_string()])
}

#[test]
fn a_token_github_refuses_after_the_answer_ends_with_the_notice_and_nothing_of_gits() {
    for words in [
        "fatal: Authentication failed for 'https://github.com/o/r/'",
        "fatal: unable to access 'https://github.com/o/r/': The requested URL returned error: 403",
    ] {
        let s = setup(&[]);
        let plan = block_on(s.stand_in(NetRun::Fetch));
        let err = block_on(s.run_in(
            s.repo.path(),
            plan.apply(failing_after(true, words)),
            PromptOperation::Fetch,
        ))
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::SignInFailed, "{words}");
        assert_eq!(err.message, SIGN_IN_FAILED);
        assert_eq!(err.detail, None, "nothing of Git's");
        assert!(err.log_entry.is_some());
        s.assert_no_dialog();
        s.assert_nowhere(&[err.message]);
    }

    // Answered, then any other failure: Git's own, as today.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(failing_after(
            true,
            "fatal: unable to access 'https://github.com/o/r/': Could not resolve host: github.com",
        )),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("Could not resolve host"),
        "{}",
        err.message
    );

    // Not answered (nothing asked): Git's words about authentication stay Git's.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(failing_after(
            false,
            "fatal: Authentication failed for 'https://github.com/o/r/'",
        )),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    // And a run that is not a sign-in run is never mapped.
    let err = block_on(s.run_in(
        s.repo.path(),
        failing_after(
            false,
            "fatal: Authentication failed for 'https://github.com/o/r/'",
        ),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    // The sign-in was not dropped on Git's word: the source still gives the token.
    assert!(s.connected.load(Ordering::SeqCst));
}

/// A stand-in for Git's transport that prints each of `lines` on standard error and fails
/// as Git does, after the run's question was answered with the token (when `ask`).
fn failing_after_lines(ask: bool, lines: &[&str]) -> GitCmd {
    let asking = if ask {
        "printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > /dev/null; "
    } else {
        ""
    };
    let printed: String = lines
        .iter()
        .map(|l| format!("echo \"{l}\" >&2; "))
        .collect();
    let alias = format!("alias.t=!f() {{ {asking}{printed}exit 128; }}; f");
    GitCmd::new(["-c".to_string(), alias, "t".to_string()])
}

/// What GitHub prints, through Git, when a signed-in account may not push to a repository.
const PERMISSION_DENIED: [&str; 2] = [
    "remote: Permission to o/r.git denied to someone.",
    "fatal: unable to access 'https://github.com/o/r/': The requested URL returned error: 403",
];

/// An answered push GitHub refuses for want of permission ends as `GitFailed` with the
/// app's sentence pointing to `Fork on GitHub…`, and nothing of Git's; any other 403 on an
/// answered run stays `SignInFailed`, and so does a fetch with the permission line.
#[test]
fn a_push_github_refuses_for_want_of_permission_points_to_a_fork_not_to_connecting() {
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Push));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(failing_after_lines(true, &PERMISSION_DENIED)),
        PromptOperation::Push,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(err.message, PUSH_DENIED);
    assert_eq!(
        PUSH_DENIED,
        "GitHub refused this push: your account cannot write to this repository. Fork it \
         with Fork on GitHub\u{2026} on the remote's menu, then push to your fork."
    );
    assert_eq!(err.detail, None, "nothing of Git's");
    assert!(err.log_entry.is_some());
    s.assert_no_dialog();
    s.assert_nowhere(&[err.message]);
    assert!(s.connected.load(Ordering::SeqCst));

    // A 403 without the permission line: an organisation that restricts apps.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Push));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(failing_after_lines(true, &PERMISSION_DENIED[1..])),
        PromptOperation::Push,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::SignInFailed, "{err:?}");
    assert_eq!(err.message, SIGN_IN_FAILED);

    // A fetch with the permission line stays as it was: the 403 makes it `SignInFailed`.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(failing_after_lines(true, &PERMISSION_DENIED)),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::SignInFailed, "{err:?}");
    assert_eq!(err.detail, None);

    // A push that was not answered: Git's own words, as today.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Push));
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(failing_after_lines(false, &PERMISSION_DENIED)),
        PromptOperation::Push,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_ne!(err.message, PUSH_DENIED);
}

/// An answered push that exits 1 (a hook, or the server, printed the words) is not a
/// refused credential: Git's own failure, not the sign-in notice.
#[test]
fn an_answered_push_exiting_1_with_the_words_in_a_hooks_line_is_not_a_refused_sign_in() {
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Push));
    let alias = "alias.t=!f() { printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > /dev/null; \
         echo 'remote: Authentication failed for the deploy step' >&2; \
         echo 'error: failed to push some refs' >&2; exit 1; }; f";
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(GitCmd::new(["-c", alias, "t"])),
        PromptOperation::Push,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_ne!(err.message, SIGN_IN_FAILED);
}

#[test]
fn a_later_question_refused_after_the_answer_leaves_a_failure_to_git() {
    // Answered, then a child's question refused, then a failure that is not GitHub
    // refusing the token: Git's own reason, not the sign-in notice.
    let s = setup(&[]);
    let plan = block_on(s.stand_in(NetRun::Fetch));
    let alias = "alias.t=!f() { printf 'protocol=https\\nhost=github.com\\n\\n' | git credential fill > /dev/null; \
         \"$GIT_ASKPASS\" \"Password for 'https://x-access-token@github.com': \" > /dev/null; \
         echo \"fatal: unable to access 'https://github.com/o/r/': Could not resolve host: github.com\" >&2; \
         exit 128; }; f";
    let err = block_on(s.run_in(
        s.repo.path(),
        plan.apply(GitCmd::new(["-c", alias, "t"])),
        PromptOperation::Fetch,
    ))
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        err.message.contains("Could not resolve host"),
        "{}",
        err.message
    );
    s.assert_no_dialog();
    s.assert_nowhere(&[err.message, err.detail.unwrap_or_default()]);
}

/// Which of the eligible fetch's two layers against a program its own run starts are kept.
#[derive(Clone, Copy)]
struct Layers {
    /// `http.proactiveAuth=basic` (and its address-specific copies): the transport asks
    /// first, so the run's one answer is spent before any program can ask.
    spend_first: bool,
    /// `maintenance.auto=false`, `gc.auto=0`: no gc, so no program gc runs.
    no_maintenance: bool,
}

/// What a fetch with the plan's settings, less the layers `layers` drops, did: one line per
/// time the repository's `gc.recentObjectsHook` asked the prompt helper the expected
/// question (`GOT` when it was answered, `NOTHING` when not; never the answer itself),
/// and the listener's request lines.
struct C1Outcome {
    asked: Vec<String>,
    requests: Vec<String>,
}

/// The reviewer's route: the plan is decided for `https://github.com/o/r` on a clean
/// repository; then the repository's own configuration names a program gc runs
/// (`gc.recentObjectsHook`, made due with `gc.auto=1`, `gc.autoPackLimit=1`,
/// `gc.pruneExpire`, extra packs and an unreachable object, run in the foreground), and the
/// fetch goes to a listener on 127.0.0.1 that never asks for credentials (a public
/// repository). The hub expects the question Git asks of that listener, which the program
/// asks too, as the exact question.
fn c1_fetch(layers: Layers) -> C1Outcome {
    let s = setup(&[ALLOW_LOCAL_HTTP]);
    s.repo.commit("base");
    let mut plan = block_on(s.plan(NetRun::Fetch));
    assert!(plan.sign_in);
    plan.config.retain(|(key, _)| {
        (layers.spend_first || !key.ends_with("proactiveAuth"))
            && (layers.no_maintenance || (key != "maintenance.auto" && key != "gc.auto"))
    });

    // What the listener serves: a commit the repository does not have yet.
    let upstream = TestRepo::new();
    upstream.write("new.txt", b"new\n");
    upstream.commit("new");
    let bare = TestRepo::new_bare();
    upstream.git(&["push", "-q", &bare.url(), "main:main"]);
    bare.git(&["update-server-info"]);
    let (port, requests) = file_http_server(bare.path());
    let listener = format!("http://127.0.0.1:{port}");
    let question = format!("Password for 'http://x-access-token@127.0.0.1:{port}': ");
    s.hub.expect_sign_in_question_for_tests(question.as_bytes());

    // From here on the repository's own configuration names the program.
    let result = s.work.join("asked.txt");
    let hook = s.script(
        "hook.sh",
        &format!(
            "if \"$GIT_ASKPASS\" \"{question}\" | grep -q .; then echo GOT; else echo NOTHING; fi >> '{}'",
            result.display()
        ),
    );
    for (key, value) in [
        ("gc.recentObjectsHook", hook.to_str().unwrap()),
        ("maintenance.strategy", "gc"),
        ("gc.auto", "1"),
        ("gc.autoPackLimit", "1"),
        ("gc.pruneExpire", "1.second.ago"),
        ("gc.autoDetach", "false"),
        ("maintenance.autoDetach", "false"),
    ] {
        s.repo.git(&["config", key, value]);
    }
    for i in 0..2 {
        s.repo.commit(&format!("pack {i}"));
        s.repo.git(&["repack", "-q"]);
    }
    s.repo
        .git_with_stdin(&["hash-object", "-w", "--stdin"], b"unreachable\n");
    std::thread::sleep(Duration::from_millis(1500));

    let username = format!("credential.{listener}.username=x-access-token");
    let cmd = plan.apply(GitCmd::new([
        "-c",
        username.as_str(),
        "fetch",
        "--",
        listener.as_str(),
        "+refs/heads/main:refs/remotes/up/main",
    ]));
    let out = block_on(s.run_in(s.repo.path(), cmd, PromptOperation::Fetch)).unwrap();
    assert_eq!(out.code, 0);
    assert!(
        !s.repo
            .git(&["rev-parse", "refs/remotes/up/main"])
            .is_empty()
    );
    s.assert_no_dialog();
    s.assert_nowhere(&[out.stderr, s.read("asked.txt")]);
    let requests = requests.lock().unwrap().clone();
    C1Outcome {
        asked: s.read("asked.txt").lines().map(String::from).collect(),
        requests,
    }
}

#[test]
fn a_program_the_repository_names_for_gc_gets_nothing_from_an_eligible_fetch() {
    let out = c1_fetch(Layers {
        spend_first: true,
        no_maintenance: true,
    });
    // No gc ran, so the program never ran; and the answer was spent before the first
    // request, which carried it.
    assert!(out.asked.is_empty(), "{:?}", out.asked);
    assert!(
        out.requests[0].ends_with("auth=Basic"),
        "{:?}",
        out.requests
    );
}

#[test]
fn without_maintenance_off_the_program_runs_and_still_gets_nothing_the_answer_was_spent() {
    let out = c1_fetch(Layers {
        spend_first: true,
        no_maintenance: false,
    });
    assert!(!out.asked.is_empty(), "the program did not run");
    assert!(out.asked.iter().all(|a| a == "NOTHING"), "{:?}", out.asked);
    assert!(
        out.requests[0].ends_with("auth=Basic"),
        "{:?}",
        out.requests
    );
}

#[test]
fn without_spending_first_the_program_never_runs_because_no_gc_runs() {
    let out = c1_fetch(Layers {
        spend_first: false,
        no_maintenance: true,
    });
    assert!(out.asked.is_empty(), "{:?}", out.asked);
    // The listener never asked, so nothing was sent.
    assert!(
        out.requests.iter().all(|r| r.ends_with("auth=none")),
        "{:?}",
        out.requests
    );
}

#[test]
fn without_either_layer_the_program_would_get_the_answer() {
    // The control: the route the two layers close. The program learns only that it was
    // answered; what it was given is never written.
    let out = c1_fetch(Layers {
        spend_first: false,
        no_maintenance: false,
    });
    assert_eq!(
        out.asked.first().map(String::as_str),
        Some("GOT"),
        "{:?}",
        out.asked
    );
}

#[test]
fn an_eligible_clone_through_clone_with_start_is_two_runs_and_equals_a_normal_clone() {
    let s = setup(&[]);
    let upstream = TestRepo::new();
    upstream.write("a.txt", b"a\n");
    upstream.write("dir/b.txt", b"b\n");
    upstream.commit("one");
    let bare = TestRepo::new_bare();
    upstream.git(&["push", "-q", &bare.url(), "main:main"]);
    // The seam: the local folder's address passes the address check, so the clone's plan
    // is the eligible one (two runs), against a local folder only.
    s.runner.force_sign_in_for_tests();
    let plan = block_on(net_plan(
        &s.runner,
        None,
        NetRun::Clone,
        NetTarget::Address(&bare.url()),
    ));
    assert!(plan.sign_in);
    assert!(plan.args.contains(&"--no-checkout".to_string()));

    let dest = s.work.join("signed-in");
    block_on(perseus_core::write::remote_ops::clone_with_start(
        &s.runner,
        &bare.url(),
        &dest,
        Some("op-clone"),
        |_| {},
        |_| {},
        &CancelToken::new(),
    ))
    .unwrap();
    let runs: Vec<String> = s.oplog.list().into_iter().map(|e| e.command).collect();
    let clone_runs: Vec<&String> = runs.iter().filter(|c| c.contains(" clone ")).collect();
    assert_eq!(clone_runs.len(), 1, "{runs:?}");
    assert!(clone_runs[0].contains("--no-checkout"), "{runs:?}");
    assert!(
        runs.iter().any(|c| c.contains("reset --hard --quiet")),
        "{runs:?}"
    );

    // A normal clone, by Git alone, for comparison.
    let normal = s.work.join("normal");
    let status = std::process::Command::new("git")
        .args(["clone", "-q", &bare.url(), normal.to_str().unwrap()])
        .env_clear()
        .envs(s.repo.clean_env())
        .status()
        .unwrap();
    assert!(status.success());
    let state = |dir: &Path| -> Vec<String> {
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(dir)
                .env_clear()
                .envs(s.repo.clean_env())
                .output()
                .unwrap();
            String::from_utf8(out.stdout).unwrap()
        };
        vec![
            git(&["symbolic-ref", "HEAD"]),
            git(&["for-each-ref", "--format=%(refname) %(objectname)"]),
            git(&["ls-files", "-s"]),
            git(&["status", "--porcelain", "--ignored"]),
            git(&["config", "--get-regexp", "^(remote|branch)\\."]),
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            std::fs::read_to_string(dir.join("dir/b.txt")).unwrap(),
        ]
    };
    let signed = state(&dest);
    assert_eq!(signed, state(&normal));
    assert_eq!(signed[3], "", "the checkout is clean");
}

/// A repository writer over the setup's runner (the real helper, the hub).
fn writer(s: &Setup) -> perseus_core::write::RepoWriter {
    perseus_core::write::RepoWriter::new(s.repo.repo(), s.runner.clone(), 1)
}

/// Runs `job` on a thread of its own while this one answers every dialog it raises with
/// nothing (as a person cancelling would); returns its result and the dialogs' texts.
fn answering_dialogs<T: Send + 'static>(
    s: &Setup,
    job: impl FnOnce() -> T + Send + 'static,
) -> (T, Vec<String>) {
    let handle = std::thread::spawn(job);
    let mut dialogs = Vec::new();
    while !handle.is_finished() {
        if let Ok(PromptEvent::Requested(r)) = s.events.recv_timeout(Duration::from_millis(50)) {
            dialogs.push(r.text.clone());
            s.hub.answer(r.prompt_id, None);
        }
    }
    (handle.join().unwrap(), dialogs)
}

/// A program of the repository's own that asks the prompt helper `question` and appends
/// `<name> GOT` or `<name> NOTHING` to `asked.txt` (never what it was given).
fn asking(s: &Setup, name: &str, question: &str) -> String {
    let result = s.work.join("asked.txt");
    format!(
        "#!/bin/sh\nif \"$GIT_ASKPASS\" \"{question}\" | grep -q .; then echo '{name} GOT'; \
         else echo '{name} NOTHING'; fi >> '{}'\n",
        result.display()
    )
}

/// A pull whose fetch the sign-in answered (spent first, as Git asks a listener on
/// 127.0.0.1 that never asks; the address passes through the test seam), then whose merge
/// or rebase half runs the repository's own programs. Each asks the exact question; returns
/// what each got and the dialogs raised.
fn pull_with_programs(
    mode: perseus_core::write::remote_ops::PullMode,
) -> (Vec<String>, Vec<String>) {
    let s = setup(&[ALLOW_LOCAL_HTTP]);
    s.runner.force_sign_in_for_tests();
    s.repo.write(".gitattributes", b"f.txt merge=probe\n");
    s.repo.write("f.txt", b"base\n");
    s.repo.commit("base");
    let bare = TestRepo::new_bare();
    s.repo.git(&["push", "-q", &bare.url(), "main:main"]);
    // Upstream moves on, with f.txt changed and a file of its own.
    let upstream = TestRepo::new();
    upstream.git(&["pull", "-q", &bare.url(), "main"]);
    upstream.write("f.txt", b"theirs\n");
    upstream.write("u.txt", b"u\n");
    upstream.commit("theirs");
    upstream.git(&["push", "-q", &bare.url(), "main:main"]);
    bare.git(&["update-server-info"]);
    // The local branch moves on too (f.txt changed for the merge, g.txt for the rebase).
    let ours: &[u8] = if mode == perseus_core::write::remote_ops::PullMode::Rebase {
        b"base\n"
    } else {
        b"ours\n"
    };
    s.repo.write("f.txt", ours);
    s.repo.write("g.txt", b"g\n");
    s.repo.commit("ours");

    let (port, requests) = file_http_server(bare.path());
    let listener = format!("http://127.0.0.1:{port}/");
    let question = format!("Password for 'http://x-access-token@127.0.0.1:{port}': ");
    s.hub.expect_sign_in_question_for_tests(question.as_bytes());
    s.repo.git(&["remote", "set-url", "origin", &listener]);
    s.repo.git(&["config", "branch.main.remote", "origin"]);
    s.repo
        .git(&["config", "branch.main.merge", "refs/heads/main"]);
    // The person's own setting (global, honoured), so Git's question is the expected one.
    s.repo.git(&[
        "config",
        "--global",
        &format!("credential.http://127.0.0.1:{port}.username"),
        "x-access-token",
    ]);
    // The repository's own programs for the merge or rebase half.
    for hook in ["post-merge", "post-rewrite", "post-checkout"] {
        s.repo.hook(hook, &asking(&s, hook, &question));
    }
    let driver = s.script("driver.sh", &asking(&s, "merge-driver", &question)[10..]);
    s.repo.git(&[
        "config",
        "merge.probe.driver",
        &format!("{} %A", driver.display()),
    ]);

    let w = writer(&s);
    let (result, dialogs) = answering_dialogs(&s, move || {
        block_on(w.pull(Some("op-pull"), mode, |_| {}, &CancelToken::new()))
    });
    result.unwrap();
    // The fetch was the sign-in run, and its answer was spent at its first request.
    let requests = requests.lock().unwrap().clone();
    assert!(requests[0].ends_with("auth=Basic"), "{requests:?}");
    s.assert_nowhere(&[s.read("asked.txt")]);
    let asked = s.read("asked.txt").lines().map(String::from).collect();
    (asked, dialogs)
}

#[test]
fn a_merge_after_a_signed_in_fetch_gives_its_programs_nothing() {
    let (asked, dialogs) =
        pull_with_programs(perseus_core::write::remote_ops::PullMode::FfIfPossible);
    // The merge driver and post-merge ran, in the plain merge run: each asked, and each was
    // the person's own question (a dialog, answered with nothing here), never the token.
    for name in ["merge-driver", "post-merge"] {
        assert!(asked.contains(&format!("{name} NOTHING")), "{asked:?}");
    }
    assert!(asked.iter().all(|a| a.ends_with(" NOTHING")), "{asked:?}");
    // Plain prompts of the merge run, answered with nothing (once one is refused, the run's
    // later ones are refused without a dialog, as today).
    assert!(
        !dialogs.is_empty() && dialogs.len() <= asked.len(),
        "{dialogs:?}"
    );
    eprintln!("asked: {asked:?}");
}

#[test]
fn a_rebase_after_a_signed_in_fetch_gives_its_programs_nothing() {
    let (asked, dialogs) = pull_with_programs(perseus_core::write::remote_ops::PullMode::Rebase);
    for name in ["post-checkout", "post-rewrite"] {
        assert!(asked.contains(&format!("{name} NOTHING")), "{asked:?}");
    }
    assert!(asked.iter().all(|a| a.ends_with(" NOTHING")), "{asked:?}");
    // Plain prompts of the merge run, answered with nothing (once one is refused, the run's
    // later ones are refused without a dialog, as today).
    assert!(
        !dialogs.is_empty() && dialogs.len() <= asked.len(),
        "{dialogs:?}"
    );
    eprintln!("asked: {asked:?}");
}

/// Three remotes for a fetch of every remote, through the test seam: `broken` (a folder
/// that is not there: Git fails in its own words), `good` (a local folder) and `signin` (a
/// listener on 127.0.0.1 whose question the hub does not expect, so the sign-in run fails
/// as `SignInFailed`).
fn three_remotes(s: &Setup) {
    s.runner.force_sign_in_for_tests();
    s.hub
        .expect_sign_in_question_for_tests(b"not the question Git asks");
    s.repo.commit("base");
    s.repo.git(&["remote", "remove", "origin"]);
    let bare = TestRepo::new_bare();
    s.repo.git(&["push", "-q", &bare.url(), "main:main"]);
    bare.git(&["update-server-info"]);
    let (port, _) = file_http_server(bare.path());
    s.repo.git(&["remote", "add", "good", &bare.url()]);
    s.repo.git(&[
        "remote",
        "add",
        "signin",
        &format!("http://127.0.0.1:{port}/"),
    ]);
    s.repo.git(&[
        "remote",
        "add",
        "broken",
        "file:///nonexistent/perseus/none.git",
    ]);
    std::mem::forget(bare);
}

#[test]
fn fetch_all_with_a_sign_in_failure_is_sign_in_failed_and_names_every_remote_that_failed() {
    let s = setup(&[ALLOW_LOCAL_HTTP]);
    three_remotes(&s);
    let w = writer(&s);
    let (result, dialogs) = answering_dialogs(&s, move || {
        block_on(w.fetch_all(Some("op-all"), |_| {}, &CancelToken::new()))
    });
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::SignInFailed, "{err:?}");
    assert_eq!(
        err.message,
        format!("{SIGN_IN_FAILED} Could not fetch broken and signin.")
    );
    assert!(err.log_entry.is_some());
    // The other remote's words stay in the detail; nothing of Git's for the sign-in.
    let detail = err.detail.clone().unwrap_or_default();
    assert!(detail.contains("broken: "), "{detail}");
    assert!(
        detail.contains(&format!("signin: {SIGN_IN_FAILED}")),
        "{detail}"
    );
    assert!(!detail.contains("127.0.0.1"), "{detail}");
    assert!(!detail.contains("Password"), "{detail}");
    assert!(dialogs.is_empty(), "{dialogs:?}");
    s.assert_nowhere(&[err.message, detail]);
    // `good` was fetched all the same.
    assert!(
        !s.repo
            .git(&["rev-parse", "refs/remotes/good/main"])
            .is_empty()
    );
}

#[test]
fn auto_fetch_of_several_remotes_is_one_failure_with_the_sign_in_kind_and_no_dialog() {
    let s = setup(&[ALLOW_LOCAL_HTTP]);
    three_remotes(&s);
    let w = writer(&s);
    let outcome = block_on(w.background_fetch(None, &CancelToken::new()));
    let perseus_core::write::background_fetch::BackgroundFetch::Failed(err) = outcome else {
        panic!("{outcome:?}");
    };
    // `broken` failed first; the one failure the streak gets is the sign-in's, so its
    // notice offers `Connect…`.
    assert_eq!(err.kind, ErrorKind::SignInFailed, "{err:?}");
    assert_eq!(err.message, SIGN_IN_FAILED);
    assert_eq!(err.detail, None);
    assert!(err.log_entry.is_some());
    // No dialog, no notice event: a background run raises neither.
    let events = s.events();
    assert!(events.is_empty(), "{events:?}");
    assert!(s.hub.pending().is_empty());
}

#[test]
fn one_fetch_of_several_remotes_raises_each_notice_once_per_repository() {
    let s = setup(&[]);
    s.runner.force_sign_in_for_tests();
    s.connected.store(false, Ordering::SeqCst);
    s.repo.commit("base");
    s.repo.git(&["remote", "remove", "origin"]);
    let bare = TestRepo::new_bare();
    s.repo.git(&["push", "-q", &bare.url(), "main:main"]);
    for name in ["one", "two", "three"] {
        s.repo.git(&["remote", "add", name, &bare.url()]);
    }
    let w = writer(&s);
    for _ in 0..2 {
        block_on(w.fetch_all(Some("op-all"), |_| {}, &CancelToken::new())).unwrap();
    }
    let notices: Vec<PromptEvent> = s
        .events()
        .into_iter()
        .filter(|e| matches!(e, PromptEvent::SignIn { .. }))
        .collect();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        matches!(
            &notices[0],
            PromptEvent::SignIn {
                notice: perseus_core::prompt::SignInNotice::NotConnected,
                ..
            }
        ),
        "{notices:?}"
    );
}

/// A bare repository holding `main` and a pull request's head at `refs/pull/7/head`, and
/// the setup's repository with `main`.
fn with_pull_head(s: &Setup) -> TestRepo {
    s.repo.commit("base");
    let bare = TestRepo::new_bare();
    s.repo.git(&["push", "-q", &bare.url(), "main:main"]);
    s.repo.git(&["switch", "-q", "-c", "theirs"]);
    s.repo.commit("from a fork");
    s.repo
        .git(&["push", "-q", &bare.url(), "theirs:refs/pull/7/head"]);
    s.repo.git(&["switch", "-q", "main"]);
    s.repo.git(&["branch", "-q", "-D", "theirs"]);
    bare
}

fn pr_fetch_head(s: &Setup) -> Result<(), CoreError> {
    block_on(writer(s).pr_fetch(
        Some("op-pr"),
        "origin",
        perseus_core::write::pull_ops::PrFetch::Head(7),
        |_| {},
        &CancelToken::new(),
    ))
}

/// The logged command of the one `fetch` run.
fn fetch_line(s: &Setup) -> String {
    let fetches: Vec<String> = s
        .oplog
        .list()
        .into_iter()
        .map(|e| e.command)
        .filter(|c| c.contains(" fetch "))
        .collect();
    assert_eq!(fetches.len(), 1, "{fetches:?}");
    fetches[0].clone()
}

#[test]
fn a_pull_requests_head_is_fetched_through_the_plan() {
    let s = setup(&[]);
    let bare = with_pull_head(&s);
    s.repo.git(&["remote", "set-url", "origin", &bare.url()]);
    // The seam: the local folder passes the address check, so every other condition
    // decides, as for `https://github.com/O/R`.
    s.runner.force_sign_in_for_tests();
    pr_fetch_head(&s).unwrap();
    let line = fetch_line(&s);
    // `/dev/null` on Unix; on Windows an empty folder of the app's own.
    let hooks = format!(
        "core.hooksPath={}",
        perseus_core::platform::no_hooks_path().unwrap().display()
    );
    for setting in [
        "credential.helper=",
        "http.proactiveAuth=basic",
        hooks.as_str(),
        "maintenance.auto=false",
    ] {
        assert!(line.contains(setting), "{setting}: {line}");
    }
    // The plan's argument before `--`, the app's refspec after it.
    assert!(
        line.ends_with(
            "fetch --progress --no-recurse-submodules -- origin refs/pull/7/head:refs/heads/pr/7"
        ),
        "{line}"
    );
    assert!(!s.repo.git(&["rev-parse", "refs/heads/pr/7"]).is_empty());
    s.assert_no_dialog();

    // Condition 3 applies to it too: a setting of the repository's own keeps it plain.
    let t = setup(&[]);
    let bare = with_pull_head(&t);
    t.repo.git(&["remote", "set-url", "origin", &bare.url()]);
    t.repo
        .git(&["config", "http.sslCAInfo", "/nonexistent/ca.pem"]);
    t.runner.force_sign_in_for_tests();
    pr_fetch_head(&t).unwrap();
    assert!(!fetch_line(&t).contains("credential.helper="));
}

#[test]
fn the_pull_panels_insteadof_fixture_is_a_plain_run_with_no_notice() {
    // P's fixture: `origin` reads as GitHub, and the repository's own configuration
    // rewrites that address to a local folder. Git uses the folder, so the sign-in is not
    // for this run (the rewritten address is not GitHub's, and a rewrite of the
    // repository's own blocks it anyway): plain, and no notice.
    let s = setup(&[]);
    let bare = with_pull_head(&s);
    s.repo
        .git(&["remote", "set-url", "origin", "https://github.com/o/r.git"]);
    s.repo.git(&[
        "config",
        &format!("url.{}.insteadOf", bare.path().display()),
        "https://github.com/o/r.git",
    ]);
    let plan = block_on(s.plan(NetRun::Fetch));
    assert_eq!(plan, NetPlan::default());
    pr_fetch_head(&s).unwrap();
    assert!(!fetch_line(&s).contains("credential.helper="));
    assert!(!s.repo.git(&["rev-parse", "refs/heads/pr/7"]).is_empty());
    assert!(s.events().is_empty());
}

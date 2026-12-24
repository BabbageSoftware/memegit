//! The GitHub sign-in answering Git's HTTPS question, end to end through the real helper:
//! Git started with an eligible plan asks once and gets the token from the hub, with no
//! dialog; no credential helper at any level is run; a program asking after that answer
//! gets nothing; a refused or unexpected question ends the run with the design's notice;
//! and the token's bytes (raw or in base64) reach no log line, error or event.
//!
//! No Git command here can reach a network host: Git's question is raised with
//! `git credential fill` (it contacts nothing) and the push goes to a local folder; a
//! remote's address reads as GitHub only while the plan is decided. Every Git run has
//! `GIT_ALLOW_PROTOCOL=file`. The token is a made-up string.

#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use common::{TestRepo, write_executable};
use memegit_core::github::Secret;
use memegit_core::oplog::OpLog;
use memegit_core::platform::locate_git;
use memegit_core::prompt::{PromptAsker, PromptContext, PromptEvent, PromptHub, PromptOperation};
use memegit_core::write::net::{NetPlan, NetRun, NetTarget, net_plan};
use memegit_core::write::runner::{Prompts, SIGN_IN_FAILED};
use memegit_core::write::{CancelToken, EnvSource, GitCmd, GitOutput, GitRunner};
use memegit_core::{CoreError, ErrorKind};

const HELPER: &str = env!("CARGO_BIN_EXE_memegit-askpass");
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
    let work = dir.path().canonicalize().unwrap().join("work");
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
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.extend(repo.isolation_env());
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
        .envs(s.repo.isolation_env())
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
        "memegit could not sign in to GitHub for this run. Connect again, or ask the \
         organisation to allow memegit."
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
        ("SSLKEYLOGFILE", "/tmp/memegit-never-written.keys"),
        ("GIT_CONFIG_COUNT", "1"),
        ("GIT_CONFIG_KEY_0", "http.proxy"),
        ("GIT_CONFIG_VALUE_0", "http://127.0.0.1:9"),
        ("MEMEGIT_SIGN_IN_TEST_KEPT", "yes"),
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
        "GIT_TRACE2_EVENT=",
        "GIT_TRACE_REDACT=",
        "GIT_CURL_VERBOSE=",
        "GIT_SSL_NO_VERIFY=",
        "SSLKEYLOGFILE=",
        "GIT_CONFIG_COUNT=",
        "GIT_CONFIG_KEY_0=",
        "GIT_CONFIG_VALUE_0=",
    ] {
        assert!(!env.lines().any(|l| l.starts_with(gone)), "{gone} kept");
    }
    assert!(env.contains("MEMEGIT_SIGN_IN_TEST_KEPT=yes"));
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

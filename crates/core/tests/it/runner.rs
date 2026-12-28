//! The Git runner and the write queue. Among them: the environment each Git process gets
//! (what is removed, what is kept), redaction of output and of the log, large input and
//! output, a cancel that ends a command with the processes it started, one write at a time
//! per repository, the login shell's environment, and prompts refused or asked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::common::{TestRepo, write_executable};
use perseus_core::ErrorKind;
use perseus_core::oplog::{OpLog, OpLogEntry};
use perseus_core::platform::{self, locate_git};
use perseus_core::write::{CancelToken, EnvSource, GitCmd, GitRunner, RepoWriter, cancellable};

/// A test repository with a writer whose children see the test process's environment
/// plus the variables that isolate Git from the user's config.
struct Setup {
    repo: TestRepo,
    oplog: Arc<OpLog>,
    added: Arc<AtomicUsize>,
    writer: RepoWriter,
}

fn setup() -> Setup {
    let repo = TestRepo::new();
    let env = EnvSource::fixed(isolated_env(&repo));
    setup_with(repo, env, None)
}

fn setup_with(repo: TestRepo, env: EnvSource, askpass: Option<PathBuf>) -> Setup {
    let added = Arc::new(AtomicUsize::new(0));
    let counter = added.clone();
    let oplog = Arc::new(OpLog::new(move |_: &OpLogEntry| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let runner = GitRunner::new(locate_git().unwrap(), env, oplog.clone(), askpass, None);
    let writer = RepoWriter::new(repo.repo(), Arc::new(runner), 1);
    Setup {
        repo,
        oplog,
        added,
        writer,
    }
}

fn isolated_env(repo: &TestRepo) -> HashMap<String, String> {
    repo.clean_env()
}

fn cmd(args: &[&str]) -> GitCmd {
    GitCmd::new(args.iter().copied())
}

fn parse_env(stdout: &[u8]) -> HashMap<String, String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// True while a process with `pid` exists and is not a zombie.
fn alive(pid: &str) -> bool {
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    out.status.success() && !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

async fn wait_for_file(path: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && text.ends_with('\n')
        {
            return text.trim().to_string();
        }
        assert!(
            Instant::now() < deadline,
            "{} never appeared",
            path.display()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn runs_git_and_captures_stdout_stderr_and_code() {
    let s = setup();
    let out = s
        .writer
        .run(cmd(&["-c", "alias.both=!echo out; echo err >&2", "both"]))
        .await
        .unwrap();
    assert_eq!(out.code, 0);
    assert_eq!(out.stdout, b"out\n");
    assert_eq!(out.stderr.trim(), "err");
}

#[tokio::test]
async fn sets_every_required_environment_variable() {
    let s = setup();
    let out = s
        .writer
        .run(cmd(&["-c", "alias.e=!env", "e"]))
        .await
        .unwrap();
    let env = parse_env(&out.stdout);
    let no_answer = platform::no_answer_program();
    let no_answer = no_answer.to_str().unwrap();
    for (key, value) in [
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_ASKPASS", no_answer),
        ("SSH_ASKPASS", no_answer),
        ("SSH_ASKPASS_REQUIRE", "force"),
        ("GIT_EDITOR", "true"),
        ("GIT_SEQUENCE_EDITOR", "true"),
        ("GIT_MERGE_AUTOEDIT", "no"),
        ("LC_MESSAGES", "C"),
    ] {
        assert_eq!(env.get(key).map(String::as_str), Some(value), "{key}");
    }

    let repo = TestRepo::new();
    let env = EnvSource::fixed(isolated_env(&repo));
    let s = setup_with(repo, env, Some(PathBuf::from("/opt/askpass-helper")));
    let out = s
        .writer
        .run(cmd(&["-c", "alias.e=!env", "e"]))
        .await
        .unwrap();
    let env = parse_env(&out.stdout);
    assert_eq!(env["GIT_ASKPASS"], "/opt/askpass-helper");
    assert_eq!(env["SSH_ASKPASS"], "/opt/askpass-helper");
}

#[tokio::test]
async fn variables_a_command_names_to_remove_are_not_inherited_but_its_own_are_kept() {
    let repo = TestRepo::new();
    let mut env = isolated_env(&repo);
    env.insert("PERSEUS_TEST_GONE".into(), "1".into());
    env.insert("PERSEUS_TEST_KEPT".into(), "1".into());
    // Inherited too, but the runner and the command set their own values.
    env.insert("GIT_TERMINAL_PROMPT".into(), "1".into());
    env.insert("GIT_ASKPASS".into(), "/inherited/askpass".into());
    env.insert("PERSEUS_TEST_OWN".into(), "inherited".into());
    let s = setup_with(
        repo,
        EnvSource::fixed(env),
        Some(PathBuf::from("/opt/askpass-helper")),
    );
    let mut removing = cmd(&["-c", "alias.e=!env", "e"]);
    removing.extra_env = vec![("PERSEUS_TEST_OWN".into(), "set".into())];
    removing.env_remove = [
        "PERSEUS_TEST_GONE",
        "GIT_TERMINAL_PROMPT",
        "GIT_ASKPASS",
        "PERSEUS_TEST_OWN",
    ]
    .map(String::from)
    .to_vec();
    let out = s.writer.run(removing).await.unwrap();
    let env = parse_env(&out.stdout);
    assert!(!env.contains_key("PERSEUS_TEST_GONE"));
    assert_eq!(env["PERSEUS_TEST_KEPT"], "1");
    // What the app sets for the run survives a removal of the same name.
    assert_eq!(env["GIT_TERMINAL_PROMPT"], "0");
    assert_eq!(env["GIT_ASKPASS"], "/opt/askpass-helper");
    assert_eq!(env["PERSEUS_TEST_OWN"], "set");
}

#[tokio::test]
async fn variables_git_sets_for_its_children_are_removed_and_profile_settings_kept() {
    let repo = TestRepo::new();
    let mut env = isolated_env(&repo);
    // As if GitPerseus were started from inside a Git hook or alias.
    env.insert("GIT_CONFIG_PARAMETERS".into(), "inherited-bogus".into());
    env.insert("GIT_EXEC_PATH".into(), "/nowhere/libexec".into());
    env.insert("GIT_QUARANTINE_PATH".into(), "/nowhere/quarantine".into());
    env.insert("GIT_PREFIX".into(), "inherited/prefix/".into());
    env.insert("GIT_REFLOG_ACTION".into(), "inherited-action".into());
    // Set on purpose in a shell profile.
    env.insert("GIT_SSH_COMMAND".into(), "ssh -o BatchMode=yes".into());
    env.insert("GIT_CONFIG_COUNT".into(), "1".into());
    env.insert("GIT_CONFIG_KEY_0".into(), "perseus.test".into());
    env.insert("GIT_CONFIG_VALUE_0".into(), "kept".into());
    let s = setup_with(repo, EnvSource::fixed(env), None);

    // A bogus GIT_CONFIG_PARAMETERS or GIT_EXEC_PATH would make this fail.
    let out = s
        .writer
        .run(cmd(&["config", "perseus.test"]))
        .await
        .unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "kept");

    let env = parse_env(
        &s.writer
            .run(cmd(&["-c", "alias.e=!env", "e"]))
            .await
            .unwrap()
            .stdout,
    );
    for (key, inherited) in [
        ("GIT_CONFIG_PARAMETERS", "inherited-bogus"),
        ("GIT_EXEC_PATH", "/nowhere/libexec"),
        ("GIT_QUARANTINE_PATH", "/nowhere/quarantine"),
        ("GIT_PREFIX", "inherited/prefix/"),
        ("GIT_REFLOG_ACTION", "inherited-action"),
    ] {
        // Git sets some of these itself for the alias; the inherited value must be gone.
        let seen = env.get(key).map(String::as_str).unwrap_or("");
        assert!(!seen.contains(inherited), "{key}={seen}");
    }
    assert_eq!(env["GIT_SSH_COMMAND"], "ssh -o BatchMode=yes");

    let mut c = cmd(&["-c", "alias.e=!env", "e"]);
    c.extra_env = vec![("GIT_REFLOG_ACTION".into(), "chosen".into())];
    let env = parse_env(&s.writer.run(c).await.unwrap().stdout);
    assert_eq!(env["GIT_REFLOG_ACTION"], "chosen");
}

/// Every command but the allow-list's runs with `submodule.recurse=false`, after the
/// settings the source passes, held gc's and the command's own, which all still arrive;
/// `config` (on the list) reads the person's setting.
#[tokio::test]
async fn submodule_recurse_is_off_for_every_command_but_the_allow_lists() {
    let repo = TestRepo::new();
    repo.git(&["config", "submodule.recurse", "true"]);
    let mut env = isolated_env(&repo);
    env.insert("GIT_CONFIG_COUNT".into(), "1".into());
    env.insert("GIT_CONFIG_KEY_0".into(), "perseus.test".into());
    env.insert("GIT_CONFIG_VALUE_0".into(), "kept".into());
    let s = setup_with(repo, EnvSource::fixed(env), None);

    let mut c = cmd(&["var", "-l"]);
    c.hold_gc = true;
    c.config = vec![("perseus.own".into(), "set".into())];
    let out = String::from_utf8(s.writer.run(c).await.unwrap().stdout).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    for line in ["perseus.test=kept", "gc.auto=0", "perseus.own=set"] {
        assert!(lines.contains(&line), "{line} in {out}");
    }
    let last = lines
        .iter()
        .rev()
        .find(|l| l.starts_with("submodule.recurse="));
    assert_eq!(last, Some(&"submodule.recurse=false"), "{out}");

    let out = s
        .writer
        .run(cmd(&["config", "--get", "submodule.recurse"]))
        .await
        .unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), "true");
}

/// A command whose own arguments set `submodule.recurse` is refused before Git starts:
/// such a `-c` would hold over the runner's `false`.
#[tokio::test]
async fn a_command_that_sets_submodule_recurse_itself_is_refused() {
    let s = setup();
    for setting in ["submodule.recurse=true", "SubModule.Recurse=1"] {
        let err = s
            .writer
            .run(cmd(&["-c", setting, "var", "-l"]))
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Internal);
        assert_eq!(
            err.message,
            "GitPerseus refused to run a Git command that sets submodule.recurse itself. Nothing was run."
        );
    }
    assert!(s.oplog.list().is_empty(), "nothing ran");
}

#[tokio::test]
async fn a_failure_shows_no_secret_in_message_or_detail() {
    let s = setup();
    s.oplog.add_redaction("s3cr3t-token".into());
    let fail = "alias.f=!f() { echo \"fatal: could not reach $1 using $2\" >&2; exit 1; }; f";
    let err = s
        .writer
        .run(cmd(&[
            "-c",
            fail,
            "f",
            "https://me:pa55word@example.com/r.git",
            "s3cr3t-token",
        ]))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    let detail = err.detail.unwrap();
    for text in [&err.message, &detail] {
        assert!(!text.contains("s3cr3t-token"), "{text}");
        assert!(!text.contains("pa55word"), "{text}");
    }
    assert!(
        err.message.contains("https://[…]@example.com/r.git"),
        "{}",
        err.message
    );
    assert!(err.message.contains("[redacted]"), "{}", err.message);

    // A secret in the arguments, echoed into the message as the subcommand.
    let err = s.writer.run(cmd(&["s3cr3t-token"])).await.unwrap_err();
    assert!(!err.message.contains("s3cr3t-token"), "{}", err.message);
    assert!(!err.detail.unwrap().contains("s3cr3t-token"));
}

#[tokio::test]
async fn stderr_lines_are_redacted_before_the_callback() {
    let s = setup();
    s.oplog.add_redaction("s3cr3t-token".into());
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = lines.clone();
    let mut c = cmd(&[
        "-c",
        "alias.e=!echo 'remote: https://me:pa55word@example.com/r.git s3cr3t-token' >&2",
        "e",
    ]);
    c.on_stderr_line = Some(Box::new(move |l| sink.lock().unwrap().push(l.to_string())));
    let out = s.writer.run(c).await.unwrap();
    assert_eq!(
        *lines.lock().unwrap(),
        ["remote: https://[…]@example.com/r.git [redacted]"]
    );
    // The raw output stays raw for parsers; `redact` makes it safe to show.
    assert!(out.stderr.contains("s3cr3t-token"));
    assert!(!s.writer.redact(&out.stderr).contains("s3cr3t-token"));
}

#[tokio::test]
async fn more_than_a_mebibyte_of_stdin_is_written_in_full() {
    let s = setup();
    let data: Vec<u8> = (0..3 * 1024 * 1024).map(|i| (i % 251) as u8).collect();
    let file = s.repo.path().join("big.bin");
    std::fs::write(&file, &data).unwrap();
    let expected = s.repo.git(&["hash-object", "big.bin"]);

    let mut c = cmd(&["hash-object", "--stdin"]);
    c.stdin = Some(data);
    let out = tokio::time::timeout(Duration::from_secs(20), s.writer.run(c))
        .await
        .expect("hash-object --stdin did not finish")
        .unwrap();
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), expected);
}

#[tokio::test]
async fn large_stdout_and_stderr_together_neither_stall_nor_overflow_the_log() {
    let s = setup();
    let script = s.repo.path().join("noisy.sh");
    write_executable(
        &script,
        "#!/bin/sh
i=0
while [ $i -lt 4000 ]; do
         echo \"out line $i ................................\"
         echo \"err line $i ................................\" >&2
         i=$((i+1))
done
",
    );
    let alias = format!("alias.noisy=!'{}'", script.display());
    let out = tokio::time::timeout(
        Duration::from_secs(20),
        s.writer.run(cmd(&["-c", &alias, "noisy"])),
    )
    .await
    .expect("the command stalled")
    .unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.len() > 64 * 1024 && out.stderr.len() > 64 * 1024);
    assert_eq!(stdout.lines().count(), 4000);
    assert!(stdout.lines().last().unwrap().starts_with("out line 3999 "));
    assert_eq!(out.stderr.lines().count(), 4000);

    let logged = s.oplog.list().pop().unwrap().output;
    assert!(logged.len() <= perseus_core::oplog::MAX_OUTPUT_BYTES + 64);
    assert!(logged.starts_with("out line 0 "), "{}", &logged[..40]);
    assert!(logged.contains("bytes omitted"));
    assert!(
        logged
            .trim_end()
            .ends_with("err line 3999 ................................")
    );
}

#[tokio::test]
async fn a_hook_leaving_a_background_process_on_the_pipes_does_not_hang_the_command() {
    let s = setup();
    let pid_file = s.repo.path().join("bg.pid");
    // The background sleep inherits the hook's stdout and stderr: Git's pipes to us.
    s.repo.hook(
        "pre-commit",
        &format!(
            "#!/bin/sh
sleep 30 &
echo $! > '{}'
",
            pid_file.display()
        ),
    );
    let started = Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        s.writer
            .run(cmd(&["commit", "--allow-empty", "-q", "-m", "x"])),
    )
    .await;
    let elapsed = started.elapsed();
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    let _ = Command::new("kill").arg(pid.trim()).status();

    result.expect("the command hung").unwrap();
    assert!(elapsed < Duration::from_millis(2500), "took {elapsed:?}");
}

#[tokio::test]
async fn variables_that_redirect_git_are_removed_unless_set_deliberately() {
    let repo = TestRepo::new();
    let mut env = isolated_env(&repo);
    env.insert("GIT_DIR".into(), "/nowhere/.git".into());
    env.insert("GIT_INDEX_FILE".into(), "/nowhere/index".into());
    env.insert("GIT_WORK_TREE".into(), "/nowhere".into());
    let s = setup_with(repo, EnvSource::fixed(env), None);

    let out = s
        .writer
        .run(cmd(&["rev-parse", "--absolute-git-dir"]))
        .await
        .unwrap();
    let git_dir = String::from_utf8(out.stdout).unwrap();
    assert_eq!(Path::new(git_dir.trim()), s.repo.path().join(".git"));

    let mut c = cmd(&["-c", "alias.e=!env", "e"]);
    c.extra_env = vec![("GIT_INDEX_FILE".into(), "/tmp/chosen-index".into())];
    let env = parse_env(&s.writer.run(c).await.unwrap().stdout);
    assert_eq!(env["GIT_INDEX_FILE"], "/tmp/chosen-index");
    assert!(!env.contains_key("GIT_WORK_TREE"));
}

#[tokio::test]
async fn non_zero_exit_is_git_failed_with_stderr_in_detail() {
    let s = setup();
    let err = s
        .writer
        .run(cmd(&["rev-parse", "--verify", "no-such-ref"]))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    let detail = err.detail.unwrap();
    assert!(detail.contains("fatal:"), "detail: {detail}");
    assert!(
        err.message.contains("rev-parse"),
        "message: {}",
        err.message
    );
}

#[tokio::test]
async fn ok_codes_allow_expected_non_zero() {
    let s = setup();
    s.repo.write("a.txt", b"one\n");
    s.repo.commit("first");
    s.repo.write("a.txt", b"two\n");

    let err = s.writer.run(cmd(&["diff", "--quiet"])).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);

    let mut c = cmd(&["diff", "--quiet"]);
    c.ok_codes = vec![0, 1];
    assert_eq!(s.writer.run(c).await.unwrap().code, 1);
}

#[tokio::test]
async fn writes_on_one_repo_never_overlap() {
    let s = setup();
    let log = s.repo.path().join("hook.log");
    // Each hook appends its start, waits, then appends its end. Interleaved lines
    // would mean two writes ran at once.
    s.repo.hook(
        "pre-commit",
        &format!(
            "#!/bin/sh\necho \"start $LABEL\" >> '{0}'\nsleep 0.3\necho \"end $LABEL\" >> '{0}'\n",
            log.display()
        ),
    );
    let commit = |label: &str| {
        let mut c = cmd(&["commit", "--allow-empty", "-q", "-m", label]);
        c.extra_env = vec![("LABEL".into(), label.into())];
        c
    };
    let (a, b) = tokio::join!(s.writer.run(commit("a")), s.writer.run(commit("b")));
    a.unwrap();
    b.unwrap();
    let lines: Vec<String> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(lines.len(), 4, "{lines:?}");
    for pair in lines.chunks(2) {
        let label = pair[0].strip_prefix("start ").unwrap();
        assert_eq!(pair[1], format!("end {label}"), "overlap: {lines:?}");
    }
}

#[tokio::test]
async fn cancel_kills_the_child_and_its_children_within_one_second() {
    let s = setup();
    let pids = s.repo.path().join("pids");
    s.repo.hook(
        "pre-commit",
        &format!(
            "#!/bin/sh\nsleep 60 &\necho \"$$ $!\" > '{}'\nsleep 60\n",
            pids.display()
        ),
    );
    let cancel = CancelToken::new();
    let (result, (cancelled_at, hook_pids)) = tokio::join!(
        s.writer
            .run_cancellable(cmd(&["commit", "--allow-empty", "-q", "-m", "x"]), &cancel),
        async {
            let pids = wait_for_file(&pids).await;
            cancel.cancel();
            (Instant::now(), pids)
        }
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "returned {:?} after cancel",
        cancelled_at.elapsed()
    );
    for pid in hook_pids.split_whitespace() {
        let deadline = cancelled_at + Duration::from_secs(1);
        while alive(pid) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!alive(pid), "process {pid} survived the cancel");
    }

    // The queue is free for the next command.
    s.writer.run(cmd(&["status", "--short"])).await.unwrap();
    let last = s.oplog.list().pop().unwrap();
    assert!(last.command.contains("status"));
}

/// A cancel during the drain after Git exited still ends what a hook left running in
/// the background: Git's exit is seen without reaping it, so its group can be signalled.
#[tokio::test]
async fn a_cancel_during_the_drain_after_git_exits_ends_the_hook_s_background_process() {
    let s = setup();
    let pid_file = s.repo.path().join("bg.pid");
    // The background sleep keeps Git's stderr open, so the runner drains after the exit.
    s.repo.hook(
        "post-commit",
        &format!(
            "#!/bin/sh\nsleep 30 &\necho $! > '{}'\n",
            pid_file.display()
        ),
    );
    let cancel = CancelToken::new();
    let (result, (cancelled_at, pid)) = tokio::join!(
        s.writer
            .run_cancellable(cmd(&["commit", "--allow-empty", "-q", "-m", "x"]), &cancel),
        async {
            let pid = wait_for_file(&pid_file).await;
            // Git has exited by now (the hook was its last work); the drain lasts a second.
            tokio::time::sleep(Duration::from_millis(400)).await;
            cancel.cancel();
            (Instant::now(), pid)
        }
    );
    let survived = {
        let deadline = cancelled_at + Duration::from_secs(1);
        while alive(&pid) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        alive(&pid)
    };
    if survived {
        let _ = Command::new("kill").arg(&pid).status();
    }
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(
        !survived,
        "the hook's background process survived the cancel"
    );
}

/// Waits up to a second from `since` for every process in `pids` to be gone.
async fn all_gone(pids: &str, since: Instant) {
    for pid in pids.split_whitespace() {
        let deadline = since + Duration::from_secs(1);
        while alive(pid) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!alive(pid), "process {pid} survived the cancel");
    }
}

#[tokio::test]
async fn a_commit_held_by_a_hung_hook_is_cancelled_and_the_next_write_runs() {
    let s = setup();
    s.repo.write("a.txt", b"a\n");
    s.repo.git(&["add", "a.txt"]);
    let pids = s.repo.path().join("pids");
    s.repo.hook(
        "pre-commit",
        &format!(
            "#!/bin/sh\nsleep 60 &\necho \"$$ $!\" > '{}'\nsleep 60\n",
            pids.display()
        ),
    );
    let cancel = CancelToken::new();
    let (result, (cancelled_at, hook_pids)) = tokio::join!(
        cancellable(cancel.clone(), s.writer.commit("held", false)),
        async {
            let pids = wait_for_file(&pids).await;
            cancel.cancel();
            (Instant::now(), pids)
        }
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(
        cancelled_at.elapsed() < Duration::from_secs(1),
        "returned {:?} after cancel",
        cancelled_at.elapsed()
    );
    all_gone(&hook_pids, cancelled_at).await;
    let entry = s.oplog.list().pop().unwrap();
    assert!(entry.command.contains("commit"), "{}", entry.command);
    assert!(entry.output.contains("cancelled"), "{}", entry.output);
    assert!(
        !s.repo.path().join(".git/index.lock").exists(),
        "the cancelled commit left the index locked"
    );

    // The turn is free and the repository writable: the next writes run and succeed.
    std::fs::remove_file(s.repo.path().join(".git/hooks/pre-commit")).unwrap();
    s.repo.write("b.txt", b"b\n");
    s.writer.stage(&["b.txt".to_string()]).await.unwrap();
    s.writer.commit("next", false).await.unwrap();
    assert_eq!(s.repo.git(&["log", "--format=%s"]), "next");
}

#[tokio::test]
async fn a_multi_step_write_waiting_for_its_turn_is_cancelled_and_the_turn_released() {
    let s = setup();
    s.repo.write("a.txt", b"a\n");
    s.repo.commit("init");
    s.repo.write("a.txt", b"changed\n");
    let held = s.writer.turn().await.unwrap();
    let cancel = CancelToken::new();
    let discard = ["a.txt".to_string()];
    let (result, ()) = tokio::join!(
        cancellable(cancel.clone(), s.writer.discard(&discard)),
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cancel.cancel();
        }
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    drop(held);
    // Nothing was discarded, and the queue takes the next write.
    assert_eq!(
        std::fs::read(s.repo.path().join("a.txt")).unwrap(),
        b"changed\n"
    );
    s.writer.discard(&discard).await.unwrap();
    assert_eq!(std::fs::read(s.repo.path().join("a.txt")).unwrap(), b"a\n");
}

#[tokio::test]
async fn a_write_outside_a_cancellable_scope_is_not_stopped_by_another_token() {
    let s = setup();
    let cancel = CancelToken::new();
    cancel.cancel();
    // A cancelled token elsewhere has no effect on a write not run inside it.
    s.writer.commit("plain", false).await.unwrap_err(); // nothing staged: GitFailed
    let err = cancellable(cancel, s.writer.commit("scoped", false))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
}

#[tokio::test]
async fn cancelling_before_the_turn_runs_nothing() {
    let s = setup();
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = s
        .writer
        .run_cancellable(cmd(&["commit", "--allow-empty", "-m", "x"]), &cancel)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(
        !s.repo.try_git(&["rev-parse", "--verify", "-q", "HEAD"]),
        "no commit was made"
    );
}

#[tokio::test]
async fn a_panic_inside_one_command_does_not_poison_the_queue() {
    let s = setup();
    let writer = Arc::new(s.writer);
    let w = writer.clone();
    let panicked = tokio::spawn(async move {
        let mut c = cmd(&["-c", "alias.e=!echo boom >&2", "e"]);
        c.on_stderr_line = Some(Box::new(|_| panic!("callback failed")));
        w.run(c).await
    })
    .await;
    assert!(panicked.unwrap_err().is_panic());
    let out = writer.run(cmd(&["status", "--short"])).await.unwrap();
    assert_eq!(out.code, 0);
}

#[tokio::test]
async fn stderr_lines_reach_the_callback() {
    let s = setup();
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = lines.clone();
    let mut c = cmd(&["-c", "alias.e=!printf 'one\\rtwo\\nthree' >&2", "e"]);
    c.on_stderr_line = Some(Box::new(move |l| sink.lock().unwrap().push(l.to_string())));
    s.writer.run(c).await.unwrap();
    assert_eq!(*lines.lock().unwrap(), ["one", "two", "three"]);
}

/// A shell that prints a banner, puts `bin` first on `PATH`, sets `MULTI`, then runs the
/// command it was given (`-ilc <command>`) with an environment built from nothing: that
/// `PATH`, `MULTI` and `repo`'s [`TestRepo::clean_env`].
#[cfg(unix)]
fn stub_shell(dir: &Path, bin: &Path, repo: &TestRepo) -> PathBuf {
    let shell = dir.join("stub-shell");
    let clean: String = repo
        .clean_env()
        .iter()
        .filter(|(k, _)| *k != "PATH")
        .map(|(k, v)| format!(" {k}='{v}'"))
        .collect();
    write_executable(
        &shell,
        &format!(
            "#!/bin/sh\necho 'Welcome to the stub shell'\nexport PATH='{}':\"$PATH\"\n\
             export MULTI='line one\nline two'\n\
             exec env -i PATH=\"$PATH\" MULTI=\"$MULTI\"{clean} /bin/sh -c \"$2\"\n",
            bin.display()
        ),
    );
    shell
}

#[cfg(unix)]
#[tokio::test]
async fn a_hook_sees_the_login_shell_path() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    let marker = tmp.path().join("tool-ran");
    write_executable(
        &bin.join("perseus-marker-tool"),
        &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
    let repo = TestRepo::new();
    let shell = stub_shell(tmp.path(), &bin, &repo);
    repo.hook("pre-commit", "#!/bin/sh\nexec perseus-marker-tool\n");

    let env = EnvSource::from_shell(shell, Duration::from_secs(5));
    let s = setup_with(repo, env, None);
    s.writer
        .run(cmd(&["commit", "--allow-empty", "-q", "-m", "x"]))
        .await
        .unwrap();
    assert!(marker.exists(), "the hook did not find the tool on PATH");
}

#[cfg(unix)]
#[test]
fn login_shell_env_ignores_banners_and_keeps_newlines_in_values() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = TestRepo::new();
    let shell = stub_shell(tmp.path(), &tmp.path().join("bin"), &repo);
    let env = platform::login_shell_env_from(&shell, Duration::from_secs(5)).unwrap();
    assert_eq!(env["MULTI"], "line one\nline two");
    assert!(env["PATH"].starts_with(&tmp.path().join("bin").display().to_string()));
    assert!(!env.keys().any(|k| k.contains("Welcome")));
}

#[cfg(unix)]
#[tokio::test]
async fn env_lookup_timeout_falls_back_and_logs() {
    let tmp = tempfile::tempdir().unwrap();
    let shell = tmp.path().join("slow-shell");
    let pid_file = tmp.path().join("shell.pid");
    write_executable(
        &shell,
        &format!("#!/bin/sh\necho $$ > '{}'\nsleep 30\n", pid_file.display()),
    );
    let started = Instant::now();
    let env = EnvSource::from_shell(shell, Duration::from_millis(300));
    let repo = TestRepo::new();
    let s = setup_with(repo, env, None);
    let mut c = cmd(&["--version"]);
    c.extra_env = s.repo.clean_env().into_iter().collect();
    s.writer.run(c).await.unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "waited too long"
    );

    let entries = s.oplog.list();
    assert!(
        entries
            .iter()
            .any(|e| e.output.contains("login shell") && e.output.contains("inherited")),
        "no fallback note in {entries:?}"
    );
    assert!(entries.last().unwrap().command.contains("--version"));
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    assert!(!alive(pid.trim()), "the slow shell was left running");
}

#[tokio::test]
async fn oplog_records_each_command_and_redacts_registered_secrets() {
    let s = setup();
    s.oplog.add_redaction("s3cr3t-token".into());
    s.writer
        .run(cmd(&[
            "-c",
            "alias.say=!echo",
            "say",
            "https://me:pa55word@example.com/r.git",
            "s3cr3t-token",
        ]))
        .await
        .unwrap();
    s.writer.run(cmd(&["status", "--short"])).await.unwrap();

    let entries = s.oplog.list();
    assert_eq!(entries.len(), 2);
    assert_eq!(s.added.load(Ordering::SeqCst), 2);
    assert!(entries[0].seq < entries[1].seq);
    let first = &entries[0];
    assert!(first.command.starts_with("git "), "{}", first.command);
    assert_eq!(first.exit_code, Some(0));
    assert!(first.started_ms > 0);
    for text in [&first.command, &first.output] {
        assert!(!text.contains("s3cr3t-token"), "{text}");
        assert!(!text.contains("pa55word"), "{text}");
        assert!(text.contains("https://[…]@example.com/r.git"), "{text}");
    }
    assert!(entries[1].command.contains("status"));
}

#[tokio::test]
async fn arguments_are_never_interpreted_by_a_shell() {
    let s = setup();
    let message = "$(touch pwned); x `touch pwned2` | touch pwned3";
    s.writer
        .run(cmd(&["commit", "--allow-empty", "-q", "-m", message]))
        .await
        .unwrap();
    for name in ["pwned", "pwned2", "pwned3"] {
        assert!(!s.repo.path().join(name).exists(), "{name} was created");
    }
    assert_eq!(s.repo.git(&["log", "-1", "--format=%s"]), message);
}

#[tokio::test]
async fn stale_index_lock_fails_with_a_clear_message_and_frees_the_queue() {
    let s = setup();
    s.repo.write("a.txt", b"one\n");
    std::fs::write(s.repo.path().join(".git/index.lock"), b"").unwrap();

    let err = s.writer.run(cmd(&["add", "a.txt"])).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.message.contains("index.lock"), "{}", err.message);

    let out = s
        .writer
        .run(cmd(&["rev-parse", "--git-dir"]))
        .await
        .unwrap();
    assert_eq!(out.code, 0);
}

#[tokio::test]
async fn a_deleted_repository_folder_fails_clearly() {
    let s = setup();
    std::fs::remove_dir_all(s.repo.path()).unwrap();
    let err = s.writer.run(cmd(&["status"])).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io);
    assert!(err.message.contains("no longer exists"), "{}", err.message);
}

#[tokio::test(flavor = "current_thread")]
async fn a_turn_holds_the_queue_across_commands_until_dropped() {
    let s = setup();
    let turn = s.writer.turn().await.unwrap();
    turn.run(cmd(&["--version"])).await.unwrap();
    let other = s.writer.run(cmd(&["--version"]));
    tokio::pin!(other);
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut other)
            .await
            .is_err(),
        "a command ran while another turn was held"
    );
    turn.run(cmd(&["--version"])).await.unwrap();
    drop(turn);
    other.await.unwrap();
}

#[cfg(debug_assertions)]
#[tokio::test(flavor = "current_thread")]
async fn waiting_for_a_turn_already_held_panics_in_debug_builds() {
    let s = setup();
    let writer = Arc::new(s.writer);
    let held = writer.clone();
    let task = tokio::spawn(async move {
        let _turn = held.turn().await.unwrap();
        let _ = held.run(cmd(&["--version"])).await;
    });
    assert!(task.await.unwrap_err().is_panic());
    // The turn was freed as the task unwound.
    writer.run(cmd(&["--version"])).await.unwrap();
}

#[tokio::test]
async fn a_failed_command_names_its_operation_log_entry() {
    let s = setup();
    s.writer.run(cmd(&["status"])).await.unwrap();
    let err = s
        .writer
        .run(cmd(&["rev-parse", "--verify", "no-such-ref"]))
        .await
        .unwrap_err();
    let entries = s.oplog.list();
    let failed = entries.last().unwrap();
    assert_eq!(err.log_entry, Some(failed.seq));
    assert!(failed.command.contains("rev-parse"));

    // A command whose exit code was accepted says which entry it made, so a caller that
    // fails after reading its output can name it.
    s.repo.write("a.txt", b"one\n");
    s.repo.commit("first");
    s.repo.write("a.txt", b"two\n");
    let mut c = cmd(&["diff", "--quiet"]);
    c.ok_codes = vec![0, 1];
    let out = s.writer.run(c).await.unwrap();
    assert_eq!(out.log_entry, s.oplog.list().last().unwrap().seq);

    // Errors that ran no command name none.
    assert_eq!(
        perseus_core::CoreError::new(ErrorKind::Io, "x").log_entry,
        None
    );
}

#[tokio::test]
async fn the_runner_says_why_the_login_shell_environment_is_not_used() {
    let oplog = Arc::new(OpLog::new(|_: &OpLogEntry| {}));
    let fixed = GitRunner::new(
        locate_git().unwrap(),
        EnvSource::fixed(HashMap::from([crate::common::pair(
            crate::common::ONLY_FILES,
        )])),
        oplog.clone(),
        None,
        None,
    );
    assert_eq!(fixed.env_fallback().await, None);

    // `EnvSource::from_shell` is Unix only: no other system has a login-shell probe.
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("no-such-shell");
        let failed = GitRunner::new(
            locate_git().unwrap(),
            EnvSource::from_shell(&missing, Duration::from_secs(5)),
            oplog,
            None,
            None,
        );
        let reason = failed.env_fallback().await.unwrap();
        assert!(
            reason.contains("Could not start the login shell"),
            "{reason}"
        );
    }
}

#[tokio::test]
async fn a_command_whose_prompts_are_refused_never_reaches_the_helper() {
    let repo = TestRepo::new();
    let env = EnvSource::fixed(isolated_env(&repo));
    let s = setup_with(repo, env, Some(PathBuf::from("/opt/askpass-helper")));
    let mut command = cmd(&["-c", "alias.e=!env", "e"]);
    command.prompts = perseus_core::write::runner::Prompts::Refuse;
    command.remote_addresses = vec!["git@example.com:o/r.git".into()];
    let out = s.writer.run(command).await.unwrap();
    let env = parse_env(&out.stdout);
    let no_answer = platform::no_answer_program();
    let no_answer = no_answer.to_str().unwrap();
    assert_eq!(env["GIT_ASKPASS"], no_answer);
    assert_eq!(env["SSH_ASKPASS"], no_answer);
    assert_eq!(env["GIT_TERMINAL_PROMPT"], "0");
    assert_eq!(env["GIT_SSH_COMMAND"], "ssh -o BatchMode=yes");
    // Git Credential Manager, which ignores askpass, opens no window of its own.
    assert_eq!(env["GCM_INTERACTIVE"], "never");
    assert!(!env.contains_key("PERSEUS_ASKPASS_TOKEN"));
}

#[tokio::test]
async fn a_refused_command_that_contacts_no_remote_gets_no_ssh_command() {
    let repo = TestRepo::new();
    let env = EnvSource::fixed(isolated_env(&repo));
    let s = setup_with(repo, env, None);
    let mut command = cmd(&["-c", "alias.e=!env", "e"]);
    command.prompts = perseus_core::write::runner::Prompts::Refuse;
    let out = s.writer.run(command).await.unwrap();
    let env = parse_env(&out.stdout);
    assert!(!env.contains_key("GIT_SSH_COMMAND"));
    assert_eq!(env["GCM_INTERACTIVE"], "never");
}

#[tokio::test]
async fn a_command_whose_prompts_are_asked_leaves_gcm_alone() {
    let repo = TestRepo::new();
    let env = EnvSource::fixed(isolated_env(&repo));
    let s = setup_with(repo, env, None);
    let out = s
        .writer
        .run(cmd(&["-c", "alias.e=!env", "e"]))
        .await
        .unwrap();
    assert!(!parse_env(&out.stdout).contains_key("GCM_INTERACTIVE"));
}

#[tokio::test]
async fn an_unlogged_command_leaves_no_entry() {
    let s = setup();
    let mut ok = cmd(&["rev-parse", "--git-dir"]);
    ok.unlogged = true;
    let out = s.writer.run(ok).await.unwrap();
    assert_eq!(out.log_entry, 0);
    let mut failing = cmd(&["rev-parse", "--verify", "no-such-ref"]);
    failing.unlogged = true;
    let err = s.writer.run(failing).await.unwrap_err();
    assert_eq!(err.log_entry, None);
    assert!(s.oplog.list().is_empty());
    assert_eq!(s.added.load(Ordering::SeqCst), 0);
}

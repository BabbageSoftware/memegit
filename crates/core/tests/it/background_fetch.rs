//! The background fetch (auto fetch): the toolbar's Fetch run as no step, with no prompt,
//! logged only when it changed something or failed, and giving way to any write.
//! Against local bare repositories over `file://` and local HTTP listeners on 127.0.0.1.

use std::time::Duration;

use crate::common::{ALLOW_LOCAL_HTTP, TestRepo, http_401_server, silent_http_server};
use perseus_core::ErrorKind;
use perseus_core::write::background_fetch::BackgroundFetch;
use perseus_core::write::remote_ops::{PullMode, PushTo};
use perseus_core::write::{CancelToken, GitCmd};

/// A bare remote whose `main` has one commit.
fn remote_with_commit() -> TestRepo {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    remote
}

fn has_ref(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&["rev-parse", "--verify", "--quiet", name])
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_new_leaves_no_step_and_no_log_line() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (writer, oplog) = local.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(matches!(outcome, BackgroundFetch::Unchanged), "{outcome:?}");
    assert!(oplog.list().is_empty(), "{:?}", oplog.list());
    assert!(writer.steps().steps.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn something_new_is_one_automatic_line_and_no_step() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    remote.git(&["branch", "new", "main"]);
    let (writer, oplog) = local.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    let BackgroundFetch::Changed { log_entry } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(has_ref(&local, "refs/remotes/origin/new"));
    let log = oplog.list();
    assert_eq!(log.len(), 1, "{log:?}");
    let line = &log[0];
    assert_eq!(line.seq, log_entry);
    assert!(line.automatic);
    assert_eq!(line.exit_code, Some(0));
    assert_eq!(line.repo, Some(1));
    assert_eq!(line.step, None);
    // The toolbar's Fetch, word for word.
    assert!(
        line.command.ends_with(
            "-c protocol.ext.allow=never -c protocol.fd.allow=never fetch --prune --progress \
             -- origin"
        ),
        "{}",
        line.command
    );
    assert!(writer.steps().steps.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_pruned_branch_counts_as_a_change() {
    let remote = remote_with_commit();
    remote.git(&["branch", "gone", "main"]);
    let local = TestRepo::clone_from(&remote);
    remote.git(&["branch", "-D", "gone"]);
    let (writer, _) = local.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(
        matches!(outcome, BackgroundFetch::Changed { .. }),
        "{outcome:?}"
    );
    assert!(!has_ref(&local, "refs/remotes/origin/gone"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_repository_with_no_remote_is_skipped() {
    let repo = TestRepo::new();
    repo.commit("base");
    let (writer, oplog) = repo.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(matches!(outcome, BackgroundFetch::NoRemote), "{outcome:?}");
    assert!(oplog.list().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failure_streak_keeps_one_line() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&[
        "remote",
        "set-url",
        "origin",
        "file:///nonexistent/perseus/x.git",
    ]);
    let (writer, oplog) = local.writer();
    let BackgroundFetch::Failed(first) = writer.background_fetch(None, &CancelToken::new()).await
    else {
        panic!("expected a failure");
    };
    assert_eq!(first.kind, ErrorKind::GitFailed, "{first:?}");
    let first_seq = first.log_entry.expect("the failure is logged");
    let log = oplog.list();
    assert_eq!(log.len(), 1);
    assert!(log[0].automatic);
    assert_ne!(log[0].exit_code, Some(0));
    assert_eq!(log[0].replaces, None);

    let BackgroundFetch::Failed(second) = writer
        .background_fetch(Some(first_seq), &CancelToken::new())
        .await
    else {
        panic!("expected a failure");
    };
    let second_seq = second.log_entry.unwrap();
    let log = oplog.list();
    assert_eq!(log.len(), 1, "the streak's line is replaced: {log:?}");
    assert_eq!(log[0].seq, second_seq);
    assert_eq!(log[0].replaces, Some(first_seq));
    assert!(writer.steps().steps.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failure_is_redacted_like_any_command() {
    const SECRET: &str = "s3cr3t-af-41c2";
    let port = http_401_server();
    let local = TestRepo::new();
    local.commit("base");
    let url = format!("http://alice:{SECRET}@127.0.0.1:{port}/team/repo.git");
    local.git(&["remote", "add", "origin", &url]);
    let (writer, oplog) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let BackgroundFetch::Failed(err) = writer.background_fetch(None, &CancelToken::new()).await
    else {
        panic!("expected a failure");
    };
    assert!(!format!("{err:?}").contains(SECRET), "{err:?}");
    for entry in oplog.list() {
        assert!(!entry.command.contains(SECRET), "{}", entry.command);
        assert!(!entry.output.contains(SECRET), "{}", entry.output);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn it_is_skipped_while_a_write_holds_the_turn() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    remote.git(&["branch", "new", "main"]);
    let (writer, oplog) = local.writer();
    let turn = writer.turn().await.unwrap();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(matches!(outcome, BackgroundFetch::Busy), "{outcome:?}");
    drop(turn);
    assert!(oplog.list().is_empty());
    assert!(!has_ref(&local, "refs/remotes/origin/new"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_write_that_asks_for_the_turn_stops_it_and_goes_ahead() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let port = silent_http_server();
    local.git(&[
        "remote",
        "set-url",
        "origin",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    let (writer, _) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let started = std::time::Instant::now();
    let never = CancelToken::new();
    // Polled first, the background fetch takes the turn before the write asks for it.
    let (outcome, write) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.run(GitCmd::new(["status", "--porcelain"]))
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    write.unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_from_outside_it_ends_and_logs_nothing() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let port = silent_http_server();
    local.git(&[
        "remote",
        "set-url",
        "origin",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    let (writer, oplog) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let cancel = CancelToken::new();
    let (outcome, ()) = tokio::join!(writer.background_fetch(None, &cancel), async {
        tokio::task::yield_now().await;
        cancel.cancel();
    });
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    assert!(oplog.list().is_empty(), "{:?}", oplog.list());
}

/// Thirty-five background fetches that each bring something in leave the timeline, and
/// so the receipt of the person's last action, exactly as they were.
#[tokio::test(flavor = "current_thread")]
async fn many_background_fetches_never_touch_the_timeline() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (writer, oplog) = local.writer();
    writer
        .fetch_all(None, |_| {}, &CancelToken::new())
        .await
        .unwrap();
    let before = writer.steps();
    assert_eq!(before.steps.len(), 1);
    let notified = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = notified.clone();
    writer.on_steps_changed(move || {
        counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    for i in 0..35 {
        remote.git(&["branch", &format!("b{i}"), "main"]);
        let outcome = writer.background_fetch(None, &CancelToken::new()).await;
        assert!(
            matches!(outcome, BackgroundFetch::Changed { .. }),
            "{outcome:?}"
        );
    }
    let after = writer.steps();
    let numbers = |l: &perseus_core::steps::StepList| -> Vec<u32> {
        l.steps.iter().map(|s| s.number).collect()
    };
    assert_eq!(numbers(&after), numbers(&before));
    assert_eq!(after.steps[0].main_entry, before.steps[0].main_entry);
    assert_eq!(notified.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(oplog.list().iter().filter(|e| e.automatic).count() == 35);
}

/// A remote branch a menu was opened on, pruned by a background fetch meanwhile: the
/// menu's entry fails with Git's own words, as after a fetch by hand.
#[tokio::test(flavor = "current_thread")]
async fn a_pruned_remote_branch_fails_in_words_when_used() {
    let remote = remote_with_commit();
    remote.git(&["branch", "gone", "main"]);
    let local = TestRepo::clone_from(&remote);
    remote.git(&["branch", "-D", "gone"]);
    let (writer, _) = local.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(
        matches!(outcome, BackgroundFetch::Changed { .. }),
        "{outcome:?}"
    );
    let err = writer
        .merge("origin/gone", perseus_core::write::FastForward::Never)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(!err.message.is_empty());
}

/// A repository whose `origin` fetches from a server that never answers (so a background
/// fetch runs until stopped) and pushes to `remote`; with a branch `feature` that is not
/// checked out, whose upstream is `origin/main`.
fn hanging_fetch_and_real_push(remote: &TestRepo) -> TestRepo {
    let local = TestRepo::clone_from(remote);
    let port = silent_http_server();
    local.git(&[
        "remote",
        "set-url",
        "origin",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    local.git(&["config", "remote.origin.pushurl", &remote.url()]);
    local.git(&["branch", "feature", "main"]);
    local.git(&["config", "branch.feature.remote", "origin"]);
    local.git(&["config", "branch.feature.merge", "refs/heads/main"]);
    local
}

#[tokio::test(flavor = "current_thread")]
async fn a_push_of_a_named_branch_stops_it_and_goes_ahead() {
    let remote = remote_with_commit();
    let local = hanging_fetch_and_real_push(&remote);
    let (writer, _) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let never = CancelToken::new();
    let push_cancel = CancelToken::new();
    let to = PushTo {
        remote: "origin".into(),
        name: "feature".into(),
        set_upstream: false,
    };
    let (outcome, push) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.push(None, Some("feature"), Some(&to), None, |_| {}, &push_cancel)
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    push.unwrap();
    assert!(remote.try_git(&["rev-parse", "--verify", "--quiet", "refs/heads/feature"]));
}

#[tokio::test(flavor = "current_thread")]
async fn a_pull_of_a_named_branch_stops_it_and_takes_the_turn() {
    let remote = remote_with_commit();
    let local = hanging_fetch_and_real_push(&remote);
    let (writer, _) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let never = CancelToken::new();
    let pull_cancel = CancelToken::new();
    let done = std::sync::atomic::AtomicBool::new(false);
    // The pull's own fetch talks to the silent server too: once the background fetch has
    // given way, the pull holds the turn and is stopped here.
    let (outcome, pull) = tokio::join!(
        async {
            let outcome = writer.background_fetch(None, &never).await;
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            outcome
        },
        async {
            let pull = writer.pull_branch(None, "feature", PullMode::FfOnly, |_| {}, &pull_cancel);
            tokio::pin!(pull);
            loop {
                tokio::select! {
                    result = &mut pull => break result,
                    _ = tokio::time::sleep(Duration::from_millis(50)) => {
                        if done.load(std::sync::atomic::Ordering::SeqCst) {
                            pull_cancel.cancel();
                        }
                    }
                }
            }
        }
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    assert_eq!(pull.unwrap_err().kind, ErrorKind::Cancelled);
}

#[tokio::test(flavor = "current_thread")]
async fn adding_and_removing_a_worktree_stop_it_and_go_ahead() {
    let remote = remote_with_commit();
    let local = hanging_fetch_and_real_push(&remote);
    let (writer, _) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let never = CancelToken::new();
    let folder = local.path().parent().unwrap().join("repo-feature");
    let folder = folder.to_str().unwrap().to_string();
    let (outcome, added) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.worktree_add(&folder, "feature", None)
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    let path = added.unwrap();
    let look = perseus_core::write::worktree_ops::look(
        &local.repo(),
        &perseus_core::read::status::GitStatus {
            git: perseus_core::platform::locate_git().unwrap(),
            env: perseus_core::write::EnvSource::fixed(local.clean_env()),
        },
        &path,
    )
    .unwrap();
    let (outcome, removed) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.worktree_remove(&path, false, &look)
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    removed.unwrap();
    assert!(!std::path::Path::new(&path).exists());
}

/// A writer for `repo` whose Git is a stand-in that notes each run (its first argument
/// that is not a `-c` option) in `log`, then runs the real Git.
fn counting_writer(
    repo: &TestRepo,
    dir: &std::path::Path,
) -> (perseus_core::write::RepoWriter, std::path::PathBuf) {
    use std::sync::Arc;
    let real = perseus_core::platform::locate_git().expect("locate git");
    let log = dir.join("git-runs");
    let wrapper = dir.join("git");
    crate::common::write_executable(
        &wrapper,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            log.display(),
            real.path.display()
        ),
    );
    let env = repo.clean_env();
    let git = perseus_core::platform::GitLocation {
        path: wrapper,
        version: real.version,
    };
    let runner = perseus_core::write::GitRunner::new(
        git,
        perseus_core::write::EnvSource::fixed(env),
        Arc::new(perseus_core::oplog::OpLog::new(|_| {})),
        None,
        None,
    );
    (
        perseus_core::write::RepoWriter::new(repo.repo(), Arc::new(runner), 1),
        log,
    )
}

fn runs(log: &std::path::Path) -> Vec<String> {
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn a_repository_with_no_remote_starts_no_git_process() {
    let repo = TestRepo::new();
    repo.commit("base");
    let dir = tempfile::tempdir().unwrap();
    let (writer, log) = counting_writer(&repo, dir.path());
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(matches!(outcome, BackgroundFetch::NoRemote), "{outcome:?}");
    assert_eq!(runs(&log), Vec::<String>::new());
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_new_starts_three_git_processes() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let dir = tempfile::tempdir().unwrap();
    let (writer, log) = counting_writer(&local, dir.path());
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(matches!(outcome, BackgroundFetch::Unchanged), "{outcome:?}");
    // `git remote` (a remote's name reaches Git only when Git lists it), the
    // `core.sshCommand` probe (see the runner), and the fetch.
    let runs = runs(&log);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert_eq!(runs[0], "remote");
    assert_eq!(runs[1], "config --get core.sshCommand");
    assert!(
        runs[2].ends_with("fetch --prune --progress -- origin"),
        "{runs:?}"
    );
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_remote_that_never_answers_is_a_failure_after_30_seconds() {
    use perseus_core::write::background_fetch::{LIMIT, SILENCE_LIMIT};
    assert_eq!(SILENCE_LIMIT, Duration::from_secs(30));
    assert_eq!(LIMIT, Duration::from_secs(300));
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let port = silent_http_server();
    local.git(&[
        "remote",
        "set-url",
        "origin",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    let (writer, oplog) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let started = tokio::time::Instant::now();
    let BackgroundFetch::Failed(err) = writer.background_fetch(Some(77), &CancelToken::new()).await
    else {
        panic!("expected a failure");
    };
    // Stopped by its silence, long before the overall limit.
    assert!(started.elapsed() >= SILENCE_LIMIT);
    assert!(started.elapsed() < LIMIT);
    // Git printed nothing: the words say why it stopped.
    assert_eq!(
        err.detail.as_deref(),
        Some("The remote did not answer within 30 seconds.")
    );
    let log = oplog.list();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(Some(log[0].seq), err.log_entry);
    assert!(log[0].automatic);
    assert_eq!(log[0].replaces, Some(77));
    assert_eq!(
        log[0].output,
        "The remote did not answer within 30 seconds."
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_failure_before_git_fetch_runs_is_one_line_of_the_streak() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (writer, oplog) = local.writer();
    local.git(&[
        "remote",
        "set-url",
        "origin",
        "file:///nonexistent/perseus/x.git",
    ]);
    let BackgroundFetch::Failed(first) = writer.background_fetch(None, &CancelToken::new()).await
    else {
        panic!("expected a failure");
    };
    let first_seq = first.log_entry.unwrap();
    // A configuration nobody can read: it fails before `git fetch` runs.
    let config = local.path().join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[unreadable\n");
    std::fs::write(&config, text).unwrap();
    let BackgroundFetch::Failed(second) = writer
        .background_fetch(Some(first_seq), &CancelToken::new())
        .await
    else {
        panic!("expected a failure");
    };
    let second_seq = second.log_entry.expect("logged");
    let log = oplog.list();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(log[0].seq, second_seq);
    assert_eq!(log[0].replaces, Some(first_seq));
    assert!(log[0].automatic);
    assert!(!log[0].output.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failure_before_git_fetches_is_redacted_where_it_leaves_the_core() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    // A references file Git reads past but the in-process read refuses, its error naming
    // the file's path; a part of that path is a secret the log knows, which every text
    // leaving the core must lose.
    let packed = local.path().join(".git/packed-refs");
    let _ = std::fs::remove_file(&packed);
    std::fs::create_dir(&packed).unwrap();
    let secret = local
        .path()
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let (writer, oplog) = local.writer();
    oplog.add_redaction(secret.clone());
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    let BackgroundFetch::Failed(e) = outcome else {
        panic!("{outcome:?}");
    };
    let shown = format!("{} {}", e.message, e.detail.clone().unwrap_or_default());
    assert_eq!(e.message, "Could not read the references.");
    assert!(shown.contains("[redacted]"), "{shown}");
    assert!(!shown.contains(&secret), "{shown}");
    assert!(e.log_entry.is_some());
    assert!(oplog.list().iter().all(|l| !l.output.contains(&secret)));
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn git_that_cannot_start_for_the_fetch_is_redacted_where_it_leaves_the_core() {
    use std::os::unix::fs::PermissionsExt;
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    // A Git that runs once (`git remote`), then can no longer be started: the fetch's
    // start fails, and the error names this Git's path, whose folder is a secret.
    let tools = tempfile::tempdir().unwrap();
    let secret = tools
        .path()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    let real = perseus_core::platform::locate_git().unwrap();
    let wrapper = tools.path().join("git");
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nchmod a-x \"$0\"\nexec '{}' \"$@\"\n",
            real.path.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let oplog = std::sync::Arc::new(perseus_core::oplog::OpLog::new(|_| {}));
    oplog.add_redaction(secret.clone());
    let runner = perseus_core::write::GitRunner::new(
        perseus_core::platform::GitLocation {
            path: wrapper,
            version: real.version,
        },
        perseus_core::write::EnvSource::fixed(local.clean_env()),
        oplog.clone(),
        None,
        None,
    );
    let writer = perseus_core::write::RepoWriter::new(
        perseus_core::Repo::open_isolated(local.path()).unwrap(),
        std::sync::Arc::new(runner),
        2,
    );
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    let BackgroundFetch::Failed(e) = outcome else {
        panic!("{outcome:?}");
    };
    let shown = format!("{} {}", e.message, e.detail.clone().unwrap_or_default());
    assert!(e.message.starts_with("Could not run "), "{shown}");
    assert!(shown.contains("[redacted]"), "{shown}");
    assert!(!shown.contains(&secret), "{shown}");
    assert!(e.log_entry.is_some());
    assert!(oplog.list().iter().all(|l| !l.output.contains(&secret)));
}

/// A background fetch over N remotes reads every reference N + 1 times, not 2N:
/// each remote's "after" is the next one's "before" (the same repository, read one after
/// the other). Each remote that brought something in still has its own line, and one that
/// brought nothing has none.
#[tokio::test(flavor = "current_thread")]
async fn a_fetch_of_three_remotes_reads_the_references_four_times() {
    let (origin, b, c) = (
        remote_with_commit(),
        remote_with_commit(),
        remote_with_commit(),
    );
    let local = TestRepo::clone_from(&origin);
    local.git(&["remote", "add", "b", &b.url()]);
    local.git(&["remote", "add", "c", &c.url()]);
    local.git(&["fetch", "-q", "--all"]);
    // In `git remote`'s order: `b` and `origin` bring something in, `c` nothing.
    b.git(&["branch", "new-b", "main"]);
    origin.git(&["branch", "new-origin", "main"]);
    let (writer, oplog) = local.writer();
    let before = perseus_core::write::background_fetch::snapshots_taken();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    let taken = perseus_core::write::background_fetch::snapshots_taken() - before;
    assert!(
        matches!(outcome, BackgroundFetch::Changed { .. }),
        "{outcome:?}"
    );
    assert_eq!(taken, 4);
    let lines: Vec<String> = oplog.list().into_iter().map(|e| e.command).collect();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].ends_with("fetch --prune --progress -- b"),
        "{lines:?}"
    );
    assert!(
        lines[1].ends_with("fetch --prune --progress -- origin"),
        "{lines:?}"
    );
    assert!(has_ref(&local, "refs/remotes/b/new-b"));
    assert!(has_ref(&local, "refs/remotes/origin/new-origin"));
}

/// With several remotes, a failure replaces the previous tick's line only when that
/// line was the same remote's; another remote's history stays in the log.
#[tokio::test(flavor = "current_thread")]
async fn a_failure_replaces_only_the_same_remotes_line() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["remote", "rename", "origin", "a"]);
    local.git(&[
        "remote",
        "set-url",
        "a",
        "file:///nonexistent/perseus/a.git",
    ]);
    local.git(&["remote", "add", "b", "file:///nonexistent/perseus/b.git"]);
    let (writer, oplog) = local.writer();
    let BackgroundFetch::Failed(first) = writer.background_fetch(None, &CancelToken::new()).await
    else {
        panic!("expected a failure");
    };
    let a_line = first.log_entry.unwrap();
    assert_eq!(oplog.list().len(), 2, "one line per failing remote");
    // `a` answers now (nothing new: no line); only `b` fails.
    local.git(&["remote", "set-url", "a", remote.path().to_str().unwrap()]);
    let BackgroundFetch::Failed(second) = writer
        .background_fetch(Some(a_line), &CancelToken::new())
        .await
    else {
        panic!("expected a failure");
    };
    let log = oplog.list();
    assert!(
        log.iter().any(|e| e.seq == a_line),
        "a's line kept: {log:?}"
    );
    let b_line = log
        .iter()
        .find(|e| Some(e.seq) == second.log_entry)
        .unwrap();
    assert_eq!(b_line.replaces, None, "{log:?}");
    assert_eq!(log.len(), 3, "{log:?}");
}

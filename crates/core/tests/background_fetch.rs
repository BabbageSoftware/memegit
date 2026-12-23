//! The background fetch (auto fetch): the toolbar's Fetch run as no step, with no prompt,
//! logged only when it changed something or failed, and giving way to any write.
//! Against local bare repositories over `file://` and local HTTP listeners on 127.0.0.1.

mod common;

use std::time::Duration;

use common::{TestRepo, http_401_server, silent_http_server};
use memegit_core::ErrorKind;
use memegit_core::write::background_fetch::BackgroundFetch;
use memegit_core::write::{CancelToken, GitCmd};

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
        "file:///nonexistent/memegit/x.git",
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
    let (writer, oplog) = local.writer();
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
    let (writer, _) = local.writer();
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
    let (writer, oplog) = local.writer();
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
        .fetch(None, |_| {}, &CancelToken::new())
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
    let numbers = |l: &memegit_core::steps::StepList| -> Vec<u32> {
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
        .merge("origin/gone", memegit_core::write::FastForward::Never)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(!err.message.is_empty());
}

/// A repository whose `origin` fetches from a server that never answers (so a background
/// fetch runs until stopped) and pushes to `remote`; with a branch `feature` that is not
/// checked out.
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
    local
}

#[tokio::test(flavor = "current_thread")]
async fn a_push_of_a_named_branch_stops_it_and_goes_ahead() {
    let remote = remote_with_commit();
    let local = hanging_fetch_and_real_push(&remote);
    let (writer, _) = local.writer();
    let never = CancelToken::new();
    let push_cancel = CancelToken::new();
    let (outcome, push) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.push(None, Some("feature"), None, |_| {}, &push_cancel)
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    push.unwrap();
    assert!(remote.try_git(&["rev-parse", "--verify", "--quiet", "refs/heads/feature"]));
}

#[tokio::test(flavor = "current_thread")]
async fn a_pull_of_a_named_branch_stops_it_and_takes_the_turn() {
    let remote = remote_with_commit();
    let local = hanging_fetch_and_real_push(&remote);
    let (writer, _) = local.writer();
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
            let pull = writer.pull_branch(None, "feature", |_| {}, &pull_cancel);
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
    let (writer, _) = local.writer();
    let never = CancelToken::new();
    let folder = local.path().parent().unwrap().join("repo-feature");
    let folder = folder.to_str().unwrap().to_string();
    let (outcome, added) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.worktree_add(&folder, "feature", None)
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    let path = added.unwrap();
    let look = memegit_core::write::worktree_ops::look(
        &local.repo(),
        &memegit_core::read::status::GitStatus {
            git: memegit_core::platform::locate_git().unwrap(),
            env: memegit_core::write::EnvSource::fixed(std::env::vars().collect()),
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

//! Cancelling an automatic resolution run: the files reached after the cancel are not
//! tried, nothing is written for them, and the files resolved before it are kept and
//! reported.

use std::path::PathBuf;

use crate::common::{self, TestRepo};
use perseus_core::resolve::ops::auto_resolved;
use perseus_core::resolve::ops::hooks::{self, CancelAt};
use perseus_core::resolve::{
    AutoAccept, AutoOutcome, AutoResolveRun, LeftReason, NotTried, PutBack,
};
use perseus_core::write::{CancelToken, FastForward, OpOutcome, cancellable};

fn fixture(case: &str, file: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/auto_resolve")
        .join(case)
        .join(file);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A repository stopped in a merge with each of `paths` conflicted, every one of them the
/// trial case `a_rust_add_fns` (both sides add functions: resolved when tried).
async fn merged(paths: &[&str]) -> TestRepo {
    let side = |f| fixture("a_rust_add_fns", f);
    let repo = TestRepo::new();
    repo.write("keep.txt", b"keep\n");
    for p in paths {
        repo.write(p, &side("base"));
    }
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for p in paths {
        repo.write(p, &side("theirs"));
    }
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    for p in paths {
        repo.write(p, &side("ours"));
    }
    repo.commit("ours");
    let (writer, _) = repo.writer();
    let outcome = writer.merge("other", FastForward::Never).await.unwrap();
    assert_eq!(outcome, OpOutcome::Conflicts);
    repo
}

fn store(repo: &TestRepo) -> PathBuf {
    repo.path().join(".git/perseus/auto-resolve")
}

const CANCELLED: AutoOutcome = AutoOutcome::NotTried {
    why: NotTried::Cancelled,
};

/// The run, inside a cancellable write whose token the test's hook fires, and the log.
async fn run(repo: &TestRepo) -> (AutoResolveRun, Vec<String>) {
    let (writer, oplog) = repo.writer();
    let token = CancelToken::new();
    let run = cancellable(token.clone(), writer.auto_resolve(None))
        .await
        .unwrap();
    assert!(token.is_cancelled(), "the hook fired the run's token");
    let log = oplog.list().into_iter().map(|e| e.command).collect();
    (run, log)
}

fn outcomes(run: &AutoResolveRun) -> Vec<(&str, AutoOutcome)> {
    run.files
        .iter()
        .map(|f| (f.path.as_str(), f.outcome.clone()))
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn a_run_cancelled_before_its_first_git_command_tries_no_file() {
    let repo = merged(&["src/a.rs", "src/b.rs"]).await;
    let before = [repo.read("src/a.rs"), repo.read("src/b.rs")];
    hooks::set_cancel(repo.repo().git_dir(), "src/a.rs", CancelAt::BeforeGit);
    let (run, log) = run(&repo).await;
    assert_eq!(
        outcomes(&run),
        [("src/a.rs", CANCELLED), ("src/b.rs", CANCELLED)]
    );
    assert_eq!(run.resolved, 0);
    assert_eq!([repo.read("src/a.rs"), repo.read("src/b.rs")], before);
    assert!(!store(&repo).exists(), "no record is kept");
    assert_eq!(
        log,
        [
            "Resolved 0 of 2 conflicted files automatically before the run was cancelled; none \
          is accepted yet."
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_run_cancelled_after_a_file_was_resolved_keeps_and_reports_it() {
    let repo = merged(&["src/a.rs", "src/b.rs", "src/c.rs"]).await;
    let before = [repo.read("src/b.rs"), repo.read("src/c.rs")];
    hooks::set_cancel(repo.repo().git_dir(), "src/b.rs", CancelAt::BeforeGit);
    let (run, log) = run(&repo).await;
    let got = outcomes(&run);
    assert!(
        matches!(got[0], ("src/a.rs", AutoOutcome::Resolved { .. })),
        "{got:?}"
    );
    assert_eq!(got[1..], [("src/b.rs", CANCELLED), ("src/c.rs", CANCELLED)]);
    assert_eq!(run.resolved, 1);
    assert_eq!(repo.read("src/a.rs"), fixture("a_rust_add_fns", "weave"));
    assert_eq!([repo.read("src/b.rs"), repo.read("src/c.rs")], before);
    // The resolved file's record is kept: it is listed, and still conflicted.
    let listed: Vec<_> = auto_resolved(&repo.repo())
        .unwrap()
        .into_iter()
        .map(|r| r.path)
        .collect();
    assert_eq!(listed, ["src/a.rs"]);
    assert_eq!(
        common::status(&repo.repo()).unwrap().conflicted,
        ["src/a.rs", "src/b.rs", "src/c.rs"]
    );
    assert_eq!(
        log,
        [
            "Resolved 1 of 3 conflicted files automatically before the run was cancelled; none \
          is accepted yet."
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_cancel_after_the_merge_writes_nothing() {
    let repo = merged(&["src/a.rs", "src/b.rs"]).await;
    let before = [repo.read("src/a.rs"), repo.read("src/b.rs")];
    hooks::set_cancel(repo.repo().git_dir(), "src/a.rs", CancelAt::BeforeWrite);
    let (run, _) = run(&repo).await;
    assert_eq!(
        outcomes(&run),
        [("src/a.rs", CANCELLED), ("src/b.rs", CANCELLED)]
    );
    assert_eq!([repo.read("src/a.rs"), repo.read("src/b.rs")], before);
    assert!(!store(&repo).exists());
}

/// The next file would be left by its name alone, with no Git command: the cancel between
/// the two files still stops the run.
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_between_two_files_stops_the_run() {
    let repo = merged(&["src/a.rs", "src/b.xyz"]).await;
    hooks::set_cancel(repo.repo().git_dir(), "src/a.rs", CancelAt::AfterFile);
    let (run, log) = run(&repo).await;
    let got = outcomes(&run);
    assert!(matches!(got[0].1, AutoOutcome::Resolved { .. }), "{got:?}");
    assert_eq!(got[1], ("src/b.xyz", CANCELLED));
    assert_ne!(
        got[1].1,
        AutoOutcome::Left {
            reason: LeftReason::NoGrammar
        }
    );
    assert_eq!(
        log,
        [
            "Resolved 1 of 2 conflicted files automatically before the run was cancelled; none \
          is accepted yet."
        ]
    );
}

/// After a cancelled run, a new run leaves the file resolved before the cancel as it is and
/// tries the files the cancel stopped.
#[tokio::test(flavor = "current_thread")]
async fn a_run_after_a_cancelled_run_tries_the_files_it_did_not_reach() {
    let repo = merged(&["src/a.rs", "src/b.xyz", "src/c.rs"]).await;
    // The cancel comes after `b.xyz`, which is left by its name; resolved by hand below, it is
    // not reached again, so the second run is not cancelled.
    hooks::set_cancel(repo.repo().git_dir(), "src/b.xyz", CancelAt::AfterFile);
    let (first, _) = run(&repo).await;
    let got = outcomes(&first);
    assert!(matches!(got[0].1, AutoOutcome::Resolved { .. }), "{got:?}");
    assert_eq!(got[2], ("src/c.rs", CANCELLED));
    let (writer, _) = repo.writer();
    writer.conflict_mark_resolved("src/b.xyz").await.unwrap();
    let again = writer.auto_resolve(None).await.unwrap();
    let got = outcomes(&again);
    assert_eq!(
        got[0],
        (
            "src/a.rs",
            AutoOutcome::NotTried {
                why: NotTried::AlreadyResolved
            }
        )
    );
    assert!(
        matches!(got[1], ("src/c.rs", AutoOutcome::Resolved { .. })),
        "{got:?}"
    );
    assert_eq!(again.resolved, 1);
    assert_eq!(repo.read("src/c.rs"), fixture("a_rust_add_fns", "weave"));
}

#[tokio::test(flavor = "current_thread")]
async fn the_file_resolved_before_a_cancel_can_be_accepted() {
    let repo = merged(&["src/a.rs", "src/b.rs"]).await;
    hooks::set_cancel(repo.repo().git_dir(), "src/b.rs", CancelAt::BeforeGit);
    run(&repo).await;
    let (writer, _) = repo.writer();
    let answer = writer
        .auto_accept(vec!["src/a.rs".to_owned()])
        .await
        .unwrap();
    assert_eq!(
        answer,
        AutoAccept {
            accepted: vec!["src/a.rs".to_owned()],
            ..AutoAccept::default()
        }
    );
    assert_eq!(
        common::status(&repo.repo()).unwrap().conflicted,
        ["src/b.rs"]
    );
    assert_eq!(
        repo.index_content("src/a.rs"),
        fixture("a_rust_add_fns", "weave")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_file_resolved_before_a_cancel_can_be_put_back() {
    let repo = merged(&["src/a.rs", "src/b.rs"]).await;
    let before = repo.read("src/a.rs");
    hooks::set_cancel(repo.repo().git_dir(), "src/b.rs", CancelAt::BeforeGit);
    run(&repo).await;
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.auto_put_back("src/a.rs", false).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/a.rs"), before);
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    assert!(!store(&repo).exists());
}

//! Automatic resolution on real conflicts made by real Git: the run, the read of what it
//! resolved, accepting, putting a conflict back, and what it keeps under the git
//! directory.

use std::path::PathBuf;
use std::time::Duration;

use crate::common::{self, TestRepo, symlink};
use perseus_core::ErrorKind;
use perseus_core::read::status::OpKind;
use perseus_core::resolve::ops::{auto_resolved, hooks};
use perseus_core::resolve::{AutoOutcome, KeptSide, LeftReason, NotTried, PutBack};
use perseus_core::write::{FastForward, OpOutcome};

fn fixture(case: &str, file: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/auto_resolve")
        .join(case)
        .join(file);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The trial case `case` at `path`: base, ours, theirs.
fn sides(case: &str) -> [Vec<u8>; 3] {
    ["base", "ours", "theirs"].map(|f| fixture(case, f))
}

/// A repository whose `main` holds each file's `ours` and whose `other` holds its
/// `theirs`, both from a commit holding its `base`; `main` checked out.
fn diverged(files: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::new();
    repo.write("keep.txt", b"keep\n");
    for (path, case) in files {
        repo.write(path, &sides(case)[0]);
    }
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for (path, case) in files {
        repo.write(path, &sides(case)[2]);
    }
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    for (path, case) in files {
        repo.write(path, &sides(case)[1]);
    }
    repo.commit("ours");
    repo
}

/// [`diverged`], merged: stopped with conflicts.
async fn merged(files: &[(&str, &str)]) -> TestRepo {
    let repo = diverged(files);
    let (writer, _) = repo.writer();
    let outcome = writer.merge("other", FastForward::Never).await.unwrap();
    assert_eq!(outcome, OpOutcome::Conflicts);
    repo
}

const ADD_FNS: (&str, &str) = ("src/lib.rs", "a_rust_add_fns");
const REAL: (&str, &str) = ("src/real.rs", "d_rust_real_conflict");

fn conflicted(repo: &TestRepo) -> Vec<String> {
    common::status(&repo.repo()).unwrap().conflicted
}

fn store(repo: &TestRepo) -> PathBuf {
    repo.path().join(".git/perseus/auto-resolve")
}

#[tokio::test(flavor = "current_thread")]
async fn a_run_writes_what_it_resolves_and_leaves_the_rest() {
    let repo = merged(&[ADD_FNS, REAL]).await;
    let before_real = repo.read("src/real.rs");
    let before_lib = repo.read("src/lib.rs");
    let (writer, oplog) = repo.writer();
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(run.resolved, 1);
    let paths: Vec<_> = run.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs", "src/real.rs"]);
    let AutoOutcome::Resolved { kept, .. } = &run.files[0].outcome else {
        panic!("{:?}", run.files[0]);
    };
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0].side, KeptSide::Ours);
    assert_eq!(
        run.files[1].outcome,
        AutoOutcome::Left {
            reason: LeftReason::NotClean
        }
    );
    // The resolved file holds the merge; the other is as Git wrote it.
    assert_eq!(repo.read("src/lib.rs"), fixture("a_rust_add_fns", "weave"));
    assert_ne!(repo.read("src/lib.rs"), before_lib);
    assert_eq!(repo.read("src/real.rs"), before_real);
    // Both stay conflicted until accepted: Continue cannot commit them.
    assert_eq!(conflicted(&repo), ["src/lib.rs", "src/real.rs"]);
    // The read sees the one resolved file.
    let resolved = auto_resolved(&repo.repo()).unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].path, "src/lib.rs");
    assert_eq!(&resolved[0].kept, kept);
    // One log line in the app's words, with counts and no content.
    let log = oplog.list();
    assert_eq!(log.len(), 1, "{log:?}");
    assert_eq!(
        log[0].command,
        "Resolved 1 of 2 conflicted files automatically; none is accepted yet."
    );
    assert!(log[0].output.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn accepting_marks_the_file_resolved_and_keeps_what_was_kept_for_the_stop() {
    let repo = merged(&[ADD_FNS, REAL]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    assert!(store(&repo).exists());
    writer.conflict_mark_resolved("src/lib.rs").await.unwrap();
    assert_eq!(conflicted(&repo), ["src/real.rs"]);
    assert_eq!(
        repo.index_content("src/lib.rs"),
        fixture("a_rust_add_fns", "weave")
    );
    // No longer conflicted: not listed as waiting to be accepted.
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    // Its entry and saved bytes stay until the stop ends, for the undo of the mark.
    assert!(store(&repo).exists());
    // A put back finds no conflict to put back.
    let err = writer.auto_put_back("src/lib.rs", true).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(repo.read("src/lib.rs"), fixture("a_rust_add_fns", "weave"));
}

#[tokio::test(flavor = "current_thread")]
async fn putting_the_conflict_back_restores_the_bytes_from_before() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
    assert_eq!(conflicted(&repo), ["src/lib.rs"]);
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    assert!(!store(&repo).exists());
    // Nothing left to put back.
    let err = writer.auto_put_back("src/lib.rs", false).await.unwrap_err();
    assert!(
        err.message.contains("not resolved automatically"),
        "{}",
        err.message
    );
}

#[tokio::test(flavor = "current_thread")]
async fn putting_back_a_file_changed_since_asks_first() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    repo.write("src/lib.rs", b"edited by hand\n");
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Changed
    );
    assert_eq!(
        repo.read("src/lib.rs"),
        b"edited by hand\n",
        "nothing changed"
    );
    // A changed file is no longer one resolved automatically and not accepted.
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    assert_eq!(
        writer.auto_put_back("src/lib.rs", true).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
}

#[tokio::test(flavor = "current_thread")]
async fn a_second_run_leaves_files_resolved_earlier_alone() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    let again = writer.auto_resolve(None).await.unwrap();
    assert_eq!(again.resolved, 0);
    assert_eq!(
        again.files[0].outcome,
        AutoOutcome::NotTried {
            why: NotTried::AlreadyResolved
        }
    );
    // The bytes kept are still the ones from before the first run.
    writer.auto_put_back("src/lib.rs", false).await.unwrap();
    assert_eq!(repo.read("src/lib.rs"), before);
}

#[tokio::test(flavor = "current_thread")]
async fn only_the_paths_asked_for_and_listed_now_are_tried() {
    let repo = merged(&[ADD_FNS, ("src/two.rs", "a_rust_add_fns")]).await;
    let before_two = repo.read("src/two.rs");
    let (writer, _) = repo.writer();
    let asked = vec![
        "src/lib.rs".to_owned(),
        "keep.txt".to_owned(),
        "src/../src/two.rs".to_owned(),
        "src/missing.rs".to_owned(),
    ];
    let run = writer.auto_resolve(Some(asked)).await.unwrap();
    let paths: Vec<_> = run.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["src/lib.rs"]);
    assert_eq!(repo.read("src/two.rs"), before_two);
    assert_eq!(repo.read("keep.txt"), b"keep\n");
}

#[tokio::test(flavor = "current_thread")]
async fn the_file_and_time_limits_leave_the_rest() {
    let repo = merged(&[ADD_FNS, ("src/two.rs", "a_rust_add_fns")]).await;
    let git_dir = repo.repo().git_dir().to_path_buf();
    let (writer, _) = repo.writer();
    hooks::set_limits(&git_dir, 1, Duration::from_secs(3600));
    let run = writer.auto_resolve(None).await.unwrap();
    assert!(matches!(run.files[0].outcome, AutoOutcome::Resolved { .. }));
    assert_eq!(
        run.files[1].outcome,
        AutoOutcome::NotTried {
            why: NotTried::OverLimit
        }
    );
    // A time limit already reached: nothing more is tried (no waiting in the test).
    hooks::set_limits(&git_dir, 200, Duration::ZERO);
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(
        run.files[1].outcome,
        AutoOutcome::Left {
            reason: LeftReason::OutOfTime
        }
    );
    assert_eq!(run.resolved, 0);
}

/// A function returning a bracket-free chain of 100,000 terms, its first two on their own
/// lines: `first` and `second` are those two terms.
fn deep_chain(first: &str, second: &str) -> Vec<u8> {
    format!(
        "export function g() {{\n  return ({first} +\n    {second}){};\n}}\n",
        "+a".repeat(100_000)
    )
    .into_bytes()
}

#[tokio::test(flavor = "current_thread")]
async fn a_file_that_nests_too_deep_is_left_and_the_others_are_resolved() {
    let repo = TestRepo::new();
    repo.write("deep.ts", &deep_chain("b", "c"));
    repo.write("src/lib.rs", &sides("a_rust_add_fns")[0]);
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("deep.ts", &deep_chain("b", "e"));
    repo.write("src/lib.rs", &sides("a_rust_add_fns")[2]);
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.write("deep.ts", &deep_chain("d", "c"));
    repo.write("src/lib.rs", &sides("a_rust_add_fns")[1]);
    repo.commit("ours");
    let (writer, _) = repo.writer();
    let outcome = writer.merge("other", FastForward::Never).await.unwrap();
    assert_eq!(outcome, OpOutcome::Conflicts);
    let before = repo.read("deep.ts");
    let run = writer.auto_resolve(None).await.unwrap();
    let paths: Vec<_> = run.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["deep.ts", "src/lib.rs"]);
    assert_eq!(
        run.files[0].outcome,
        AutoOutcome::Left {
            reason: LeftReason::TooDeep
        }
    );
    assert!(matches!(run.files[1].outcome, AutoOutcome::Resolved { .. }));
    assert_eq!(run.resolved, 1);
    // Left as Git wrote it, and still conflicted for the person.
    assert_eq!(repo.read("deep.ts"), before);
    assert_eq!(conflicted(&repo), ["deep.ts", "src/lib.rs"]);
}

#[tokio::test(flavor = "current_thread")]
async fn files_not_changed_on_both_sides_or_not_regular_are_not_tried() {
    let repo = TestRepo::new();
    repo.write("gone.rs", b"fn a() {}\n");
    symlink("target-a", &repo.path().join("link.rs"));
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("gone.rs", b"fn a() { 1; }\n");
    std::fs::remove_file(repo.path().join("link.rs")).unwrap();
    symlink("target-b", &repo.path().join("link.rs"));
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["rm", "-q", "gone.rs"]);
    std::fs::remove_file(repo.path().join("link.rs")).unwrap();
    symlink("target-c", &repo.path().join("link.rs"));
    repo.commit("ours");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Conflicts
    );
    let run = writer.auto_resolve(None).await.unwrap();
    let outcomes: Vec<_> = run
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.outcome.clone()))
        .collect();
    assert_eq!(
        outcomes,
        [
            (
                "gone.rs",
                AutoOutcome::NotTried {
                    why: NotTried::NotBothChanged
                }
            ),
            (
                "link.rs",
                AutoOutcome::NotTried {
                    why: NotTried::NotAFile
                }
            ),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_working_file_reached_through_a_symbolic_link_is_not_tried() {
    let repo = merged(&[("src/lib.rs", "a_rust_add_fns")]).await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("lib.rs"), b"outside\n").unwrap();
    let src = repo.path().join("src");
    std::fs::rename(&src, repo.path().join("src-moved")).unwrap();
    symlink(outside.path().to_str().unwrap(), &src);
    let (writer, _) = repo.writer();
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(
        run.files[0].outcome,
        AutoOutcome::NotTried {
            why: NotTried::NotAFile
        }
    );
    assert_eq!(
        std::fs::read(outside.path().join("lib.rs")).unwrap(),
        b"outside\n"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_record_is_untrusted_input() {
    let repo = merged(&[ADD_FNS, REAL]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    let record = store(&repo).join("record.json");
    let good = std::fs::read_to_string(&record).unwrap();
    // A path that is not conflicted, written into the record, does not count.
    let forged = good.replace("src/lib.rs", "keep.txt");
    std::fs::write(&record, forged).unwrap();
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    let err = writer.auto_put_back("keep.txt", true).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(repo.read("keep.txt"), b"keep\n");
    // A malformed record is an empty one, not an error.
    std::fs::write(&record, b"{ not json").unwrap();
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(run.files.len(), 2);
}

#[tokio::test(flavor = "current_thread")]
async fn what_was_kept_goes_when_the_operation_ends() {
    // Abort.
    let repo = merged(&[ADD_FNS, REAL]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.op_abort().await.unwrap();
    assert!(!store(&repo).exists());
    // Continue to the end.
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.conflict_mark_resolved("src/lib.rs").await.unwrap();
    std::fs::create_dir_all(store(&repo)).unwrap();
    std::fs::write(store(&repo).join("record.json"), b"{}").unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert!(!store(&repo).exists());
}

#[tokio::test(flavor = "current_thread")]
async fn a_skip_to_the_next_stop_drops_the_last_stops_record() {
    let repo = diverged(&[ADD_FNS]);
    // A second commit on main that conflicts again with `other`.
    repo.write("src/lib.rs", &fixture("d_rust_real_conflict", "ours"));
    repo.commit("ours again");
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(run.resolved, 1);
    assert_eq!(
        writer.op_skip(false).await.unwrap(),
        OpOutcome::Conflicts,
        "the second commit stops too"
    );
    assert!(!store(&repo).exists());
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_is_tried_with_no_operation_in_progress_and_a_stale_folder_goes() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    // The merge ends in a terminal: the folder stays behind.
    repo.git(&["merge", "--abort"]);
    assert!(store(&repo).exists());
    assert!(
        auto_resolved(&repo.repo()).unwrap().is_empty(),
        "a read removes nothing"
    );
    assert!(store(&repo).exists());
    let err = writer.auto_resolve(None).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(!store(&repo).exists());
}

#[tokio::test(flavor = "current_thread")]
async fn a_rebase_resolves_with_gits_own_sides() {
    let repo = diverged(&[ADD_FNS]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    assert_eq!(
        common::status(&repo.repo()).unwrap().in_progress,
        Some(OpKind::Rebase)
    );
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(run.resolved, 1);
    let text = String::from_utf8(repo.read("src/lib.rs")).unwrap();
    assert!(text.contains("fn b()") && text.contains("fn c()"), "{text}");
}

/// Taking a side keeps the record for the stop, for the undo of the take; the file, no
/// longer conflicted, is not listed and cannot be put back.
#[tokio::test(flavor = "current_thread")]
async fn taking_a_side_keeps_what_was_kept_for_the_stop() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer
        .conflict_take("src/lib.rs", perseus_core::write::ConflictSide::Theirs)
        .await
        .unwrap();
    assert!(store(&repo).exists());
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    let err = writer.auto_put_back("src/lib.rs", true).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(repo.read("src/lib.rs"), fixture("a_rust_add_fns", "theirs"));
}

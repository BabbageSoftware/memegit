//! Accepting files resolved automatically is checked by the core: only a file still
//! conflicted, recorded for this conflict and holding exactly what was written is marked
//! resolved. A record of another conflict is never used. Failures keep their kind.

use std::path::PathBuf;

use crate::common::{self, TestRepo};
use perseus_core::ErrorKind;
use perseus_core::resolve::ops::auto_resolved;
use perseus_core::resolve::{
    ACCEPT_REFUSED, AutoAccept, AutoOutcome, NOT_CONFLICTED, NotTried, PutBack,
};
use perseus_core::write::{FastForward, OpOutcome};

fn fixture(case: &str, file: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/auto_resolve")
        .join(case)
        .join(file);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// `files` (path, trial case) merged: stopped with conflicts.
async fn merged(files: &[(&str, &str)]) -> TestRepo {
    let repo = TestRepo::new();
    repo.write("keep.txt", b"keep\n");
    let commit = |side: &str, msg: &str| {
        for (path, case) in files {
            repo.write(path, &fixture(case, side));
        }
        repo.commit(msg);
    };
    commit("base", "base");
    repo.git(&["switch", "-q", "-c", "other"]);
    commit("theirs", "theirs");
    repo.git(&["switch", "-q", "main"]);
    commit("ours", "ours");
    let (writer, _) = repo.writer();
    let outcome = writer.merge("other", FastForward::Never).await.unwrap();
    assert_eq!(outcome, OpOutcome::Conflicts);
    repo
}

const ADD_FNS: (&str, &str) = ("src/lib.rs", "a_rust_add_fns");
const IMPORTS: (&str, &str) = ("src/imports.ts", "b_ts_imports");
const REAL: (&str, &str) = ("src/real.rs", "d_rust_real_conflict");

fn conflicted(repo: &TestRepo) -> Vec<String> {
    common::status(&repo.repo()).unwrap().conflicted
}

fn record(repo: &TestRepo) -> PathBuf {
    repo.path().join(".git/perseus/auto-resolve/record.json")
}

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|p| (*p).to_owned()).collect()
}

#[tokio::test(flavor = "current_thread")]
async fn accepting_marks_only_files_still_as_written() {
    let repo = merged(&[ADD_FNS, IMPORTS, REAL]).await;
    let (writer, _) = repo.writer();
    assert_eq!(writer.auto_resolve(None).await.unwrap().resolved, 2);
    // One resolved file changed by hand since.
    let mut changed = repo.read("src/imports.ts");
    changed.extend_from_slice(b"// mine\n");
    repo.write("src/imports.ts", &changed);
    let answer = writer
        .auto_accept(paths(&["src/lib.rs", "src/imports.ts", "src/real.rs"]))
        .await
        .unwrap();
    assert_eq!(
        answer,
        AutoAccept {
            accepted: paths(&["src/lib.rs"]),
            changed: paths(&["src/imports.ts", "src/real.rs"]),
            not_conflicted: vec![],
            failed: vec![],
        }
    );
    // Nothing staged for the refused files: still conflicted.
    assert_eq!(conflicted(&repo), ["src/imports.ts", "src/real.rs"]);
    assert_eq!(
        repo.index_content("src/lib.rs"),
        fixture("a_rust_add_fns", "weave")
    );
    assert_eq!(
        ACCEPT_REFUSED,
        "The file changed since it was resolved automatically. Open it and check it."
    );
}

/// Each path not accepted is answered by its true kind, and a failure for one path stops
/// none of the others.
#[tokio::test(flavor = "current_thread")]
async fn each_path_not_accepted_is_answered_by_its_kind() {
    let repo = merged(&[ADD_FNS, IMPORTS, REAL]).await;
    let (writer, _) = repo.writer();
    assert_eq!(writer.auto_resolve(None).await.unwrap().resolved, 2);
    // Resolved by hand meanwhile: no longer in conflict.
    writer
        .conflict_mark_resolved("src/imports.ts")
        .await
        .unwrap();
    let answer = writer
        .auto_accept(paths(&[
            "../outside.rs",
            "src/imports.ts",
            "src/real.rs",
            "src/lib.rs",
        ]))
        .await
        .unwrap();
    assert_eq!(answer.accepted, ["src/lib.rs"]);
    assert_eq!(answer.changed, ["src/real.rs"]);
    assert_eq!(answer.not_conflicted, ["src/imports.ts"]);
    assert_eq!(answer.failed.len(), 1, "{answer:?}");
    assert_eq!(answer.failed[0].path, "../outside.rs");
    assert!(!answer.failed[0].message.is_empty());
    assert_eq!(NOT_CONFLICTED, "The file is no longer in conflict.");
}

/// One record entry that does not read is dropped; the others are still listed.
#[tokio::test(flavor = "current_thread")]
async fn an_unreadable_record_entry_does_not_hide_the_others() {
    let repo = merged(&[ADD_FNS, IMPORTS]).await;
    let (writer, _) = repo.writer();
    assert_eq!(writer.auto_resolve(None).await.unwrap().resolved, 2);
    let text = std::fs::read_to_string(record(&repo)).unwrap();
    let bad = text.replacen("\"files\":[", "\"files\":[{\"path\":7},", 1);
    assert_ne!(bad, text);
    std::fs::write(record(&repo), bad).unwrap();
    let mut listed: Vec<String> = auto_resolved(&repo.repo())
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    listed.sort();
    assert_eq!(listed, ["src/imports.ts", "src/lib.rs"]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_record_of_another_conflict_is_never_used() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    assert_eq!(auto_resolved(&repo.repo()).unwrap().len(), 1);
    // The record's stage ids no longer those of the index: another conflict's record.
    let text = std::fs::read_to_string(record(&repo)).unwrap();
    let ours = repo.git(&["rev-parse", ":2:src/lib.rs"]);
    assert!(text.contains(&ours), "{text}");
    std::fs::write(record(&repo), text.replace(&ours, &"0".repeat(40))).unwrap();
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
    let answer = writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    assert_eq!(answer.changed, ["src/lib.rs"]);
    assert_eq!(conflicted(&repo), ["src/lib.rs"]);
    let err = writer.auto_put_back("src/lib.rs", true).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    // The file is tried again, not taken as resolved: it no longer holds what Git left.
    let run = writer.auto_resolve(None).await.unwrap();
    assert_ne!(
        run.files[0].outcome,
        AutoOutcome::NotTried {
            why: NotTried::AlreadyResolved
        }
    );
    assert_eq!(run.resolved, 0);
}

#[tokio::test(flavor = "current_thread")]
async fn a_disk_failure_is_said_as_one() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    // The folder the run keeps its files in cannot be made.
    let folder = repo.path().join(".git/perseus/auto-resolve");
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(&folder, b"a file").unwrap();
    let (writer, _) = repo.writer();
    let run = writer.auto_resolve(None).await.unwrap();
    let AutoOutcome::Failed { message } = &run.files[0].outcome else {
        panic!("{run:?}");
    };
    assert!(message.contains("src/lib.rs"), "{message}");
    assert_eq!(run.resolved, 0);
    assert_eq!(repo.read("src/lib.rs"), before);
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_read_only_file_is_not_replaced() {
    use std::os::unix::fs::PermissionsExt;
    let repo = merged(&[ADD_FNS]).await;
    let file = repo.path().join("src/lib.rs");
    let before = repo.read("src/lib.rs");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    let (writer, _) = repo.writer();
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(
        run.files[0].outcome,
        AutoOutcome::NotTried {
            why: NotTried::ReadOnly
        }
    );
    assert_eq!(repo.read("src/lib.rs"), before);
    assert!(!repo.path().join(".git/perseus/auto-resolve").exists());
}

fn store(repo: &TestRepo) -> PathBuf {
    repo.path().join(".git/perseus/auto-resolve")
}

/// The saved bytes kept in the store, one file per path written.
fn saved_files(repo: &TestRepo) -> usize {
    std::fs::read_dir(store(repo)).map_or(0, |dir| {
        dir.filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".orig"))
            .count()
    })
}

fn listed(repo: &TestRepo) -> Vec<String> {
    auto_resolved(&repo.repo())
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect()
}

/// Undoing an accept leaves the state before it: the file is listed again as resolved
/// automatically, and its conflict can be put back byte for byte.
#[tokio::test(flavor = "current_thread")]
async fn undoing_an_accept_leaves_the_file_resolved_automatically_again() {
    let repo = merged(&[ADD_FNS, REAL]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    let answer = writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    assert_eq!(answer.accepted, ["src/lib.rs"]);
    // While accepted it is not conflicted, so not listed as waiting to be accepted.
    assert_eq!(conflicted(&repo), ["src/real.rs"]);
    assert!(listed(&repo).is_empty());
    common::undo_newest(&writer).await.unwrap();
    assert_eq!(conflicted(&repo), ["src/lib.rs", "src/real.rs"]);
    assert_eq!(repo.read("src/lib.rs"), fixture("a_rust_add_fns", "weave"));
    assert_eq!(listed(&repo), ["src/lib.rs"]);
    assert_eq!(saved_files(&repo), 1);
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
    assert_eq!(conflicted(&repo), ["src/lib.rs", "src/real.rs"]);
    assert!(!store(&repo).exists());
}

#[tokio::test(flavor = "current_thread")]
async fn an_accept_undone_can_be_accepted_again() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    common::undo_newest(&writer).await.unwrap();
    let answer = writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    assert_eq!(
        answer,
        AutoAccept {
            accepted: paths(&["src/lib.rs"]),
            ..AutoAccept::default()
        }
    );
    assert!(conflicted(&repo).is_empty());
    assert_eq!(
        repo.index_content("src/lib.rs"),
        fixture("a_rust_add_fns", "weave")
    );
}

/// What an accepted file kept lives as long as the stop: it goes when the operation
/// continues to its end, is aborted, is concluded by a commit, or moves to its next stop.
#[tokio::test(flavor = "current_thread")]
async fn what_an_accepted_file_kept_goes_with_the_stop() {
    // Continued to its end.
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert!(!store(&repo).exists());
    // Aborted.
    let repo = merged(&[ADD_FNS, REAL]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    writer.op_abort().await.unwrap();
    assert!(!store(&repo).exists());
    // Concluded by a commit.
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    writer.commit("Merge other", false).await.unwrap();
    assert_eq!(common::status(&repo.repo()).unwrap().in_progress, None);
    assert!(!store(&repo).exists());
}

/// A rebase continued to its next stop drops what the last stop's accepted file kept.
#[tokio::test(flavor = "current_thread")]
async fn a_continue_to_the_next_stop_drops_what_an_accepted_file_kept() {
    let repo = TestRepo::new();
    repo.write("keep.txt", b"keep\n");
    repo.write("src/lib.rs", &fixture("a_rust_add_fns", "base"));
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("src/lib.rs", &fixture("a_rust_add_fns", "theirs"));
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.write("src/lib.rs", &fixture("a_rust_add_fns", "ours"));
    repo.commit("ours");
    // A second commit on main that conflicts again with `other`.
    repo.write("src/lib.rs", &fixture("d_rust_real_conflict", "ours"));
    repo.commit("ours again");
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    assert_eq!(writer.auto_resolve(None).await.unwrap().resolved, 1);
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    assert!(store(&repo).exists());
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts,
        "the second commit stops too"
    );
    assert!(!store(&repo).exists());
    assert!(listed(&repo).is_empty());
}

/// After an accept is undone and the file is changed, putting the conflict back asks first,
/// as for any file changed since it was resolved.
#[tokio::test(flavor = "current_thread")]
async fn after_an_undone_accept_a_changed_file_is_put_back_only_when_confirmed() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    common::undo_newest(&writer).await.unwrap();
    repo.write("src/lib.rs", b"edited by hand\n");
    assert!(listed(&repo).is_empty());
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Changed
    );
    assert_eq!(repo.read("src/lib.rs"), b"edited by hand\n");
    assert_eq!(
        writer.auto_put_back("src/lib.rs", true).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
}

/// A file edited by hand after the run and marked resolved: the undo of the mark leaves it
/// conflicted with the person's edits, not listed and not accepted, and its conflict is put
/// back over the edits only when the person confirms.
#[tokio::test(flavor = "current_thread")]
async fn undoing_a_mark_resolved_of_a_file_edited_by_hand_keeps_the_edits_safe() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    repo.write("src/lib.rs", b"edited by hand\n");
    writer.conflict_mark_resolved("src/lib.rs").await.unwrap();
    common::undo_newest(&writer).await.unwrap();
    assert_eq!(conflicted(&repo), ["src/lib.rs"]);
    assert_eq!(repo.read("src/lib.rs"), b"edited by hand\n");
    assert!(listed(&repo).is_empty());
    let answer = writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    assert_eq!(answer.changed, ["src/lib.rs"]);
    assert_eq!(conflicted(&repo), ["src/lib.rs"]);
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Changed
    );
    assert_eq!(repo.read("src/lib.rs"), b"edited by hand\n");
    assert_eq!(
        writer.auto_put_back("src/lib.rs", true).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
}

/// A file marked resolved by hand while it still holds what the run wrote is an accept by
/// another button: its undo lists it again.
#[tokio::test(flavor = "current_thread")]
async fn undoing_a_mark_resolved_of_a_file_as_written_lists_it_again() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.conflict_mark_resolved("src/lib.rs").await.unwrap();
    assert!(listed(&repo).is_empty());
    common::undo_newest(&writer).await.unwrap();
    assert_eq!(listed(&repo), ["src/lib.rs"]);
    assert_eq!(saved_files(&repo), 1);
}

/// Every file accepted, then the operation ends outside the app: the next write in the app
/// that is not a staging one removes what the stop kept.
#[tokio::test(flavor = "current_thread")]
async fn after_an_operation_ended_outside_the_app_the_next_write_removes_what_was_kept() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    // The merge concluded in a terminal.
    repo.git(&["commit", "-q", "--no-edit"]);
    assert_eq!(common::status(&repo.repo()).unwrap().in_progress, None);
    assert!(store(&repo).exists());
    writer.branch_create("later", "HEAD", false).await.unwrap();
    assert!(!store(&repo).exists());
}

/// A write that is not a staging one, made at the stop without moving it, keeps what the
/// stop kept.
#[tokio::test(flavor = "current_thread")]
async fn a_write_that_keeps_the_stop_keeps_what_was_kept() {
    let repo = merged(&[ADD_FNS, IMPORTS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    writer.branch_create("later", "HEAD", false).await.unwrap();
    assert_eq!(listed(&repo), ["src/imports.ts"]);
    assert_eq!(saved_files(&repo), 2);
}

/// After an accept is undone, a new run takes the file as already resolved and keeps its
/// entry and saved bytes.
#[tokio::test(flavor = "current_thread")]
async fn a_run_after_an_undone_accept_takes_the_file_as_already_resolved() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer.auto_accept(paths(&["src/lib.rs"])).await.unwrap();
    common::undo_newest(&writer).await.unwrap();
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(
        run.files[0].outcome,
        AutoOutcome::NotTried {
            why: NotTried::AlreadyResolved
        }
    );
    assert_eq!(listed(&repo), ["src/lib.rs"]);
    assert_eq!(saved_files(&repo), 1);
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
}

/// Undoing a side taken on a file resolved automatically leaves it resolved automatically
/// again, with its conflict to put back.
#[tokio::test(flavor = "current_thread")]
async fn undoing_a_side_taken_lists_the_file_again() {
    let repo = merged(&[ADD_FNS]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    writer
        .conflict_take("src/lib.rs", perseus_core::write::ConflictSide::Theirs)
        .await
        .unwrap();
    assert!(listed(&repo).is_empty());
    common::undo_newest(&writer).await.unwrap();
    assert_eq!(conflicted(&repo), ["src/lib.rs"]);
    assert_eq!(repo.read("src/lib.rs"), fixture("a_rust_add_fns", "weave"));
    assert_eq!(listed(&repo), ["src/lib.rs"]);
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
}

/// Undoing a side taken on a file the person edited after the run: not listed, and put
/// back asks first.
#[tokio::test(flavor = "current_thread")]
async fn undoing_a_side_taken_on_an_edited_file_keeps_the_edits_safe() {
    let repo = merged(&[ADD_FNS]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    repo.write("src/lib.rs", b"edited by hand\n");
    writer
        .conflict_take("src/lib.rs", perseus_core::write::ConflictSide::Ours)
        .await
        .unwrap();
    common::undo_newest(&writer).await.unwrap();
    assert_eq!(conflicted(&repo), ["src/lib.rs"]);
    assert_eq!(repo.read("src/lib.rs"), b"edited by hand\n");
    assert!(listed(&repo).is_empty());
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Changed
    );
    assert_eq!(repo.read("src/lib.rs"), b"edited by hand\n");
}

/// What automatic resolution kept while the app was called memegit (up to 0.2.5), in
/// `.git/memegit/auto-resolve`, is read while the new folder is absent: the file is listed,
/// its conflict can be put back, and the old folder goes with its last entry.
#[tokio::test(flavor = "current_thread")]
async fn what_the_app_kept_before_its_rename_is_still_put_back() {
    let repo = merged(&[ADD_FNS, REAL]).await;
    let before = repo.read("src/lib.rs");
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    drop(writer);
    let old = repo.path().join(".git/memegit/auto-resolve");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    std::fs::rename(store(&repo), &old).unwrap();

    assert_eq!(listed(&repo), ["src/lib.rs"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.auto_put_back("src/lib.rs", false).await.unwrap(),
        PutBack::Done
    );
    assert_eq!(repo.read("src/lib.rs"), before);
    assert_eq!(conflicted(&repo), ["src/lib.rs", "src/real.rs"]);
    assert!(!old.exists());
    assert!(!store(&repo).exists());
}

/// The new folder wins over the old one, and a link at the old name is never followed.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn the_old_folder_is_not_read_beside_the_new_one_nor_through_a_link() {
    let repo = merged(&[ADD_FNS, REAL]).await;
    let (writer, _) = repo.writer();
    writer.auto_resolve(None).await.unwrap();
    drop(writer);
    let old = repo.path().join(".git/memegit/auto-resolve");
    std::fs::create_dir_all(old.parent().unwrap()).unwrap();
    // A copy at the old name while the new folder holds an empty record: not listed.
    let copy = |from: &std::path::Path, to: &std::path::Path| {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    };
    copy(&store(&repo), &old);
    std::fs::write(record(&repo), b"{}").unwrap();
    assert!(listed(&repo).is_empty());
    // A link at the old name, with no new folder: not listed either.
    std::fs::remove_dir_all(store(&repo)).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("kept");
    std::fs::rename(&old, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &old).unwrap();
    assert!(listed(&repo).is_empty());
}

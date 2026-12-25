//! Accepting files resolved automatically is checked by the core: only a file still
//! conflicted, recorded for this conflict and holding exactly what was written is marked
//! resolved. A record of another conflict is never used. Failures keep their kind.

mod common;

use std::path::PathBuf;

use common::TestRepo;
use memegit_core::ErrorKind;
use memegit_core::resolve::ops::auto_resolved;
use memegit_core::resolve::{ACCEPT_REFUSED, AutoAccept, AutoOutcome, NOT_CONFLICTED, NotTried};
use memegit_core::write::{FastForward, OpOutcome};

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
    let (writer, _) = repo.clean_writer();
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
    repo.path().join(".git/memegit/auto-resolve/record.json")
}

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|p| (*p).to_owned()).collect()
}

#[tokio::test(flavor = "current_thread")]
async fn accepting_marks_only_files_still_as_written() {
    let repo = merged(&[ADD_FNS, IMPORTS, REAL]).await;
    let (writer, _) = repo.clean_writer();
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
    let (writer, _) = repo.clean_writer();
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
    let (writer, _) = repo.clean_writer();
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
    let (writer, _) = repo.clean_writer();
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
    let folder = repo.path().join(".git/memegit/auto-resolve");
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(&folder, b"a file").unwrap();
    let (writer, _) = repo.clean_writer();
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
    let (writer, _) = repo.clean_writer();
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(
        run.files[0].outcome,
        AutoOutcome::NotTried {
            why: NotTried::ReadOnly
        }
    );
    assert_eq!(repo.read("src/lib.rs"), before);
    assert!(!repo.path().join(".git/memegit/auto-resolve").exists());
}

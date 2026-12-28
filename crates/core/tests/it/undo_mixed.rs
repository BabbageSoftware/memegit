//! Undo of the steps that need both references and files: reset mixed and hard, apply
//! and pop stash. Each step is made through the writer on a real repository and undone;
//! the state before the step must come back exactly. The `l…` tests pin cases where an
//! undo could lose work.

use crate::common::{TestRepo, newest, undo_newest};
use perseus_core::steps::{CannotUndo, StepKind, UndoLine, UndoState, UndoTarget};
use perseus_core::write::{OpOutcome, RepoWriter, ResetMode};

const STAGING: &str = "Puts the staging area back as it was.";
const PUT_INDEX: &str = "GitPerseus puts the saved staging area in place";
const HALF_WAY: &str = "The undo stopped half-way";

fn short(id: &str) -> &str {
    &id[..7]
}

fn line(text: &str, paths: &[&str]) -> UndoLine {
    UndoLine {
        text: text.into(),
        paths: paths.iter().map(|p| p.to_string()).collect(),
    }
}

/// The state of step `number`.
fn state_of(writer: &RepoWriter, number: u32) -> UndoState {
    writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == number)
        .expect("the step is kept")
        .undo
}

/// The newest step is the undo, and step `number` is undone.
fn assert_undone(writer: &RepoWriter, number: u32) {
    let steps = writer.steps().steps;
    assert_eq!(steps[0].kind, StepKind::Undo);
    assert_eq!(state_of(writer, number), UndoState::Undone);
}

/// The plan for the newest step, which must not be refused.
async fn plan(writer: &RepoWriter) -> perseus_core::steps::UndoPlan {
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    plan
}

/// The commit id and reflog message of `stash@{0}`.
fn stash_top(repo: &TestRepo) -> (String, String) {
    (
        repo.git(&["rev-parse", "stash@{0}"]),
        repo.git(&["log", "-g", "-1", "--format=%gs", "refs/stash"]),
    )
}

/// `main` with `base.txt` and `a.txt` committed as "base".
fn based() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo
}

#[tokio::test]
async fn undo_of_reset_mixed_puts_the_branch_and_the_staging_area_back() {
    let repo = based();
    let target = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", b"two\n");
    repo.write("b.txt", b"b\n");
    let tip = repo.commit("second");
    repo.write("a.txt", b"three, staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", b"three, staged, then edited\n");
    let (writer, _) = repo.writer();
    let before = repo.state();

    writer.reset(&target, ResetMode::Mixed).await.unwrap();
    let step = newest(&writer);
    assert_eq!(
        step.title,
        format!("Reset main to {} (mixed)", short(&target))
    );
    assert_ne!(repo.state(), before);

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines,
        vec![
            line(&format!("Moves main back to {}.", short(&tip)), &[]),
            line(STAGING, &[]),
        ]
    );
    assert_eq!(plan.commands.len(), 2);
    assert!(
        plan.commands[0].starts_with("git update-ref -m"),
        "{:?}",
        plan.commands
    );
    assert_eq!(plan.commands[1], PUT_INDEX);

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step.number);
}

#[tokio::test]
async fn undo_of_reset_hard_puts_back_branch_staging_area_and_uncommitted_changes() {
    let repo = based();
    repo.write("gone.txt", b"tracked, deleted on disk\n");
    repo.write("dir/deep.txt", b"tracked, its folder deleted on disk\n");
    let target = repo.commit("with gone");
    repo.write("a.txt", b"two\n");
    let tip = repo.commit("second");
    repo.write("a.txt", b"staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", b"staged, then edited\n");
    repo.write("s.txt", b"staged new\n");
    repo.git(&["add", "s.txt"]);
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    std::fs::remove_dir_all(repo.path().join("dir")).unwrap();
    repo.write("untouched.txt", b"untracked, not in the target\n");
    let (writer, _) = repo.writer();
    let before = repo.state();

    writer.reset(&target, ResetMode::Hard).await.unwrap();
    let step = newest(&writer);
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_ne!(repo.state(), before);

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines,
        vec![
            line(&format!("Moves main back to {}.", short(&tip)), &[]),
            line(STAGING, &[]),
            line("Puts back the content of 2 files:", &["a.txt", "s.txt"]),
            // The removal is said.
            line(
                "Deletes again the 2 files the reset brought back:",
                &["dir/deep.txt", "gone.txt"]
            ),
        ]
    );
    assert_eq!(
        plan.commands,
        vec![
            format!("git reset --quiet --keep --no-recurse-submodules --end-of-options {tip} --",),
            PUT_INDEX.to_string(),
            "GitPerseus writes the saved content of 2 files back".to_string(),
            "GitPerseus removes 2 files the step created".to_string(),
        ]
    );

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert!(!repo.path().join("dir").exists());
    assert_undone(&writer, step.number);
}

/// Six paths a hard reset to the target may overwrite or remove: an untracked and an
/// ignored file where the target has files, an untracked folder where the target has a
/// file, an untracked file where the target has a folder, a modified file and a staged new
/// file. Returns the repository and the target.
fn six_paths() -> (TestRepo, String) {
    let repo = TestRepo::new();
    repo.write(".gitignore", b"*.log\n");
    repo.write("base.txt", b"base\n");
    repo.write("m.txt", b"m\n");
    repo.write("u.txt", b"tracked in the target\n");
    repo.write("build.log", b"tracked in the target\n");
    repo.write("d", b"a file in the target\n");
    repo.write("p/q", b"under p in the target\n");
    repo.git(&["add", "-f", "build.log"]);
    let target = repo.commit("target");
    repo.git(&["rm", "-q", "--cached", "u.txt", "build.log", "d", "p/q"]);
    repo.git(&["commit", "-q", "-m", "untrack"]);
    for gone in ["u.txt", "build.log", "d"] {
        std::fs::remove_file(repo.path().join(gone)).unwrap();
    }
    std::fs::remove_dir_all(repo.path().join("p")).unwrap();

    repo.write("u.txt", b"untracked\n");
    repo.write("build.log", b"ignored\n");
    repo.write("d/x.txt", b"in an untracked folder\n");
    repo.write("p", b"an untracked file\n");
    repo.write("m.txt", b"m, modified\n");
    repo.write("s.txt", b"staged new\n");
    repo.git(&["add", "s.txt"]);
    (repo, target)
}

#[tokio::test]
async fn l3_hard_reset_over_untracked_ignored_files_and_a_folder_is_undone_whole() {
    let (repo, target) = six_paths();
    let (writer, _) = repo.writer();
    let before = repo.state();

    writer.reset(&target, ResetMode::Hard).await.unwrap();
    // Git overwrote or deleted every one of the six.
    assert_eq!(repo.read("u.txt"), b"tracked in the target\n");
    assert_eq!(repo.read("build.log"), b"tracked in the target\n");
    assert_eq!(repo.read("d"), b"a file in the target\n");
    assert_eq!(repo.read("p/q"), b"under p in the target\n");

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines[2],
        line(
            "Puts back the content of 6 files:",
            &["build.log", "d/x.txt", "m.txt", "p", "s.txt", "u.txt"]
        )
    );
    let step = newest(&writer).number;
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[tokio::test]
async fn l8_hard_reset_undo_whose_second_action_fails_then_finish_undo() {
    let repo = based();
    let target = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", b"two\n");
    let tip = repo.commit("second");
    repo.write("a.txt", b"uncommitted\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    let step = newest(&writer).number;

    // `reset --keep` takes `index.lock` itself, so the lock is made by a hook that runs
    // once the branch has moved: the reset succeeds and the index put finds the lock.
    repo.hook(
        "reference-transaction",
        "#!/bin/sh\ncat >/dev/null\n[ \"$1\" = committed ] && : > .git/index.lock\nexit 0\n",
    );
    let err = undo_newest(&writer).await.unwrap_err();
    assert!(err.message.starts_with(HALF_WAY), "{err:?}");
    assert_eq!(state_of(&writer, step), UndoState::PartlyUndone);
    assert_eq!(repo.git(&["rev-parse", "main"]), tip, "the branch is back");
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number, finish: true, .. } if number == step
    ));
    let plan = plan(&writer).await;
    assert_eq!(
        plan.title.as_deref(),
        Some(format!("Finish undo: Reset main to {} (hard)", short(&target)).as_str())
    );
    assert_eq!(
        plan.commands,
        vec![
            PUT_INDEX.to_string(),
            "GitPerseus writes the saved content of 1 file back".to_string(),
        ]
    );

    std::fs::remove_file(repo.path().join(".git/hooks/reference-transaction")).unwrap();
    std::fs::remove_file(repo.path().join(".git/index.lock")).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

/// The target has `p/q`; the person had an untracked file `p`. Returns the repository,
/// the target and the tip.
fn file_where_the_target_has_a_folder() -> (TestRepo, String, String) {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.write("p/q", b"under p in the target\n");
    let target = repo.commit("target");
    repo.git(&["rm", "-q", "--cached", "p/q"]);
    repo.git(&["commit", "-q", "-m", "untrack"]);
    let tip = repo.git(&["rev-parse", "HEAD"]);
    std::fs::remove_dir_all(repo.path().join("p")).unwrap();
    repo.write("p", b"an untracked file\n");
    (repo, target, tip)
}

#[tokio::test]
async fn a_hard_reset_undo_refuses_when_a_folder_the_reset_made_holds_a_new_file() {
    let (repo, target, _) = file_where_the_target_has_a_folder();
    let (writer, _) = repo.writer();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    let step = newest(&writer).number;

    repo.write("p/extra.txt", b"the person's\n");
    let moved = repo.state();
    let sentence = "Files Git does not track are where the undo would write: p/extra.txt. Move them away first.";
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    assert_eq!(undo_newest(&writer).await.unwrap_err().message, sentence);
    assert_eq!(repo.state(), moved);
    assert_eq!(state_of(&writer, step), UndoState::CanBeUndone);
}

#[tokio::test]
async fn a_hard_reset_undo_blocked_by_a_new_file_in_a_folder_the_reset_made_stops_half_way_and_can_be_finished()
 {
    for remove_the_folder in [false, true] {
        let (repo, target, tip) = file_where_the_target_has_a_folder();
        let (writer, _) = repo.writer();
        let before = repo.state();
        writer.reset(&target, ResetMode::Hard).await.unwrap();
        let step = newest(&writer).number;

        // The person's file appears after the checks, once `reset --keep` has moved the
        // branch (and removed `p/q` and its folder).
        repo.hook(
            "reference-transaction",
            "#!/bin/sh\ncat >/dev/null\n[ \"$1\" = committed ] && mkdir -p p && \
             printf \"the person's\\n\" > p/extra.txt\nexit 0\n",
        );
        let err = undo_newest(&writer).await.unwrap_err();
        assert!(err.message.starts_with(HALF_WAY), "{err:?}");
        assert_eq!(state_of(&writer, step), UndoState::PartlyUndone);
        assert_eq!(repo.git(&["rev-parse", "main"]), tip, "the branch is back");
        // Nothing written over or removed: the person's file is intact, `p` not written.
        assert_eq!(repo.read("p/extra.txt"), b"the person's\n");
        assert!(!repo.path().join("p/q").exists());
        std::fs::remove_file(repo.path().join(".git/hooks/reference-transaction")).unwrap();

        std::fs::remove_file(repo.path().join("p/extra.txt")).unwrap();
        if remove_the_folder {
            std::fs::remove_dir(repo.path().join("p")).unwrap();
        }
        undo_newest(&writer).await.unwrap();
        assert_eq!(
            repo.state(),
            before,
            "folder removed too: {remove_the_folder}"
        );
        assert_undone(&writer, step);
    }
}

/// A repository with one stash entry made from a clean `main`: `a.txt` modified,
/// `gone.txt` deleted, `n.txt` added and staged, `u/new.txt` untracked. The tree is clean.
fn stashed() -> TestRepo {
    let repo = based();
    repo.write("gone.txt", b"tracked\n");
    repo.commit("gone");
    repo.write("a.txt", b"stashed\n");
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    repo.write("n.txt", b"new, staged\n");
    repo.git(&["add", "n.txt"]);
    repo.write("u/new.txt", b"untracked\n");
    repo.git(&["stash", "push", "-q", "--include-untracked"]);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    repo
}

const STASH_PATHS: [&str; 4] = ["a.txt", "gone.txt", "n.txt", "u/new.txt"];

#[tokio::test]
async fn undo_of_apply_from_a_clean_tree_puts_the_files_back_and_keeps_the_entry() {
    let repo = stashed();
    let (oid, _) = stash_top(&repo);
    let (writer, _) = repo.writer();
    let before = repo.state();

    assert_eq!(writer.stash_apply(0, &oid).await.unwrap(), OpOutcome::Done);
    let step = newest(&writer);
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_ne!(repo.state(), before);

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines,
        vec![
            line("Puts back the 4 files the stash changed:", &STASH_PATHS),
            line(STAGING, &[]),
        ]
    );
    assert_eq!(
        plan.commands,
        vec![
            PUT_INDEX.to_string(),
            "git restore --worktree --no-recurse-submodules --pathspec-from-file=- --pathspec-file-nul --".to_string(),
            "GitPerseus removes 2 files the step created".to_string(),
        ]
    );

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert!(
        !repo.path().join("u").exists(),
        "the folder it made is gone"
    );
    assert_undone(&writer, step.number);
}

/// A pop of an entry below the top comes back at the top, and the dialog says so.
#[tokio::test]
async fn undo_of_a_pop_below_the_top_says_where_the_entry_comes_back() {
    let repo = stashed();
    repo.write("b.txt", b"stashed on top\n");
    repo.git(&["add", "b.txt"]);
    repo.git(&["stash", "push", "-q"]);
    let oid = repo.git(&["rev-parse", "stash@{1}"]);
    let message = repo.git(&["log", "-g", "-1", "--skip=1", "--format=%gs", "refs/stash"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.stash_pop(1, &oid).await.unwrap(), OpOutcome::Done);
    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines.last().unwrap(),
        &line(
            &format!("Brings back the stash “{message}”, as stash@{{0}}."),
            &[]
        )
    );
}

#[tokio::test]
async fn undo_of_pop_from_a_clean_tree_brings_the_entry_back() {
    let repo = stashed();
    let (oid, message) = stash_top(&repo);
    let (writer, oplog) = repo.writer();
    let before = repo.state();

    assert_eq!(writer.stash_pop(0, &oid).await.unwrap(), OpOutcome::Done);
    let step = newest(&writer);
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert!(repo.state().stash.is_empty());

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines,
        vec![
            line("Puts back the 4 files the stash changed:", &STASH_PATHS),
            line(STAGING, &[]),
            line(&format!("Brings back the stash “{message}”."), &[]),
        ]
    );
    assert_eq!(
        plan.commands.last().unwrap(),
        &format!("git stash store '--message={message}' {oid}")
    );

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_eq!(stash_top(&repo), (oid.clone(), message));
    assert_undone(&writer, step.number);

    // The stash's commit was noted before the first action.
    let log = oplog.list();
    let notes = log
        .iter()
        .find(|e| e.command == "GitPerseus notes the saved data this undo uses")
        .expect("the notes line");
    assert!(notes.output.contains(&oid), "{}", notes.output);
}

#[tokio::test]
async fn apply_on_uncommitted_changes_cannot_be_undone() {
    let repo = stashed();
    let (oid, _) = stash_top(&repo);
    repo.write("c.txt", b"c\n");
    let (writer, _) = repo.writer();
    writer.stage(&["c.txt".to_string()]).await.unwrap();
    let staged = newest(&writer).number;

    writer.stash_apply(0, &oid).await.unwrap();
    let apply = newest(&writer);
    assert_eq!(apply.kind, StepKind::StashApply);
    assert_eq!(
        apply.undo,
        UndoState::Cannot(CannotUndo::UncommittedChanges)
    );
    // Cmd+Z passes over it to the stage below.
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number, .. } if number == staged
    ));
}

#[tokio::test]
async fn l9_undo_of_a_pop_that_conflicted_stores_no_second_entry() {
    let repo = based();
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q"]);
    repo.write("a.txt", b"committed\n");
    repo.commit("conflicting");
    let (oid, _) = stash_top(&repo);
    let (writer, _) = repo.writer();
    let before = repo.state();

    assert_eq!(
        writer.stash_pop(0, &oid).await.unwrap(),
        OpOutcome::Conflicts
    );
    // Git kept the entry.
    assert_eq!(repo.state().stash, before.stash);
    assert_ne!(repo.state(), before);

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines,
        vec![
            line("Puts back the 1 file the stash changed:", &["a.txt"]),
            line(STAGING, &[]),
        ]
    );
    assert!(
        plan.commands.iter().all(|c| !c.contains("stash store")),
        "{:?}",
        plan.commands
    );

    let step = newest(&writer).number;
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["stash", "list"]).lines().count(), 1);
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[tokio::test]
async fn l12_apply_undo_covers_a_change_applied_onto_a_renamed_file() {
    let repo = TestRepo::new();
    repo.write("A", b"one\ntwo\nthree\nfour\nfive\nsix\n");
    repo.commit("base");
    repo.write("A", b"one\ntwo\nthree, stashed\nfour\nfive\nsix\n");
    repo.git(&["stash", "push", "-q"]);
    repo.git(&["mv", "A", "B"]);
    repo.commit("rename A to B");
    let (oid, _) = stash_top(&repo);
    let (writer, _) = repo.writer();
    let before = repo.state();

    writer.stash_apply(0, &oid).await.unwrap();
    // The merge put the stash's change into B.
    assert_eq!(
        repo.read("B"),
        b"one\ntwo\nthree, stashed\nfour\nfive\nsix\n"
    );
    assert!(!repo.path().join("A").exists());

    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines[0],
        line("Puts back the 1 file the stash changed:", &["B"])
    );
    let step = newest(&writer).number;
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[cfg(unix)]
#[tokio::test]
async fn l6_apply_undo_restores_a_star_path_literally() {
    let repo = TestRepo::new();
    repo.write("a", b"a\n");
    repo.write("ab", b"ab\n");
    repo.write("a*", b"star\n");
    repo.commit("base");
    repo.write("a*", b"star, stashed\n");
    repo.git(&["stash", "push", "-q"]);
    let (oid, _) = stash_top(&repo);
    let (writer, _) = repo.writer();
    let before = repo.state();

    writer.stash_apply(0, &oid).await.unwrap();
    let plan = plan(&writer).await;
    assert_eq!(
        plan.lines[0],
        line("Puts back the 1 file the stash changed:", &["a*"])
    );
    // `a` and `ab` are written again with the same bytes: their times no longer match the
    // index, so a restore whose pattern `a*` matched them would write them anew (a new
    // file, a new inode), as it would write over an edit.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    repo.write("a", b"a\n");
    repo.write("ab", b"ab\n");
    let inode = |rel: &str| {
        use std::os::unix::fs::MetadataExt;
        std::fs::symlink_metadata(repo.path().join(rel))
            .unwrap()
            .ino()
    };
    let (a, ab) = (inode("a"), inode("ab"));

    let step = newest(&writer).number;
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        (inode("a"), inode("ab")),
        (a, ab),
        "a and ab were not touched"
    );
    assert_eq!(repo.read("a*"), b"star\n");
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[tokio::test]
async fn apply_undo_refuses_when_a_file_changed_after() {
    let repo = stashed();
    let (oid, _) = stash_top(&repo);
    let (writer, _) = repo.writer();
    writer.stash_apply(0, &oid).await.unwrap();

    repo.write("a.txt", b"edited after the apply\n");
    let moved = repo.state();
    let sentence = "These files changed after this step: a.txt.";
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    assert_eq!(undo_newest(&writer).await.unwrap_err().message, sentence);
    assert_eq!(repo.state(), moved);
}

#[tokio::test]
async fn apply_undo_refuses_when_the_apply_left_a_folder_where_a_tracked_file_was() {
    // `git restore` of `x` would replace the folder `x`, and whatever the person put in it,
    // with the file.
    let repo = TestRepo::new();
    repo.write("x", b"x\n");
    repo.commit("base");
    repo.git(&["rm", "-q", "x"]);
    repo.write("x/y", b"y\n");
    repo.git(&["add", "x/y"]);
    repo.git(&["stash", "push", "-q"]);
    let (oid, _) = stash_top(&repo);
    let (writer, _) = repo.writer();
    let _ = writer.stash_apply(0, &oid).await;
    assert!(repo.path().join("x").is_dir());
    repo.write("x/mine", b"the person's\n");

    let moved = repo.state();
    let sentence = "Cannot be undone: not supported here.";
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    assert_eq!(undo_newest(&writer).await.unwrap_err().message, sentence);
    assert_eq!(repo.state(), moved);
}

#[tokio::test]
async fn a_hard_reset_undo_keeps_a_tracked_file_the_person_had_deleted_deleted() {
    for staged in [false, true] {
        // `G` is tracked at the tip, not in the target; the person deleted it.
        let repo = based();
        let target = repo.git(&["rev-parse", "HEAD"]);
        repo.write("G", b"tracked at the tip\n");
        repo.commit("add G");
        if staged {
            repo.git(&["rm", "-q", "G"]);
        } else {
            std::fs::remove_file(repo.path().join("G")).unwrap();
        }
        let (writer, _) = repo.writer();
        let before = repo.state();
        let status = repo.git(&["status", "--porcelain", "--ignored"]);
        writer.reset(&target, ResetMode::Hard).await.unwrap();
        let step = newest(&writer).number;

        undo_newest(&writer).await.unwrap();
        assert!(!repo.path().join("G").exists(), "staged: {staged}");
        assert_eq!(repo.state(), before, "staged: {staged}");
        assert_eq!(repo.git(&["status", "--porcelain", "--ignored"]), status);
        assert_undone(&writer, step);
    }
}

const FOLDER_REFUSAL: &str = "\"d\" is tracked as a file but is now a folder; a hard reset would \
     delete the files inside it. Move them away first. Nothing was changed.";

#[tokio::test]
async fn a_hard_reset_is_refused_when_a_folder_with_files_stands_where_a_tracked_file_was() {
    // (target has d, d staged as deleted, what is in the folder, copy limit 0, split index)
    // A split index takes the status route through Git, where no recorder runs.
    let cases: [(bool, bool, &str, bool, bool); 7] = [
        (true, false, "d/e/x.txt", false, false),
        (false, false, "d/e/x.txt", false, false),
        (true, true, "d/e/x.txt", false, false),
        (true, false, "d/y.log", false, false),
        (true, false, "d/e/x.txt", true, false),
        (true, false, "d/e/x.txt", false, true),
        (true, true, "d/e/x.txt", false, true),
    ];
    for (target_has_d, staged, inside, no_copy, split) in cases {
        let case = format!(
            "target has d: {target_has_d}, staged: {staged}, {inside}, limit 0: {no_copy}, \
             split: {split}"
        );
        let repo = TestRepo::new();
        repo.write(".gitignore", b"*.log\n");
        repo.write("base.txt", b"base\n");
        if target_has_d {
            repo.write("d", b"a tracked file\n");
        }
        let target = repo.commit("target");
        repo.write("d", b"a tracked file, at the tip\n");
        repo.commit("tip");
        if split {
            repo.git(&["update-index", "--split-index"]);
        }
        if staged {
            repo.git(&["rm", "-q", "d"]);
        } else {
            std::fs::remove_file(repo.path().join("d")).unwrap();
        }
        repo.write(inside, b"the person's\n");
        repo.write("s.txt", b"to stage\n");
        let (writer, oplog) = repo.writer();
        if no_copy {
            writer.set_copy_limit(0);
        }
        writer.stage(&["s.txt".to_string()]).await.unwrap();
        let staged_step = newest(&writer).number;
        let before = repo.state();
        let target_before = format!("{:?}", writer.steps().target);

        let err = writer.reset(&target, ResetMode::Hard).await.unwrap_err();
        assert_eq!(err.message, FOLDER_REFUSAL, "{case}");
        assert_eq!(err.detail, None, "{case}");
        assert!(
            oplog
                .list()
                .iter()
                .all(|e| !e.command.starts_with("git reset")),
            "{case}"
        );
        assert_eq!(repo.state(), before, "{case}");
        assert_eq!(repo.read(inside), b"the person's\n", "{case}");
        // The refused step has nothing to undo; Cmd+Z means what it meant before: the stage
        // (in a split index nothing is recorded, so no step is undoable either way).
        assert!(
            matches!(newest(&writer).undo, UndoState::Cannot(_)),
            "{case}"
        );
        assert_eq!(
            format!("{:?}", writer.steps().target),
            target_before,
            "{case}"
        );
        if !split {
            assert!(
                matches!(writer.steps().target, UndoTarget::Step { number, .. } if number == staged_step),
                "{case}"
            );
        }
    }
}

/// The confirmation is not told it can undo a hard reset the core will refuse, and
/// the refused step keeps no index copies.
#[tokio::test]
async fn a_hard_reset_refused_for_a_folder_is_not_promised_and_keeps_no_copies() {
    use perseus_core::steps::{Cover, CoverRequest};
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.write("d", b"a tracked file\n");
    let target = repo.commit("target");
    repo.write("d", b"a tracked file, at the tip\n");
    repo.commit("tip");
    std::fs::remove_file(repo.path().join("d")).unwrap();
    repo.write("d/x.txt", b"the person's\n");
    let (writer, _) = repo.writer();
    let request = CoverRequest::ResetHard {
        oid: target.clone(),
    };
    assert_eq!(
        writer.undo_cover(request).await.unwrap(),
        Cover {
            undoable: false,
            reason: None,
        }
    );
    let err = writer.reset(&target, ResetMode::Hard).await.unwrap_err();
    assert_eq!(err.message, FOLDER_REFUSAL);
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::NothingToUndo)
    );
    let copies = std::fs::read_dir(writer.undo_folder())
        .map(|entries| entries.count())
        .unwrap_or(0);
    assert_eq!(copies, 0);
}

#[tokio::test]
async fn a_hard_reset_is_refused_for_an_assume_unchanged_file_replaced_by_a_folder() {
    // The status read skips an entry flagged assume-valid; Git's reset does not. Variants:
    // `d` the same in the target and at the tip, or different.
    for differs in [false, true] {
        let case = format!("d differs: {differs}");
        let repo = TestRepo::new();
        repo.write("base.txt", b"base\n");
        repo.write("d", b"a tracked file\n");
        let target = repo.commit("target");
        if differs {
            repo.write("d", b"a tracked file, at the tip\n");
        } else {
            repo.write("base.txt", b"base, at the tip\n");
        }
        repo.commit("tip");
        repo.git(&["update-index", "--assume-unchanged", "d"]);
        std::fs::remove_file(repo.path().join("d")).unwrap();
        repo.write("d/e/x.txt", b"the person's\n");
        let (writer, oplog) = repo.writer();
        let before = repo.state();

        let err = writer.reset(&target, ResetMode::Hard).await.unwrap_err();
        assert_eq!(err.message, FOLDER_REFUSAL, "{case}");
        assert!(
            oplog
                .list()
                .iter()
                .all(|e| !e.command.starts_with("git reset")),
            "{case}"
        );
        assert_eq!(repo.read("d/e/x.txt"), b"the person's\n", "{case}");
        assert_eq!(repo.state(), before, "{case}");
    }
}

#[tokio::test]
async fn a_hard_reset_with_an_empty_folder_where_a_tracked_file_was_goes_ahead_and_can_be_undone() {
    let repo = based();
    repo.write("d", b"a tracked file\n");
    let target = repo.commit("target");
    repo.write("a.txt", b"two\n");
    repo.commit("tip");
    std::fs::remove_file(repo.path().join("d")).unwrap();
    std::fs::create_dir_all(repo.path().join("d/e")).unwrap();
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    assert_eq!(repo.read("d"), b"a tracked file\n");
    let step = newest(&writer).number;

    undo_newest(&writer).await.unwrap();
    // Empty folders are not part of the state; `d` is absent again.
    assert!(!repo.path().join("d").is_file());
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[tokio::test]
async fn a_hard_reset_over_an_untracked_folder_with_a_subfolder_brings_its_files_back() {
    // The target has a file `p`; neither the index nor HEAD has it; the person has an
    // untracked folder `p/` with a subfolder.
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.write("p", b"a file in the target\n");
    let target = repo.commit("target");
    repo.git(&["rm", "-q", "p"]);
    repo.git(&["commit", "-q", "-m", "untrack"]);
    repo.write("p/e/x.txt", b"the person's\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    assert_eq!(repo.read("p"), b"a file in the target\n");
    let step = newest(&writer).number;

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.read("p/e/x.txt"), b"the person's\n");
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

/// `G` tracked at the tip, not in the target; the person deleted it. Returns the repository
/// and the target.
fn deleted_g(setup: impl Fn(&TestRepo)) -> (TestRepo, String) {
    let repo = based();
    setup(&repo);
    let target = repo.commit("target");
    repo.write("G", b"one\ntwo\n");
    repo.commit("add G");
    std::fs::remove_file(repo.path().join("G")).unwrap();
    (repo, target)
}

#[tokio::test]
async fn the_removal_after_a_hard_reset_undo_leaves_a_file_the_person_changed() {
    let (repo, target) = deleted_g(|_| {});
    let (writer, _) = repo.writer();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    let step = newest(&writer).number;

    // The person puts a `G` of their own where the step left none: refused up front.
    repo.write("G", b"the person's\n");
    let moved = repo.state();
    let sentence =
        "Files Git does not track are where the undo would write: G. Move them away first.";
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    assert_eq!(undo_newest(&writer).await.unwrap_err().message, sentence);
    assert_eq!(repo.state(), moved);
    assert_eq!(repo.read("G"), b"the person's\n");
    assert_eq!(state_of(&writer, step), UndoState::CanBeUndone);
}

#[tokio::test]
async fn the_removal_after_a_hard_reset_undo_works_where_git_converts_line_endings() {
    let (repo, target) = deleted_g(|repo| {
        repo.git(&["config", "core.autocrlf", "true"]);
    });
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    let step = newest(&writer).number;

    undo_newest(&writer).await.unwrap();
    assert!(!repo.path().join("G").exists());
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[tokio::test]
async fn the_removal_stops_with_a_helpful_sentence_where_a_filter_driver_is_set() {
    let (repo, target) = deleted_g(|repo| {
        repo.git(&["config", "filter.x.clean", "sed -e s/^S//"]);
        repo.git(&["config", "filter.x.smudge", "sed -e s/^/S/"]);
        std::fs::write(repo.path().join(".git/info/attributes"), "G filter=x\n").unwrap();
    });
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.reset(&target, ResetMode::Hard).await.unwrap();
    let step = newest(&writer).number;

    let err = undo_newest(&writer).await.unwrap_err();
    assert!(err.message.starts_with(HALF_WAY), "{err:?}");
    let sentence = "GitPerseus cannot tell whether G is the file Git wrote back. G was not there \
                    before this step: delete it and press ⌘Z to finish the undo, or keep it.";
    assert!(
        err.detail.as_deref().is_some_and(|d| d.contains(sentence)),
        "{err:?}"
    );
    assert_eq!(state_of(&writer, step), UndoState::PartlyUndone);
    assert_eq!(repo.read("G"), b"Sone\nStwo\n", "Git's checkout, untouched");
    // Cmd+Z, before the person decides, says the same.
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );

    std::fs::remove_file(repo.path().join("G")).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, step);
}

#[tokio::test]
async fn finishing_still_refuses_a_file_that_appeared_where_the_folder_was() {
    for link in [false, true] {
        let (repo, target, _) = file_where_the_target_has_a_folder();
        let (writer, _) = repo.writer();
        writer.reset(&target, ResetMode::Hard).await.unwrap();
        let step = newest(&writer).number;
        repo.hook(
            "reference-transaction",
            "#!/bin/sh\ncat >/dev/null\n[ \"$1\" = committed ] && mkdir -p p && \
             printf \"the person's\\n\" > p/extra.txt\nexit 0\n",
        );
        let err = undo_newest(&writer).await.unwrap_err();
        assert!(err.message.starts_with(HALF_WAY), "{err:?}");
        std::fs::remove_file(repo.path().join(".git/hooks/reference-transaction")).unwrap();

        // The folder is gone, and something of the person's is at `p`.
        std::fs::remove_file(repo.path().join("p/extra.txt")).unwrap();
        std::fs::remove_dir(repo.path().join("p")).unwrap();
        if link {
            crate::common::symlink("elsewhere", &repo.path().join("p"));
        } else {
            repo.write("p", b"mine\n");
        }
        let moved = repo.state();
        let sentence =
            "Files Git does not track are where the undo would write: p. Move them away first.";
        assert_eq!(
            writer.undo_plan().await.unwrap().refusal.as_deref(),
            Some(sentence),
            "link: {link}"
        );
        assert_eq!(undo_newest(&writer).await.unwrap_err().message, sentence);
        assert_eq!(repo.state(), moved, "link: {link}");
        assert_eq!(state_of(&writer, step), UndoState::PartlyUndone);
    }
}

#[tokio::test]
async fn an_apply_with_an_intent_to_add_entry_is_handled() {
    // Git refuses to merge any stash while an intent-to-add entry exists ("Your local
    // changes to the following files would be overwritten by merge: x"); it has already
    // written the stash's untracked files by then.
    let repo = stashed();
    let (oid, _) = stash_top(&repo);
    repo.write("x", b"intent to add\n");
    repo.git(&["add", "-N", "x"]);
    let (writer, _) = repo.writer();
    let before = repo.state();
    let err = writer.stash_apply(0, &oid).await.unwrap_err();
    assert!(err.message.contains("would be overwritten"), "{err:?}");
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::StashApply);
    // The index, with its intent-to-add entry, and `x` are as they were.
    assert_eq!(repo.state().index, before.index);
    assert_eq!(repo.read("x"), b"intent to add\n");
    // The intent-to-add entry counts as an uncommitted change: not undoable.
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::UncommittedChanges));
}

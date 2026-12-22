//! Steps: every write of a `RepoWriter` is one step in the repository's timeline, with
//! its kind, title, undo state and tagged log entries. Real repositories made with `git`.

mod common;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::{TestRepo, newest};
use memegit_core::read::status::OpKind;
use memegit_core::steps::{
    self, Block, CannotUndo, Cover, CoverRequest, StepKind, UndoPlan, UndoState, UndoTarget, Wait,
};
use memegit_core::write::progress::Progress;
use memegit_core::write::{CancelToken, ConflictSide, OpOutcome, RepoWriter, ResetMode};
use memegit_core::{ErrorKind, Repo};

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|p| p.to_string()).collect()
}

fn states(writer: &RepoWriter) -> Vec<(u32, UndoState)> {
    writer
        .steps()
        .steps
        .into_iter()
        .map(|s| (s.number, s.undo))
        .collect()
}

/// `main` with `files` at "base", a branch `other` that changed each of them, and `main`
/// changed each of them differently: merging or rebasing conflicts in every file.
fn diverged(files: &[&str]) -> TestRepo {
    let repo = TestRepo::new();
    for f in files {
        repo.write(f, b"base\n");
    }
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for f in files {
        repo.write(f, format!("other {f}\n").as_bytes());
    }
    repo.commit("other change");
    repo.git(&["switch", "-q", "main"]);
    for f in files {
        repo.write(f, format!("main {f}\n").as_bytes());
    }
    repo.commit("main change");
    repo
}

/// A repository with `a.txt` committed and then changed.
fn changed() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo
}

#[test]
fn every_public_write_method_is_a_step_or_listed() {
    let (steps, not_a_step, free) = steps::step_lists();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/write");
    let mut found = BTreeSet::new();
    let mut bodies = std::collections::BTreeMap::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || ["queue.rs", "runner.rs", "env.rs"].contains(&name.as_str()) {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        for (at, marker) in source.match_indices("pub async fn ") {
            let rest = &source[at + marker.len()..];
            let ident: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            // The method's text up to the first line that is exactly `    }`.
            let body: String = rest
                .lines()
                .take_while(|line| *line != "    }")
                .collect::<Vec<_>>()
                .join("\n");
            bodies.insert(ident.clone(), body);
            found.insert(ident);
        }
    }
    let listed: BTreeSet<String> = steps
        .iter()
        .chain(&not_a_step)
        .chain(&free)
        .map(|name| name.to_string())
        .collect();
    if let Some(name) = found.difference(&listed).next() {
        panic!(
            "{name} is a public write method but not a step: wrap it in self.step or list it in NOT_A_STEP"
        );
    }
    assert_eq!(
        found, listed,
        "STEPS or NOT_A_STEP names a method that is gone"
    );
    for name in &steps {
        let body = &bodies[*name];
        assert!(
            body.contains("self.step(") || body.contains("self.step_cancellable("),
            "{name} is a public write method but not a step: wrap it in self.step or list it in NOT_A_STEP"
        );
    }
}

#[test]
fn every_kind_has_a_planner_or_a_reason() {
    use StepKind::*;
    let undone_by_a_planner = [
        Stage,
        Unstage,
        StageLines,
        UnstageLines,
        Commit,
        Amend,
        BranchCreate,
        Switch,
        CheckoutDetached,
        BranchRename,
        BranchDelete,
        Merge,
        Pull,
        Rebase,
        CherryPick,
        Revert,
        ResetSoft,
        ResetMixed,
        ResetHard,
        Discard,
        StashSave,
        StashApply,
        StashPop,
        StashDrop,
        TakeOurs,
        TakeTheirs,
        MarkResolved,
    ];
    let without = [Continue, Skip, Abort, Fetch, Push, Undo];
    let with = steps::kinds_with_a_planner();
    for kind in undone_by_a_planner {
        assert!(with.contains(&kind), "{kind:?} has no planner");
    }
    for kind in without {
        assert!(
            !with.contains(&kind),
            "{kind:?} has a planner but nothing to undo"
        );
    }
    assert_eq!(with.len(), undone_by_a_planner.len());
}

#[tokio::test(flavor = "current_thread")]
async fn log_entries_carry_their_repository_step_and_main_command() {
    let repo = changed();
    let (writer, oplog) = repo.writer();
    writer.branch_create("feat", "main", false).await.unwrap();
    writer.stage(&paths(&["a.txt"])).await.unwrap();

    let entries = oplog.list();
    let find = |test: &dyn Fn(&str) -> bool| {
        entries
            .iter()
            .find(|e| test(&e.command))
            .unwrap_or_else(|| panic!("no such entry in {entries:?}"))
            .clone()
    };
    let check = find(&|c| c.starts_with("git check-ref-format"));
    assert_eq!(
        (check.repo, check.step, check.main),
        (Some(1), Some(1), false)
    );
    let branch = find(&|c| c == "git branch --end-of-options feat main");
    assert_eq!(
        (branch.repo, branch.step, branch.main),
        (Some(1), Some(1), true)
    );
    let add = find(&|c| c.starts_with("git add "));
    assert_eq!((add.repo, add.step, add.main), (Some(1), Some(2), true));
    let step = newest(&writer);
    assert_eq!(step.main_command.as_deref(), Some(add.command.as_str()));
    assert_eq!(step.main_entry, Some(add.seq as u32));
    assert_eq!(step.main_exit_code, Some(0));

    let before = oplog.list().len();
    // No remote to push to: refused after its helper commands ran.
    let _ = writer.push_target(&CancelToken::new()).await;
    let helpers = &oplog.list()[before..];
    assert!(!helpers.is_empty());
    for entry in helpers {
        assert_eq!(
            (entry.repo, entry.step, entry.main),
            (Some(1), None, false),
            "{entry:?}"
        );
    }
    assert_eq!(writer.steps().steps.len(), 2, "push_target is not a step");
}

#[tokio::test(flavor = "current_thread")]
async fn the_timeline_keeps_the_newest_30_steps() {
    let repo = changed();
    let (writer, _) = repo.writer();
    for i in 0..31 {
        repo.write("a.txt", if i % 2 == 0 { b"x\n" } else { b"y\n" });
        writer.stage(&paths(&["a.txt"])).await.unwrap();
    }
    let list = writer.steps();
    assert_eq!(list.steps.len(), steps::MAX_STEPS);
    let numbers: Vec<u32> = list.steps.iter().map(|s| s.number).collect();
    assert_eq!(numbers, (2..=31).rev().collect::<Vec<_>>());
    assert!(
        matches!(list.target, UndoTarget::Step { number: 31, .. }),
        "{:?}",
        list.target
    );

    let quiet = changed();
    let (writer, _) = quiet.writer();
    for _ in 0..31 {
        writer
            .fetch(None, ignore(), &CancelToken::new())
            .await
            .unwrap();
    }
    let list = writer.steps();
    assert_eq!(list.steps.len(), 30);
    for step in &list.steps {
        assert_eq!(step.kind, StepKind::Fetch);
        assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));
    }
    assert_eq!(list.target, UndoTarget::Nothing { older: true });
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some("Nothing to undo in this repository: older steps are not kept (only the newest 30).")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_operation_that_stops_is_one_open_step_until_continued() {
    let repo = diverged(&["a.txt", "b.txt"]);
    let (writer, oplog) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    let step = newest(&writer);
    assert_eq!((step.number, step.kind), (1, StepKind::Rebase));
    assert_eq!(step.title, "Rebase main onto other");
    assert_eq!(step.undo, UndoState::InProgress(OpKind::Rebase));
    assert_eq!(
        writer.steps().target,
        UndoTarget::Blocked {
            number: 1,
            block: Block::Operation(OpKind::Rebase)
        }
    );

    writer
        .conflict_take("a.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 2, .. }
    ));
    repo.write("b.txt", b"resolved\n");
    writer.conflict_mark_resolved("b.txt").await.unwrap();
    assert_eq!(newest(&writer).number, 3);

    assert_eq!(writer.op_continue().await.unwrap(), OpOutcome::Done);
    assert_eq!(
        writer.steps().steps.len(),
        3,
        "continue joins the open step"
    );
    let continued = oplog
        .list()
        .into_iter()
        .find(|e| e.command == "git rebase --continue")
        .expect("the continue entry");
    assert_eq!(continued.step, Some(1));
    assert_eq!(
        states(&writer),
        [
            (
                3,
                UndoState::Cannot(CannotUndo::PartOfFinished(OpKind::Rebase))
            ),
            (
                2,
                UndoState::Cannot(CannotUndo::PartOfFinished(OpKind::Rebase))
            ),
            (1, UndoState::CanBeUndone),
        ]
    );
    let first = writer.steps().steps.pop().unwrap();
    assert!(first.duration_ms >= continued.duration_ms);
    assert!(first.ok);
}

#[tokio::test(flavor = "current_thread")]
async fn an_aborted_operation_leaves_nothing_to_undo() {
    let repo = diverged(&["a.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.merge("other").await.unwrap(), OpOutcome::Conflicts);
    writer
        .conflict_take("a.txt", ConflictSide::Ours)
        .await
        .unwrap();
    writer.op_abort().await.unwrap();
    assert_eq!(
        states(&writer),
        [
            (2, UndoState::Cannot(CannotUndo::Aborted(OpKind::Merge))),
            (1, UndoState::Cannot(CannotUndo::Aborted(OpKind::Merge))),
        ]
    );
    assert_eq!(writer.steps().target, UndoTarget::Nothing { older: false });
}

#[tokio::test(flavor = "current_thread")]
async fn writes_while_stopped_cannot_be_undone_and_a_commit_ends_a_merge_as_finished() {
    let repo = diverged(&["a.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.merge("other").await.unwrap(), OpOutcome::Conflicts);
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    repo.write("c.txt", b"new\n");
    writer.stage(&paths(&["c.txt"])).await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    writer.commit("merge", false).await.unwrap();
    assert_eq!(
        states(&writer),
        [
            (
                4,
                UndoState::Cannot(CannotUndo::MadeDuringOperation(OpKind::Merge))
            ),
            (
                3,
                UndoState::Cannot(CannotUndo::PartOfFinished(OpKind::Merge))
            ),
            (
                2,
                UndoState::Cannot(CannotUndo::PartOfFinished(OpKind::Merge))
            ),
            (1, UndoState::CanBeUndone),
        ]
    );
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 1, .. }
    ));

    // A second merge, stopped from the terminal: a branch made now cannot be undone.
    repo.git(&["switch", "-q", "-c", "o2", "HEAD~1"]);
    repo.write("a.txt", b"o2\n");
    repo.commit("o2 change");
    repo.git(&["switch", "-q", "main"]);
    assert!(!repo.try_git(&["merge", "o2"]));
    writer.branch_create("x", "main", false).await.unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::MadeDuringOperation(OpKind::Merge))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_reset_during_a_merge_ends_it_as_cannot_be_undone() {
    let repo = diverged(&["a.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.merge("other").await.unwrap(), OpOutcome::Conflicts);
    let head = repo.git(&["rev-parse", "HEAD"]);
    writer.reset(&head, ResetMode::Hard).await.unwrap();
    assert_eq!(
        states(&writer),
        [
            (
                2,
                UndoState::Cannot(CannotUndo::MadeDuringOperation(OpKind::Merge))
            ),
            (
                1,
                UndoState::Cannot(CannotUndo::EndedBy {
                    title: format!("Reset main to {} (hard)", &head[..7])
                })
            ),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn continue_for_a_rebase_not_started_here_is_its_own_step() {
    let repo = diverged(&["a.txt"]);
    assert!(!repo.try_git(&["rebase", "other"]));
    repo.write("a.txt", b"resolved\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.op_continue().await.unwrap(), OpOutcome::Done);
    let step = newest(&writer);
    assert_eq!((step.number, step.kind), (1, StepKind::Continue));
    assert_eq!(step.title, "Continue the rebase");
    assert_eq!(
        step.undo,
        UndoState::Cannot(CannotUndo::NotStartedHere(OpKind::Rebase))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_stopped_rebase_finished_outside_the_app_cannot_be_undone() {
    let repo = diverged(&["a.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    assert_eq!(newest(&writer).undo, UndoState::InProgress(OpKind::Rebase));
    repo.write("a.txt", b"resolved\n");
    repo.git(&["add", "a.txt"]);
    repo.git(&["-c", "core.editor=true", "rebase", "--continue"]);
    repo.write("d.txt", b"later\n");
    repo.commit("made in the terminal");

    assert!(writer.op_continue().await.is_err());
    assert_eq!(
        states(&writer),
        [
            (2, UndoState::Cannot(CannotUndo::NothingToUndo)),
            (
                1,
                UndoState::Cannot(CannotUndo::EndedBy {
                    title: "another program".into()
                })
            ),
        ]
    );
    assert_eq!(newest(&writer).kind, StepKind::Continue);
    let plan = writer.undo_plan().await.unwrap();
    assert_ne!(plan.step, Some(1));
    assert_eq!(writer.steps().target, UndoTarget::Nothing { older: false });
}

#[tokio::test(flavor = "current_thread")]
async fn a_step_made_during_an_operation_that_ended_outside_the_app_cannot_be_undone() {
    let repo = diverged(&["a.txt"]);
    let (writer, _) = repo.writer();
    assert!(!repo.try_git(&["merge", "other"]));
    repo.write("a.txt", b"resolved\n");
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    repo.git(&["commit", "-q", "--no-edit"]);

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("Cannot be undone: part of the finished merge.")
    );
    repo.write("c.txt", b"new\n");
    writer.stage(&paths(&["c.txt"])).await.unwrap();
    assert_eq!(
        states(&writer),
        [
            (2, UndoState::CanBeUndone),
            (
                1,
                UndoState::Cannot(CannotUndo::PartOfFinished(OpKind::Merge))
            ),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_refuses_while_an_operation_started_elsewhere_is_in_progress() {
    let repo = diverged(&["a.txt"]);
    repo.write("c.txt", b"new\n");
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["c.txt"])).await.unwrap();
    repo.git(&["commit", "-q", "-m", "c"]);
    assert!(!repo.try_git(&["merge", "other"]));
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("A merge is in progress. Abort it to go back to where it started, or finish it.")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn cmd_z_target_stops_at_a_push() {
    let remote = TestRepo::new_bare();
    let repo = TestRepo::clone_from(&remote);
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    let (writer, _) = repo.writer();
    repo.write("a.txt", b"two\n");
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    writer
        .push(None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::LeftThisMachine)
    );
    repo.write("a.txt", b"three\n");
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 3, .. }
    ));
    drop(writer);

    let (writer, _) = repo.writer();
    repo.write("a.txt", b"four\n");
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    writer
        .push(None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    let list = writer.steps();
    assert_eq!(
        list.target,
        UndoTarget::Blocked {
            number: 2,
            block: Block::Push
        }
    );
    assert_eq!(list.steps[1].waiting, Some(Wait::Push));
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some("Everything before the push is published; undo stops here.")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn fetch_and_failed_steps_have_nothing_to_undo() {
    let repo = changed();
    let (writer, _) = repo.writer();
    writer
        .fetch(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    let step = newest(&writer);
    assert_eq!((step.kind, step.title.as_str()), (StepKind::Fetch, "Fetch"));
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));

    assert!(writer.merge("nope").await.is_err());
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Merge);
    assert!(!step.ok);
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));
}

#[tokio::test(flavor = "current_thread")]
async fn steps_in_a_sparse_checkout_or_split_index_cannot_be_undone() {
    let sparse = TestRepo::new();
    sparse.write("a.txt", b"one\n");
    sparse.write("dir/x.txt", b"x\n");
    sparse.write("other/y.txt", b"y\n");
    sparse.commit("base");
    sparse.git(&["sparse-checkout", "set", "dir"]);
    let split = changed();
    split.commit("again");
    split.git(&["config", "core.splitIndex", "true"]);
    split.git(&["update-index", "--split-index"]);

    for repo in [&sparse, &split] {
        repo.write("a.txt", b"changed\n");
        let (writer, _) = repo.writer();
        writer.stage(&paths(&["a.txt"])).await.unwrap();
        assert_eq!(
            newest(&writer).undo,
            UndoState::Cannot(CannotUndo::NotSupported)
        );
        assert_eq!(
            writer
                .undo_cover(CoverRequest::Discard {
                    paths: paths(&["a.txt"])
                })
                .await
                .unwrap(),
            Cover {
                undoable: false,
                reason: Some(CannotUndo::NotSupported)
            }
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_undo_folder_is_emptied_when_a_writer_starts_and_ends() {
    let repo = changed();
    let folder = Repo::open(repo.path())
        .unwrap()
        .git_dir()
        .join(steps::UNDO_DIR);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("7-before.index"), b"old").unwrap();
    let (writer, _) = repo.writer();
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
    std::fs::write(folder.join("8-before.index"), b"old").unwrap();
    drop(writer);
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_plan_with_no_step_says_nothing_to_undo() {
    let repo = changed();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.undo_plan().await.unwrap(),
        UndoPlan {
            step: None,
            title: None,
            lines: vec![],
            commands: vec![],
            refusal: Some("Nothing to undo in this repository.".into()),
        }
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_run_refuses_a_step_that_is_not_the_target() {
    let repo = changed();
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    let err = writer.undo_run(2).await.unwrap_err();
    assert_eq!(err.message, "The newest step changed. Press ⌘Z again.");
    let list = writer.steps();
    assert_eq!(list.steps[0].kind, StepKind::Undo);
    assert_eq!(list.steps[0].number, 2);
    assert_eq!(
        list.steps[0].undo,
        UndoState::Cannot(CannotUndo::UndoOfUndo)
    );
    assert_eq!(list.steps[1].undo, UndoState::CanBeUndone);
    assert!(matches!(list.target, UndoTarget::Step { number: 1, .. }));
}

#[tokio::test(flavor = "current_thread")]
async fn the_listener_hears_every_change() {
    let repo = diverged(&["a.txt"]);
    repo.write("c.txt", b"new\n");
    let (writer, _) = repo.writer();
    let heard = Arc::new(AtomicUsize::new(0));
    let count = heard.clone();
    writer.on_steps_changed(move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    writer.stage(&paths(&["c.txt"])).await.unwrap();
    assert_eq!(heard.load(Ordering::SeqCst), 1);
    repo.git(&["commit", "-q", "-m", "c"]);
    assert_eq!(writer.merge("other").await.unwrap(), OpOutcome::Conflicts);
    repo.write("a.txt", b"resolved\n");
    repo.git(&["add", "a.txt"]);
    assert_eq!(writer.op_continue().await.unwrap(), OpOutcome::Done);
    assert!(heard.load(Ordering::SeqCst) >= 3);
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_before_record_refuses_a_discard_and_changes_nothing() {
    let repo = changed();
    let memegit = Repo::open(repo.path()).unwrap().git_dir().join("memegit");
    std::fs::create_dir_all(&memegit).unwrap();
    std::fs::write(memegit.join("undo"), b"in the way").unwrap();
    let (writer, _) = repo.writer();
    let before = repo.state();
    let err = writer.discard(&paths(&["a.txt"])).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io);
    assert_eq!(
        err.message,
        "memegit could not keep what undo needs, so nothing was changed."
    );
    assert!(err.detail.is_some());
    assert_eq!(repo.state(), before);
    assert!(writer.steps().steps.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_failed_before_record_lets_a_stage_go_ahead_and_the_step_cannot_be_undone() {
    let repo = changed();
    let memegit = Repo::open(repo.path()).unwrap().git_dir().join("memegit");
    std::fs::create_dir_all(&memegit).unwrap();
    std::fs::write(memegit.join("undo"), b"in the way").unwrap();
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    assert_eq!(repo.index_content("a.txt"), b"two\n");
    assert_eq!(newest(&writer).undo, UndoState::Cannot(CannotUndo::NoCopy));
}

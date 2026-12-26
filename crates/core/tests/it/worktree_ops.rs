//! Adding and removing worktrees, the look the removal dialog takes, and the branch
//! refusals that come from the worktree list. Every repository and worktree is made in a
//! temporary folder of the test's own.

use std::path::{Path, PathBuf};

use crate::common::{TestRepo, newest, undo_newest};
use memegit_core::read::refs;
use memegit_core::read::status::GitStatus;
use memegit_core::steps::{CannotUndo, StepKind, UndoState};
use memegit_core::write::worktree_ops::{self, WorktreeLook};
use memegit_core::write::{EnvSource, RepoWriter};
use memegit_core::{ErrorKind, Repo};

const STALE: &str = "The worktree changed since you confirmed. Open the dialog again.";

fn based() -> TestRepo {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    t
}

fn beside(t: &TestRepo, name: &str) -> PathBuf {
    t.path().parent().unwrap().join(name)
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

fn status_reader(t: &TestRepo) -> GitStatus {
    GitStatus {
        git: memegit_core::platform::locate_git().expect("locate git"),
        env: EnvSource::fixed(t.clean_env()),
    }
}

fn look(t: &TestRepo, path: &Path) -> WorktreeLook {
    worktree_ops::look(&t.repo(), &status_reader(t), &text(path)).expect("look")
}

/// The paths of the linked worktrees `git worktree list` shows.
fn linked(t: &TestRepo) -> Vec<String> {
    t.git(&["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .skip(1)
        .map(str::to_string)
        .collect()
}

fn has_branch(t: &TestRepo, name: &str) -> bool {
    t.try_git(&["rev-parse", "--verify", "-q", &format!("refs/heads/{name}")])
}

/// A linked worktree on a new branch `branch` at `folder`, made with Git.
fn add_linked(t: &TestRepo, branch: &str, folder: &Path) {
    t.git(&["worktree", "add", "-q", "-b", branch, &text(folder)]);
}

fn in_worktree(t: &TestRepo, folder: &Path, args: &[&str]) -> String {
    let mut all = vec!["-C", folder.to_str().unwrap()];
    all.extend_from_slice(args);
    t.git(&all)
}

async fn writer(t: &TestRepo) -> RepoWriter {
    t.writer().0
}

// ----- add -----

#[tokio::test]
async fn add_with_an_existing_branch_checks_it_out_in_a_new_folder() {
    let t = based();
    t.git(&["branch", "feature/login"]);
    let w = writer(&t).await;
    let folder = beside(&t, "repo feature-login");
    let path = w
        .worktree_add(&text(&folder), "feature/login", None)
        .await
        .unwrap();
    assert_eq!(path, text(&folder));
    assert_eq!(linked(&t), [text(&folder)]);
    assert_eq!(
        in_worktree(&t, &folder, &["symbolic-ref", "HEAD"]),
        "refs/heads/feature/login"
    );
    let step = newest(&w);
    assert_eq!(step.kind, StepKind::WorktreeAdd);
    assert_eq!(step.title, "Add worktree repo feature-login");

    // Undo removes the worktree, and says which, so its tab can be closed; the branch was
    // there before and stays.
    let done = undo_newest(&w).await.unwrap();
    assert_eq!(
        done.removed_worktree.as_deref(),
        Some(text(&folder).as_str())
    );
    assert!(linked(&t).is_empty());
    assert!(!folder.exists());
    assert!(has_branch(&t, "feature/login"));
}

#[tokio::test]
async fn add_with_a_new_branch_makes_it_at_the_start_and_undo_deletes_it() {
    let t = based();
    let first = t.git(&["rev-parse", "HEAD"]);
    t.commit("second");
    let w = writer(&t).await;
    let folder = beside(&t, "repo-fresh");
    w.worktree_add(&text(&folder), "fresh", Some(&first))
        .await
        .unwrap();
    assert_eq!(t.git(&["rev-parse", "fresh"]), first);
    assert_eq!(in_worktree(&t, &folder, &["rev-parse", "HEAD"]), first);

    undo_newest(&w).await.unwrap();
    assert!(linked(&t).is_empty());
    assert!(!has_branch(&t, "fresh"));
}

#[tokio::test]
async fn add_refuses_before_git_runs() {
    let t = based();
    t.git(&["branch", "free"]);
    let busy = beside(&t, "busy");
    add_linked(&t, "taken", &busy);
    let w = writer(&t).await;
    let refused = async |folder: &str, branch: &str, start: Option<&str>| {
        w.worktree_add(folder, branch, start)
            .await
            .unwrap_err()
            .message
    };

    let full = beside(&t, "full");
    std::fs::create_dir(&full).unwrap();
    std::fs::write(full.join("x"), b"x").unwrap();
    assert_eq!(
        refused(&text(&full), "free", None).await,
        format!("{} exists and is not empty.", text(&full))
    );
    assert_eq!(
        refused(&text(&t.path().join("inside")), "free", None).await,
        "Choose a folder outside the repository."
    );
    assert_eq!(
        refused("relative/folder", "free", None).await,
        "\"relative/folder\" is not a full path."
    );
    assert_eq!(
        refused(&text(&beside(&t, "x")), "taken", None).await,
        format!("taken is checked out in the worktree at {}.", text(&busy))
    );
    assert_eq!(
        refused(&text(&beside(&t, "x")), "main", None).await,
        format!("main is checked out in the worktree at {}.", text(t.path()))
    );
    assert_eq!(
        refused(&text(&beside(&t, "x")), "bad..name", Some("main")).await,
        "\"bad..name\" is not a valid branch name."
    );
    assert_eq!(
        refused(&text(&beside(&t, "x")), "free", Some("main")).await,
        "A branch named free exists."
    );
    assert_eq!(
        refused(&text(&beside(&t, "x")), "nothing", None).await,
        "There is no branch named \"nothing\"."
    );
    // Nothing was made, and none of it is a step that changed something.
    assert_eq!(linked(&t), [text(&busy)]);
    assert!(!beside(&t, "x").exists());
}

#[tokio::test]
async fn an_empty_existing_folder_is_used() {
    let t = based();
    let folder = beside(&t, "empty");
    std::fs::create_dir(&folder).unwrap();
    let w = writer(&t).await;
    w.worktree_add(&text(&folder), "fresh", Some("main"))
        .await
        .unwrap();
    assert_eq!(linked(&t), [text(&folder)]);
}

#[tokio::test]
async fn undo_of_add_is_refused_once_the_worktree_has_changes_or_moved() {
    let t = based();
    let w = writer(&t).await;
    let folder = beside(&t, "wt");
    w.worktree_add(&text(&folder), "fresh", Some("main"))
        .await
        .unwrap();
    std::fs::write(folder.join("new.txt"), b"new\n").unwrap();
    let err = undo_newest(&w).await.unwrap_err();
    assert_eq!(
        err.message,
        format!(
            "The worktree at {} has changes that are not committed; undo would lose them.",
            text(&folder)
        )
    );
    assert_eq!(linked(&t), [text(&folder)]);

    std::fs::remove_file(folder.join("new.txt")).unwrap();
    in_worktree(
        &t,
        &folder,
        &["commit", "-q", "--allow-empty", "-m", "moved"],
    );
    let err = undo_newest(&w).await.unwrap_err();
    assert!(
        err.message.starts_with("fresh has moved since this step"),
        "{}",
        err.message
    );
    assert_eq!(linked(&t), [text(&folder)]);
    assert!(has_branch(&t, "fresh"));
}

// ----- look -----

#[tokio::test]
async fn the_look_counts_changed_files_and_commits_on_no_other_branch() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "feature", &folder);
    let none = look(&t, &folder);
    assert_eq!(
        (none.changed, none.commits, none.commits_more),
        (0, 0, false)
    );

    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    std::fs::write(folder.join("a.txt"), b"changed\n").unwrap();
    std::fs::write(folder.join("new.txt"), b"new\n").unwrap();
    std::fs::create_dir(folder.join("dir")).unwrap();
    std::fs::write(folder.join("dir/x"), b"x\n").unwrap();
    let seen = look(&t, &folder);
    assert_eq!(seen.changed, 3);
    assert_eq!(seen.commits, 2);
    assert_eq!(
        seen.head,
        Some(in_worktree(&t, &folder, &["rev-parse", "HEAD"]))
    );

    // On another branch (or a remote-tracking one), they are not lost.
    t.git(&["update-ref", "refs/remotes/origin/feature", "feature"]);
    assert_eq!(look(&t, &folder).commits, 0);
}

/// Commits another worktree's detached HEAD still reaches are not lost with this one.
#[tokio::test]
async fn the_look_does_not_count_commits_another_worktrees_detached_head_reaches() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "feature", &folder);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    assert_eq!(look(&t, &folder).commits, 2);
    // A second worktree with its HEAD detached at the first worktree's tip.
    let other = beside(&t, "wt-other");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        &text(&other),
        "feature",
    ]);
    assert_eq!(look(&t, &folder).commits, 0);
}

/// A worktree whose folder is gone (prunable) does not keep commits: a prune drops its
/// HEAD, so the look still counts what only it and the removed worktree reach.
#[tokio::test]
async fn a_missing_worktrees_head_does_not_hide_commits_from_the_look() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "feature", &folder);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let gone = beside(&t, "wt-gone");
    t.git(&["worktree", "add", "-q", "--detach", &text(&gone), "feature"]);
    assert_eq!(look(&t, &folder).commits, 0);
    std::fs::remove_dir_all(&gone).unwrap();
    assert_eq!(look(&t, &folder).commits, 2);
}

/// A worktree gix cannot open gets the app's sentence, never Git's raw refusal.
#[tokio::test]
async fn a_worktree_that_cannot_be_opened_gets_the_apps_sentence() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "feature", &folder);
    std::fs::write(
        folder.join(".git"),
        b"gitdir: /nowhere/memegit-not-a-repo\n",
    )
    .unwrap();
    let err = worktree_ops::look(&t.repo(), &status_reader(&t), &text(&folder)).unwrap_err();
    assert!(
        err.message.starts_with("Could not open the worktree at ") && err.message.ends_with("wt."),
        "{err:?}"
    );
    assert!(!err.message.contains("fatal"), "{err:?}");
}

#[tokio::test]
async fn the_look_at_a_path_that_is_not_a_linked_worktree_is_refused() {
    let t = based();
    let err = worktree_ops::look(&t.repo(), &status_reader(&t), &text(t.path())).unwrap_err();
    assert_eq!(err.message, "That worktree is no longer listed.");
}

// ----- remove -----

#[tokio::test]
async fn remove_takes_the_worktree_then_its_branch_and_undo_brings_both_back() {
    let t = based();
    let folder = beside(&t, "repo-login");
    add_linked(&t, "feature/login", &folder);
    in_worktree(
        &t,
        &folder,
        &["commit", "-q", "--allow-empty", "-m", "work"],
    );
    let tip = t.git(&["rev-parse", "feature/login"]);
    t.git(&["config", "branch.feature/login.description", "the login"]);
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    assert!(linked(&t).is_empty());
    assert!(!folder.exists());
    assert!(!has_branch(&t, "feature/login"));
    let step = newest(&w);
    assert_eq!(step.kind, StepKind::WorktreeRemove);
    assert_eq!(step.title, "Remove worktree repo-login");
    assert_eq!(step.undo, UndoState::CanBeUndone);

    let plan = w.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    let lines: Vec<String> = plan.lines.into_iter().map(|l| l.text).collect();
    assert_eq!(
        lines,
        [
            format!(
                "Brings back the branch feature/login at {}, with its settings.",
                &tip[..7]
            ),
            format!("Adds the worktree at {} again.", text(&folder)),
        ]
    );
    undo_newest(&w).await.unwrap();
    assert_eq!(linked(&t), [text(&folder)]);
    assert_eq!(t.git(&["rev-parse", "feature/login"]), tip);
    assert_eq!(
        in_worktree(&t, &folder, &["symbolic-ref", "HEAD"]),
        "refs/heads/feature/login"
    );
    assert_eq!(
        t.git(&["config", "branch.feature/login.description"]),
        "the login"
    );
}

/// The branch removed with its worktree had an upstream whose values fail the shape rule:
/// the undo brings the branch back without that upstream and does not quote it.
#[tokio::test]
async fn remove_undo_does_not_put_back_an_upstream_outside_the_rule() {
    let t = based();
    let folder = beside(&t, "repo-odd");
    add_linked(&t, "odd", &folder);
    let tip = t.git(&["rev-parse", "odd"]);
    t.git(&["config", "branch.odd.remote", "ghp_made_up\u{202e}"]);
    t.git(&["config", "branch.odd.merge", "refs/heads/odd"]);
    t.git(&["config", "branch.odd.description", "the odd one"]);
    let (w, oplog) = t.writer();
    let seen = look(&t, &folder);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    assert_eq!(newest(&w).undo, UndoState::CanBeUndone);
    let plan = w.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    let lines: Vec<String> = plan.lines.into_iter().map(|l| l.text).collect();
    assert_eq!(
        lines,
        [
            format!("Brings back the branch odd at {}.", &tip[..7]),
            format!("Adds the worktree at {} again.", text(&folder)),
        ]
    );
    undo_newest(&w).await.unwrap();
    assert_eq!(t.git(&["rev-parse", "odd"]), tip);
    assert_eq!(t.git(&["config", "branch.odd.description"]), "the odd one");
    assert!(!t.try_git(&["config", "--get", "branch.odd.remote"]));
    assert!(!t.try_git(&["config", "--get", "branch.odd.merge"]));
    for entry in oplog.list() {
        assert!(!entry.command.contains('\u{202e}'), "{}", entry.command);
        assert!(!entry.command.contains("ghp_made_up"), "{}", entry.command);
    }
}

/// The branch removed with its worktree had a setting whose value begins with `-`
/// and reads as an option to Git (`--file=<another file>`): the undo writes it back with
/// `--local` and `--` before the key, as a value, byte for byte, and no other file is
/// written.
#[tokio::test]
async fn remove_undo_writes_a_value_that_looks_like_an_option_back_as_a_value() {
    let t = based();
    let folder = beside(&t, "repo-dash");
    add_linked(&t, "dash", &folder);
    let elsewhere = beside(&t, "elsewhere-config");
    let value = format!("--file={}", elsewhere.display());
    t.git(&["config", "--add", "branch.dash.description", &value]);
    let before = crate::undo_refs::branch_entries(&t, "dash");
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();

    let plan = w.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert!(
        plan.commands
            .iter()
            .any(|c| c == "git config --local --add -- branch.dash.description <value>"),
        "{:?}",
        plan.commands
    );
    undo_newest(&w).await.unwrap();
    assert_eq!(crate::undo_refs::branch_entries(&t, "dash"), before);
    assert_eq!(
        t.git(&["config", "--get-all", "branch.dash.description"]),
        value
    );
    assert!(!elsewhere.exists(), "Git read the value as an option");
    assert_eq!(linked(&t), [text(&folder)]);
}

/// The branch removed with its worktree had settings holding a bare token and an
/// scp-form address with a password: they come back byte for byte, and neither value is in
/// the plan, the operation log (its entries and the event each one sends), the steps, or
/// the error and the finishing plan when the undo stops half-way at a write-back.
#[tokio::test]
async fn remove_undo_never_shows_a_value_it_writes_back() {
    let t = based();
    let folder = beside(&t, "repo-kept");
    add_linked(&t, "kept", &folder);
    let (token, scp) = (
        crate::undo_refs::token_word(),
        crate::undo_refs::scp_with_password(),
    );
    t.git(&["config", "--add", "branch.kept.description", &token]);
    t.git(&["config", "--add", "branch.kept.pushRemote", &scp]);
    let before = crate::undo_refs::branch_entries(&t, "kept");
    let (w, oplog, heard) = crate::undo_refs::writer_hearing(&t, &[]);
    let seen = look(&t, &folder);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    let hidden = |shown: &str, place: &str| {
        assert!(!shown.contains(&token), "{place}: {shown}");
        assert!(!shown.contains(&scp), "{place}: {shown}");
        assert!(!shown.contains("er2-pass"), "{place}: {shown}");
    };

    let plan = w.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.commands[1..3],
        [
            "git config --local --add -- branch.kept.description <value>",
            "git config --local --add -- branch.kept.pushRemote <value>",
        ]
    );
    hidden(&format!("{plan:?}"), "plan");

    // The config file locked: the branch comes back, then the first write-back fails.
    let lock = t.path().join(".git/config.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&w).await.unwrap_err();
    assert!(
        err.message.starts_with(
            "The undo stopped half-way: git config --local --add -- branch.kept.description \
             <value> failed"
        ),
        "{err:?}"
    );
    hidden(&format!("{err:?}"), "error");
    let finish = w.undo_plan().await.unwrap();
    assert!(
        finish
            .title
            .as_deref()
            .is_some_and(|t| t.starts_with("Finish undo")),
        "{finish:?}"
    );
    hidden(&format!("{finish:?}"), "finishing plan");

    std::fs::remove_file(&lock).unwrap();
    undo_newest(&w).await.unwrap();
    assert_eq!(crate::undo_refs::branch_entries(&t, "kept"), before);
    assert_eq!(t.git(&["config", "branch.kept.description"]), token);
    assert_eq!(t.git(&["config", "branch.kept.pushRemote"]), scp);
    assert_eq!(linked(&t), [text(&folder)]);
    hidden(&format!("{:?}", oplog.list()), "log");
    hidden(&format!("{:?}", heard.lock().unwrap()), "log events");
    hidden(&format!("{:?}", w.steps()), "steps");
}

#[tokio::test]
async fn remove_without_the_branch_keeps_it() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "keep", &folder);
    let w = writer(&t).await;
    w.worktree_remove(&text(&folder), false, &look(&t, &folder))
        .await
        .unwrap();
    assert!(linked(&t).is_empty());
    assert!(has_branch(&t, "keep"));
    undo_newest(&w).await.unwrap();
    assert_eq!(linked(&t), [text(&folder)]);
}

#[tokio::test]
async fn a_dirty_worktree_is_removed_by_force_once_confirmed_and_undo_says_the_files_are_gone() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "dirty", &folder);
    std::fs::write(folder.join("a.txt"), b"changed\n").unwrap();
    std::fs::write(folder.join("new.txt"), b"new\n").unwrap();
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    assert_eq!(seen.changed, 2);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    assert!(!folder.exists());
    let plan = w.undo_plan().await.unwrap();
    assert!(
        plan.lines
            .iter()
            .any(|l| l.text == "Files that were not committed in it do not come back."),
        "{plan:?}"
    );
}

#[tokio::test]
async fn a_stale_confirmation_deletes_nothing() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "work", &folder);
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    // More changed files than the dialog named.
    std::fs::write(folder.join("new.txt"), b"new\n").unwrap();
    let err = w
        .worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap_err();
    assert_eq!(err.message, STALE);
    assert!(folder.join("new.txt").exists());
    // HEAD moved.
    let seen = look(&t, &folder);
    in_worktree(
        &t,
        &folder,
        &["commit", "-q", "--allow-empty", "-m", "moved"],
    );
    let err = w
        .worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap_err();
    assert_eq!(err.message, STALE);
    assert_eq!(linked(&t), [text(&folder)]);
    assert!(has_branch(&t, "work"));
}

#[tokio::test]
async fn a_locked_worktree_is_refused_in_words() {
    let t = based();
    let folder = beside(&t, "locked-one");
    add_linked(&t, "held", &folder);
    t.git(&["worktree", "lock", &text(&folder)]);
    let w = writer(&t).await;
    let err = w
        .worktree_remove(&text(&folder), true, &look(&t, &folder))
        .await
        .unwrap_err();
    assert_eq!(
        err.message,
        "locked-one is locked. Unlock it with git worktree unlock, then remove it."
    );
    assert!(folder.exists() && has_branch(&t, "held"));
}

#[tokio::test]
async fn a_missing_worktree_is_removed_with_its_branch() {
    let t = based();
    let folder = beside(&t, "gone");
    add_linked(&t, "old-idea", &folder);
    std::fs::remove_dir_all(&folder).unwrap();
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    assert_eq!(seen.changed, 0);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    assert!(linked(&t).is_empty());
    assert!(!has_branch(&t, "old-idea"));
    assert!(!folder.exists());
}

#[tokio::test]
async fn only_a_linked_worktree_just_listed_is_removed() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "x", &folder);
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    let refused = async |path: &str| {
        w.worktree_remove(path, true, &seen)
            .await
            .unwrap_err()
            .message
    };
    // A path that is not listed is never echoed: not in the sentence, a step or the log.
    const NOT_LISTED: &str = "That worktree is no longer listed.";
    assert_eq!(refused(&text(t.path())).await, NOT_LISTED);
    // Byte for byte: a trailing slash or another spelling is not the listed path.
    let slash = format!("{}/", text(&folder));
    assert_eq!(refused(&slash).await, NOT_LISTED);
    assert_eq!(refused("/nowhere/odd-name-xyz").await, NOT_LISTED);
    assert!(
        w.steps()
            .steps
            .iter()
            .all(|s| !s.title.contains("odd-name-xyz")
                && !s
                    .title
                    .contains(t.path().file_name().unwrap().to_str().unwrap())),
        "{:?}",
        w.steps().steps
    );
    let err =
        worktree_ops::look(&t.repo(), &status_reader(&t), "/nowhere/odd-name-xyz").unwrap_err();
    assert_eq!(err.message, NOT_LISTED);
    // A branch the listed worktree does not have is not recorded either.
    let other = WorktreeLook {
        branch: Some("odd-branch-xyz".into()),
        ..seen.clone()
    };
    assert_eq!(
        w.worktree_remove(&text(&folder), true, &other)
            .await
            .unwrap_err()
            .message,
        STALE
    );
    assert!(
        w.steps().steps.iter().all(|s| !s.title.contains("odd")),
        "{:?}",
        w.steps().steps
    );
    assert_eq!(linked(&t), [text(&folder)]);

    // From the worktree's own tab.
    let own = RepoWriter::new(
        Repo::open_isolated(&folder).unwrap(),
        std::sync::Arc::new(memegit_core::write::GitRunner::new(
            memegit_core::platform::locate_git().unwrap(),
            EnvSource::fixed(t.clean_env()),
            std::sync::Arc::new(memegit_core::oplog::OpLog::new(|_| {})),
            None,
            None,
        )),
        2,
    );
    let err = own
        .worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap_err();
    assert_eq!(
        err.message,
        "This tab shows this worktree. Remove it from another tab."
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_removal_that_fails_leaves_the_branch() {
    let t = based();
    let folder = beside(&t, "stuck");
    add_linked(&t, "stays", &folder);
    // A folder Git cannot empty.
    let sub = folder.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("f"), b"f\n").unwrap();
    in_worktree(&t, &folder, &["add", "sub/f"]);
    in_worktree(&t, &folder, &["commit", "-q", "-m", "sub"]);
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    let result = w.worktree_remove(&text(&folder), true, &seen).await;
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
    let err = result.unwrap_err();
    // Git's own failure, not a refusal before it ran.
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.log_entry.is_some(), "{err:?}");
    assert!(has_branch(&t, "stays"));
}

#[tokio::test]
async fn removing_from_a_linked_tab_never_offers_the_main_worktree() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "x", &folder);
    let refs = refs::list(&Repo::open_isolated(&folder).unwrap()).unwrap();
    let main = refs.worktrees.iter().find(|w| w.is_main).unwrap();
    let err = worktree_ops::look(
        &Repo::open_isolated(&folder).unwrap(),
        &status_reader(&t),
        &main.path,
    )
    .unwrap_err();
    assert_eq!(err.message, "That worktree is no longer listed.");
}

// ----- the branch refusals -----

#[tokio::test]
async fn deleting_or_switching_to_a_branch_checked_out_elsewhere_is_refused_in_words() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "feature/x", &folder);
    let w = writer(&t).await;
    let err = w.branch_delete("feature/x", true).await.unwrap_err();
    assert_eq!(
        err.message,
        format!(
            "feature/x is checked out in the worktree at {}. Remove that worktree with its branch instead.",
            text(&folder)
        )
    );
    let err = w.branch_switch("feature/x").await.unwrap_err();
    assert_eq!(
        err.message,
        format!(
            "feature/x is checked out in the worktree at {}.",
            text(&folder)
        )
    );
    assert!(has_branch(&t, "feature/x"));

    // From the linked tab, the main worktree's branch.
    let linked_tab = RepoWriter::new(
        Repo::open_isolated(&folder).unwrap(),
        std::sync::Arc::new(memegit_core::write::GitRunner::new(
            memegit_core::platform::locate_git().unwrap(),
            EnvSource::fixed(t.clean_env()),
            std::sync::Arc::new(memegit_core::oplog::OpLog::new(|_| {})),
            None,
            None,
        )),
        2,
    );
    let err = linked_tab.branch_delete("main", true).await.unwrap_err();
    assert_eq!(
        err.message,
        format!(
            "main is checked out in the main worktree at {}. Switch that worktree to another branch first.",
            text(t.path())
        )
    );
    assert_eq!(err.kind, ErrorKind::GitFailed);
}

#[tokio::test]
async fn a_failed_step_kind_is_not_undoable() {
    let t = based();
    let w = writer(&t).await;
    let _ = w.worktree_add("relative", "x", Some("main")).await;
    let step = newest(&w);
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));
}

// ----- the removal and its look, folder names, submodules -----

#[tokio::test]
async fn a_branch_the_dialog_did_not_name_is_never_deleted() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "named", &folder);
    t.git(&["branch", "other"]);
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    assert_eq!(seen.branch.as_deref(), Some("named"));
    // Switched in that worktree, at the same commit, after the dialog looked.
    in_worktree(&t, &folder, &["switch", "-q", "other"]);
    let err = w
        .worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap_err();
    assert_eq!(err.message, STALE);
    assert!(has_branch(&t, "other"));
    assert!(has_branch(&t, "named"));
    assert_eq!(linked(&t), [text(&folder)]);
    // A new branch made there instead.
    in_worktree(&t, &folder, &["switch", "-q", "-c", "tmp"]);
    let err = w
        .worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap_err();
    assert_eq!(err.message, STALE);
    assert!(has_branch(&t, "tmp"));
}

#[tokio::test]
async fn a_detached_worktree_counts_the_commits_only_its_head_reaches() {
    let t = based();
    let folder = beside(&t, "wt");
    t.git(&["worktree", "add", "-q", "--detach", &text(&folder)]);
    assert_eq!(look(&t, &folder).commits, 0);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "one"]);
    in_worktree(&t, &folder, &["commit", "-q", "--allow-empty", "-m", "two"]);
    let seen = look(&t, &folder);
    assert_eq!(seen.branch, None);
    assert_eq!((seen.commits, seen.commits_more), (2, false));
    // A tag keeps them reachable.
    t.git(&[
        "tag",
        "kept",
        &in_worktree(&t, &folder, &["rev-parse", "HEAD"]),
    ]);
    assert_eq!(look(&t, &folder).commits, 0);
}

#[tokio::test]
async fn a_folder_with_dot_dot_is_decided_on_its_normalised_path() {
    let t = based();
    let w = writer(&t).await;
    let repo = t.path();
    let name = repo.file_name().unwrap().to_str().unwrap();
    // Through a folder that does not exist, back into the repository.
    let sneaky = format!("{}/nowhere/../{name}/inside", text(repo.parent().unwrap()));
    assert_eq!(
        w.worktree_add(&sneaky, "x", Some("main"))
            .await
            .unwrap_err()
            .message,
        "Choose a folder outside the repository."
    );
    // Back onto a folder that is not empty.
    let full = beside(&t, "full");
    std::fs::create_dir(&full).unwrap();
    std::fs::write(full.join("f"), b"f").unwrap();
    let onto_full = format!("{}/nowhere/../full", text(repo.parent().unwrap()));
    assert_eq!(
        w.worktree_add(&onto_full, "y", Some("main"))
            .await
            .unwrap_err()
            .message,
        format!("{onto_full} exists and is not empty.")
    );
    // Above the root cannot be normalised.
    assert_eq!(
        w.worktree_add("/../../x", "z", Some("main"))
            .await
            .unwrap_err()
            .message,
        "\"/../../x\" is not a full path."
    );
    // A `.` and a `..` that stay outside: Git gets the normalised path.
    let fine = format!("{}/./nowhere/../wt-fine", text(repo.parent().unwrap()));
    let path = w.worktree_add(&fine, "fine", Some("main")).await.unwrap();
    assert_eq!(path, text(&beside(&t, "wt-fine")));
    assert_eq!(linked(&t), [text(&beside(&t, "wt-fine"))]);
}

#[tokio::test]
async fn a_different_set_of_changed_files_with_the_same_count_is_stale() {
    let t = based();
    let folder = beside(&t, "wt");
    add_linked(&t, "work", &folder);
    std::fs::write(folder.join("one.txt"), b"1\n").unwrap();
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    assert_eq!(seen.changed, 1);
    std::fs::remove_file(folder.join("one.txt")).unwrap();
    std::fs::write(folder.join("two.txt"), b"2\n").unwrap();
    let err = w
        .worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap_err();
    assert_eq!(err.message, STALE);
    assert!(folder.join("two.txt").exists());
    // The same set, looked at again: removed.
    let again = look(&t, &folder);
    assert_eq!(again.changes, look(&t, &folder).changes);
    w.worktree_remove(&text(&folder), true, &again)
        .await
        .unwrap();
    assert!(!folder.exists());
}

#[tokio::test]
async fn a_worktree_with_a_populated_submodule_is_named_then_removed_by_force() {
    let sub = based();
    let t = based();
    t.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &text(sub.path()),
        "sub",
    ]);
    t.git(&["commit", "-q", "-m", "sub"]);
    let folder = beside(&t, "wt");
    add_linked(&t, "work", &folder);
    let w = writer(&t).await;
    // Not populated there: nothing to name, removed as usual.
    assert_eq!(look(&t, &folder).submodules, 0);
    in_worktree(
        &t,
        &folder,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "-q",
            "--init",
        ],
    );
    let seen = look(&t, &folder);
    assert_eq!(seen.submodules, 1);
    assert_eq!(seen.changed, 0);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    assert!(!folder.exists());
    assert!(!has_branch(&t, "work"));
}

#[tokio::test]
async fn a_folder_with_a_space_is_added_listed_and_removed() {
    let t = based();
    let folder = beside(&t, "my work tree");
    let w = writer(&t).await;
    let path = w
        .worktree_add(&text(&folder), "spaced", Some("main"))
        .await
        .unwrap();
    assert_eq!(path, text(&folder));
    assert_eq!(linked(&t), [text(&folder)]);
    let gix = gix::open(t.path()).unwrap();
    let listed = memegit_core::read::worktrees::list(&gix);
    assert_eq!(listed[1].path, text(&folder));
    assert_eq!(listed[1].name, "my work tree");
    let seen = look(&t, &folder);
    w.worktree_remove(&path, true, &seen).await.unwrap();
    assert!(!folder.exists());
    assert!(linked(&t).is_empty());
    assert!(!has_branch(&t, "spaced"));
}

// ----- undo of an add and of a removal, and the removal's reads -----

#[tokio::test]
async fn undo_of_add_says_the_folder_goes_with_everything_in_it() {
    let t = based();
    let w = writer(&t).await;
    let folder = beside(&t, "wt");
    w.worktree_add(&text(&folder), "fresh", Some("main"))
        .await
        .unwrap();
    let plan = w.undo_plan().await.unwrap();
    let lines: Vec<&str> = plan.lines.iter().map(|l| l.text.as_str()).collect();
    assert!(
        lines.contains(
            &format!(
                "Removes the worktree at {}, with everything in it.",
                text(&folder)
            )
            .as_str()
        ),
        "{lines:?}"
    );
}

#[tokio::test]
async fn undo_of_a_removal_says_its_submodules_do_not_come_back() {
    let sub = based();
    let t = based();
    t.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &text(sub.path()),
        "sub",
    ]);
    t.git(&["commit", "-q", "-m", "sub"]);
    let folder = beside(&t, "wt");
    add_linked(&t, "work", &folder);
    in_worktree(
        &t,
        &folder,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "-q",
            "--init",
        ],
    );
    let w = writer(&t).await;
    let seen = look(&t, &folder);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    let plan = w.undo_plan().await.unwrap();
    assert!(
        plan.lines
            .iter()
            .any(|l| l.text == "1 submodule checked out in it does not come back."),
        "{plan:?}"
    );
}

/// The removal's check before its step reads the worktree list off the async
/// runtime (on the blocking pool), not on the thread that runs the app's tasks.
#[tokio::test(flavor = "current_thread")]
async fn the_removal_reads_the_worktree_list_off_the_async_thread() {
    let t = based();
    let folder = beside(&t, "wt-off");
    add_linked(&t, "off", &folder);
    let w = t.writer().0;
    let here = std::thread::current().id();
    w.worktree_remove(&text(&folder), false, &look(&t, &folder))
        .await
        .unwrap();
    let read_on = worktree_ops::removal_list_read_thread(&text(&folder)).expect("read");
    assert_ne!(read_on, here, "the list was read on the async thread");
    assert!(linked(&t).is_empty());
}

/// With Git's tracing on in the environment the app hands on,
/// the value of a setting of the branch a worktree removal deleted is in none of the log
/// entries' commands and outputs, the plan, or the half-way error's message and detail.
#[tokio::test]
async fn remove_undo_keeps_a_value_out_of_gits_trace() {
    let t = based();
    let folder = beside(&t, "repo-traced");
    add_linked(&t, "traced", &folder);
    let token = crate::undo_refs::token_word();
    t.git(&["config", "--add", "branch.traced.description", &token]);
    let before = crate::undo_refs::branch_entries(&t, "traced");
    let (w, oplog, heard) = crate::undo_refs::writer_hearing(&t, &crate::undo_refs::TRACING);
    let seen = look(&t, &folder);
    w.worktree_remove(&text(&folder), true, &seen)
        .await
        .unwrap();
    let plan = w.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert!(!format!("{plan:?}").contains(&token), "{plan:?}");

    let lock = t.path().join(".git/config.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&w).await.unwrap_err();
    assert!(
        err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    assert!(!err.message.contains(&token), "{}", err.message);
    let detail = err.detail.clone().unwrap_or_default();
    assert!(!detail.contains(&token), "{detail}");
    std::fs::remove_file(&lock).unwrap();
    undo_newest(&w).await.unwrap();
    assert_eq!(crate::undo_refs::branch_entries(&t, "traced"), before);
    assert_eq!(linked(&t), [text(&folder)]);
    for entry in oplog.list().iter().chain(heard.lock().unwrap().iter()) {
        assert!(!entry.command.contains(&token), "{}", entry.command);
        assert!(!entry.output.contains(&token), "{}", entry.output);
    }
}

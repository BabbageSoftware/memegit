//! Interactive rebase: the dialog's read (`rebase_list`) and the write
//! (`RepoWriter::rebase_interactive`), its stops, its messages, its undo and the Git
//! settings it goes through. Every test makes its own repository; no editor opens (the
//! runner's environment says `GIT_EDITOR=true` unless the app sets its own).

use crate::common::{TestRepo, newest, undo_newest};
use perseus_core::ErrorKind;
use perseus_core::read::rebase_list::{
    DETACHED, HOLDS_MERGE, MAX_COMMITS, NOT_ON_BRANCH, RebaseFrom, RebaseList, rebase_list,
    rebase_starts,
};
use perseus_core::read::status::{OpKind, RebaseStep};
use perseus_core::steps::{StepKind, UndoState};
use perseus_core::write::conflict_ops::{STAGED_AT_REFUSED_MESSAGE, UNSTAGED};
use perseus_core::write::rebase_interactive::{AMEND_FAILED, MESSAGE_REFUSED};
use perseus_core::write::rebase_interactive::{
    CHANGED, EMPTY_MESSAGE, NOTHING_LEFT, RebaseAction, RebaseLine, RebasePlan, UNCOMMITTED,
};
use perseus_core::write::{OpOutcome, RepoWriter, ResetMode};

use RebaseAction::{Drop, Fixup, Pick, Reword, Squash};

/// `main` with `base`, then four commits each adding its own file: `one`..`four`.
/// Returns the ids, oldest first, `base` first.
fn four() -> (TestRepo, Vec<String>) {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    let mut ids = vec![repo.commit("base")];
    for name in ["one", "two", "three", "four"] {
        repo.write(&format!("{name}.txt"), format!("{name}\n").as_bytes());
        ids.push(repo.commit(name));
    }
    (repo, ids)
}

fn list(repo: &TestRepo, from: RebaseFrom) -> RebaseList {
    rebase_list(&repo.repo(), &from).unwrap()
}

fn refusal(repo: &TestRepo, from: RebaseFrom) -> String {
    rebase_list(&repo.repo(), &from).unwrap_err().message
}

/// The plan for `list` with `actions` (newest first, one per line) and no messages.
fn plan(list: &RebaseList, from: RebaseFrom, actions: &[RebaseAction]) -> RebasePlan {
    assert_eq!(actions.len(), list.commits.len());
    RebasePlan {
        from,
        branch: list.branch.clone(),
        tip: list.tip.clone(),
        base: list.base.clone(),
        lines: list
            .commits
            .iter()
            .zip(actions)
            .map(|(c, a)| RebaseLine {
                id: c.id.clone(),
                action: *a,
                message: None,
            })
            .collect(),
    }
}

/// The subjects of the branch, newest first, down to (not including) `base`.
fn subjects(repo: &TestRepo, base: &str) -> Vec<String> {
    repo.git(&["log", "--format=%s", &format!("{base}..HEAD")])
        .lines()
        .map(str::to_string)
        .collect()
}

/// HEAD's commit message, byte for byte.
fn message(repo: &TestRepo, rev: &str) -> Vec<u8> {
    let raw = repo.git_bytes(&["cat-file", "commit", rev]);
    let at = raw.windows(2).position(|w| w == b"\n\n").unwrap();
    raw[at + 2..].to_vec()
}

fn files_at(repo: &TestRepo, rev: &str) -> Vec<String> {
    repo.git(&["ls-tree", "--name-only", rev])
        .lines()
        .map(str::to_string)
        .collect()
}

fn leftovers(repo: &TestRepo) -> Vec<String> {
    let git = repo.path().join(".git");
    ["perseus-rebase", "rebase-merge/perseus"]
        .iter()
        .filter(|p| git.join(p).exists())
        .map(|p| p.to_string())
        .collect()
}

async fn run(writer: &RepoWriter, plan: &RebasePlan) -> perseus_core::Result<OpOutcome> {
    writer.rebase_interactive(plan).await
}

// ----- the read -----

#[test]
fn from_a_commit_lists_it_and_every_later_commit_newest_first() {
    let (repo, ids) = four();
    let from = RebaseFrom::Commit(ids[2].clone());
    let l = list(&repo, from);
    assert_eq!(l.branch, "main");
    assert_eq!(l.base.as_deref(), Some(ids[1].as_str()));
    assert_eq!(l.tip, ids[4]);
    let shown: Vec<_> = l.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(shown, ["four", "three", "two"]);
    assert_eq!(l.commits[0].id, ids[4]);
    assert_eq!(l.commits[0].short_id, ids[4][..7]);
    assert_eq!(l.commits[0].message, "four\n");
    assert!(l.commits.iter().all(|c| c.remote.is_none()));
    assert_eq!(l.published_on, None);
}

#[test]
fn from_the_root_commit_there_is_no_base() {
    let (repo, ids) = four();
    let l = list(&repo, RebaseFrom::Commit(ids[0].clone()));
    assert_eq!(l.base, None);
    assert_eq!(l.commits.len(), 5);
}

#[test]
fn onto_a_branch_lists_what_it_lacks_and_its_commit_is_the_base() {
    let (repo, ids) = four();
    repo.git(&["branch", "other", &ids[2]]);
    repo.git(&["switch", "-q", "other"]);
    repo.write("o.txt", b"o\n");
    let other = repo.commit("on other");
    repo.git(&["switch", "-q", "main"]);
    let l = list(&repo, RebaseFrom::Onto("refs/heads/other".into()));
    assert_eq!(l.base.as_deref(), Some(other.as_str()));
    let shown: Vec<_> = l.commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(shown, ["four", "three"]);
}

#[test]
fn the_read_refuses_what_the_design_refuses() {
    let (repo, ids) = four();
    // Not on the current branch.
    repo.git(&["switch", "-q", "-c", "side", &ids[1]]);
    repo.write("s.txt", b"s\n");
    let side = repo.commit("side");
    repo.git(&["switch", "-q", "main"]);
    assert_eq!(
        refusal(&repo, RebaseFrom::Commit(side.clone())),
        NOT_ON_BRANCH
    );
    // A merge in the range.
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    assert_eq!(
        refusal(&repo, RebaseFrom::Commit(ids[2].clone())),
        HOLDS_MERGE
    );
    assert_eq!(
        HOLDS_MERGE,
        "These commits include a merge. GitPerseus does not rebase merges interactively."
    );
    // Detached.
    repo.git(&["switch", "-q", "--detach", &ids[4]]);
    assert_eq!(refusal(&repo, RebaseFrom::Commit(ids[2].clone())), DETACHED);
}

#[test]
fn more_than_200_commits_are_refused_with_their_number() {
    let repo = TestRepo::new();
    let first = repo.commit_at("c0", 1_000_000_000);
    for i in 1..=MAX_COMMITS {
        repo.commit_at(&format!("c{i}"), 1_000_000_000 + i as i64);
    }
    assert_eq!(
        refusal(&repo, RebaseFrom::Commit(first.clone())),
        "That is more than 200 commits. GitPerseus rebases up to 200 interactively."
    );
    let second = repo.git(&["rev-parse", "HEAD~199"]);
    assert_eq!(list(&repo, RebaseFrom::Commit(second)).commits.len(), 200);
}

#[test]
fn another_operation_in_progress_is_refused() {
    let (repo, ids) = four();
    repo.git(&["switch", "-q", "-c", "x", &ids[3]]);
    repo.write("four.txt", b"other four\n");
    repo.commit("x");
    repo.git(&["switch", "-q", "main"]);
    assert!(!repo.try_git(&["merge", "x"]));
    assert_eq!(
        refusal(&repo, RebaseFrom::Commit(ids[2].clone())),
        "A merge is in progress. Continue or abort it first."
    );
}

#[test]
fn each_commit_names_the_first_remote_branch_that_reaches_it_upstream_first() {
    let (repo, ids) = four();
    // `origin/aaa` reaches `three`, the upstream `origin/main` reaches only `two`.
    repo.git(&["update-ref", "refs/remotes/origin/aaa", &ids[3]]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &ids[2]]);
    repo.git(&["config", "remote.origin.url", "/nowhere"]);
    repo.git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
    repo.git(&["config", "branch.main.remote", "origin"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
    let l = list(&repo, RebaseFrom::Commit(ids[1].clone()));
    let remotes: Vec<_> = l.commits.iter().map(|c| c.remote.as_deref()).collect();
    assert_eq!(
        remotes,
        [
            None,
            Some("origin/aaa"),
            Some("origin/main"),
            Some("origin/main")
        ]
    );
    assert_eq!(l.published_on.as_deref(), Some("origin/main"));
}

#[test]
fn the_starts_go_down_to_the_first_merge() {
    let (repo, ids) = four();
    let subjects = |repo: &TestRepo| -> Vec<String> {
        rebase_starts(&repo.repo())
            .unwrap()
            .into_iter()
            .map(|s| s.subject)
            .collect()
    };
    assert_eq!(subjects(&repo), ["four", "three", "two", "one", "base"]);
    repo.git(&["switch", "-q", "-c", "side", &ids[1]]);
    repo.write("s.txt", b"s\n");
    repo.commit("side");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "-m", "merge side", "side"]);
    repo.write("five.txt", b"5\n");
    repo.commit("five");
    assert_eq!(subjects(&repo), ["five"]);
    let start = &rebase_starts(&repo.repo()).unwrap()[0];
    assert_eq!(start.short_id, start.id[..7]);
}

// ----- the write -----

#[tokio::test(flavor = "current_thread")]
async fn reorder_reword_squash_fixup_and_drop_in_one_step() {
    let (repo, ids) = four();
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    // Newest first: four, three, two, one.
    let mut p = plan(&l, from, &[Pick, Drop, Fixup, Reword]);
    // Move `four` below `two`'s fixup... keep it simple: swap four and three.
    p.lines.swap(0, 1);
    // Now: three (Drop), four (Pick), two (Fixup into one), one (Reword).
    p.lines[3].message = Some("first, reworded\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &ids[0]), ["four", "first, reworded"]);
    assert_eq!(message(&repo, "HEAD~1"), b"first, reworded\n");
    assert_eq!(
        files_at(&repo, "HEAD~1"),
        ["base.txt", "one.txt", "two.txt"]
    );
    assert_eq!(
        files_at(&repo, "HEAD"),
        ["base.txt", "four.txt", "one.txt", "two.txt"]
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Rebase);
    assert_eq!(step.title, "Rebase 4 commits of main interactively");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert!(leftovers(&repo).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn a_message_reaches_git_byte_for_byte_and_never_a_log_line() {
    let (repo, ids) = four();
    // Settings that would change a message if Git cleaned it up.
    repo.git(&["config", "core.commentChar", ";"]);
    repo.git(&["config", "commit.cleanup", "strip"]);
    let typed = "Reworded  \n\n# a line that starts with the comment character\n; and this\n\n\ntrailing\t\n";
    let joined = "Joined subject\n\n#keep\n";
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    // four: Reword; three: Squash into two; two: Pick (gets the joined message); one: Pick.
    let mut p = plan(&l, from, &[Reword, Squash, Pick, Pick]);
    p.lines[0].message = Some(typed.into());
    p.lines[2].message = Some(joined.into());
    let (writer, oplog) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(message(&repo, "HEAD"), typed.as_bytes());
    assert_eq!(message(&repo, "HEAD~1"), joined.as_bytes());
    assert_eq!(
        files_at(&repo, "HEAD~1"),
        ["base.txt", "one.txt", "three.txt", "two.txt"]
    );
    assert_eq!(message(&repo, "HEAD~2"), b"one\n");
    for entry in oplog.list() {
        let text = format!("{}\n{}", entry.command, entry.output);
        assert!(
            !text.contains("Reworded") && !text.contains("Joined"),
            "{text}"
        );
    }
    assert_eq!(
        newest(&writer).title,
        "Rebase 4 commits of main interactively"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn git_settings_do_not_make_the_result_differ_from_the_dialog() {
    let (repo, ids) = four();
    for (key, value) in [
        ("rebase.autoSquash", "true"),
        ("rebase.autoStash", "true"),
        ("rebase.updateRefs", "true"),
        ("rebase.missingCommitsCheck", "error"),
        ("rebase.abbreviateCommands", "true"),
        ("rebase.instructionFormat", "%s %an"),
        ("sequence.editor", "false"),
        ("core.editor", "false"),
        ("rebase.rebaseMerges", "true"),
    ] {
        repo.git(&["config", key, value]);
    }
    // A branch at a commit in the range: `rebase.updateRefs` would move it.
    repo.git(&["branch", "keep", &ids[2]]);
    // `fixup! two` would be moved by `rebase.autoSquash`.
    repo.write("f.txt", b"f\n");
    repo.commit("fixup! two");
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick, Reword, Drop, Pick]);
    p.lines[2].message = Some("three again\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        subjects(&repo, &ids[0]),
        ["fixup! two", "four", "three again", "one"]
    );
    assert_eq!(repo.git(&["rev-parse", "keep"]), ids[2]);
}

#[tokio::test(flavor = "current_thread")]
async fn from_the_root_commit_rewrites_it_too() {
    let (repo, ids) = four();
    let from = RebaseFrom::Commit(ids[0].clone());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick, Pick, Fixup, Reword]);
    p.lines[4].message = Some("the start\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        repo.git(&["log", "--format=%s"])
            .lines()
            .collect::<Vec<_>>(),
        ["four", "three", "two", "the start"]
    );
    assert_eq!(files_at(&repo, "HEAD~3"), ["base.txt", "one.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn onto_a_branch_replays_on_it() {
    let (repo, ids) = four();
    repo.git(&["switch", "-q", "-c", "other", &ids[2]]);
    repo.write("o.txt", b"o\n");
    let other = repo.commit("on other");
    repo.git(&["switch", "-q", "main"]);
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick]);
    p.lines.swap(0, 1);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["three", "four"]);
    assert_eq!(repo.git(&["rev-parse", "HEAD~2"]), other);
}

#[tokio::test(flavor = "current_thread")]
async fn the_write_refuses_with_nothing_run() {
    let (repo, ids) = four();
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    let (writer, oplog) = repo.writer();
    let before = repo.state();
    let refused = async |p: &RebasePlan| run(&writer, p).await.unwrap_err().message;

    let mut p = plan(&l, from.clone(), &[Reword, Pick, Pick, Pick]);
    assert_eq!(refused(&p).await, EMPTY_MESSAGE);
    p.lines[0].message = Some(" \n\n".into());
    assert_eq!(refused(&p).await, EMPTY_MESSAGE);
    let mut p = plan(&l, from.clone(), &[Squash, Pick, Pick, Pick]);
    p.lines[0].message = Some("on the joined line, not its target\n".into());
    assert_eq!(refused(&p).await, "The rebase plan is not valid.");
    let p = plan(&l, from.clone(), &[Drop, Drop, Drop, Drop]);
    assert_eq!(refused(&p).await, NOTHING_LEFT);
    assert_eq!(NOTHING_LEFT, "Nothing would be left.");
    let p = plan(&l, from.clone(), &[Pick, Pick, Pick, Fixup]);
    assert!(refused(&p).await.contains("nothing below it to join into"));
    let p = plan(&l, from.clone(), &[Pick, Pick, Fixup, Drop]);
    assert!(refused(&p).await.contains("nothing below it to join into"));

    // What the dialog showed is no longer so.
    assert_eq!(
        CHANGED,
        "The branch changed since you opened this. Open it again."
    );
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick]);
    p.lines[1].id = p.lines[0].id.clone();
    assert_eq!(refused(&p).await, CHANGED, "an id twice");
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick]);
    p.lines.pop();
    assert_eq!(refused(&p).await, CHANGED, "an id missing");
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick]);
    p.lines[3].id = ids[0].clone();
    assert_eq!(refused(&p).await, CHANGED, "an id outside the range");
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick]);
    p.lines[3].id = "-oops".into();
    assert_eq!(refused(&p).await, CHANGED, "not an id");
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick]);
    p.base = Some(ids[2].clone());
    assert_eq!(refused(&p).await, CHANGED, "another base");
    assert_eq!(repo.state(), before);

    // The tip moved.
    repo.write("five.txt", b"five\n");
    repo.commit("five");
    let p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick]);
    assert_eq!(refused(&p).await, CHANGED);

    // Uncommitted changes.
    let l = list(&repo, from.clone());
    repo.write("one.txt", b"changed\n");
    let p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick, Pick]);
    assert_eq!(refused(&p).await, UNCOMMITTED);
    assert_eq!(UNCOMMITTED, "Commit or stash your changes first.");
    repo.git(&["checkout", "--", "one.txt"]);
    // An untracked file is allowed, as Git allows it.
    repo.write("untracked.txt", b"u\n");
    let p = plan(&l, from.clone(), &[Pick, Pick, Pick, Pick, Drop]);
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert!(
        !oplog
            .list()
            .iter()
            .any(|e| e.command.contains("rebase") && e.exit_code != Some(0)),
        "no refused plan ran Git"
    );
}

/// `four()` plus a branch `other` from `base` that changes `two.txt` and `four.txt`:
/// replaying `two` and `four` onto it conflicts.
fn conflicting() -> (TestRepo, Vec<String>, String) {
    let (repo, ids) = four();
    repo.git(&["switch", "-q", "-c", "other", &ids[0]]);
    repo.write("two.txt", b"other two\n");
    repo.write("four.txt", b"other four\n");
    let other = repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    (repo, ids, other)
}

fn status_of(repo: &TestRepo) -> perseus_core::read::status::Status {
    crate::common::status(&repo.repo()).unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn a_conflict_stops_and_continue_carries_on_with_every_message() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // four: Reword (conflicts too), three: Reword, two: Pick (conflicts), one: Reword.
    let mut p = plan(&l, from, &[Reword, Reword, Pick, Reword]);
    p.lines[0].message = Some("four, after a stop  \n\n# kept\n".into());
    p.lines[1].message = Some("three, after a stop\n".into());
    p.lines[3].message = Some("one, before the stop\n".into());
    let (writer, oplog) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    let status = status_of(&repo);
    assert_eq!(status.in_progress, Some(OpKind::Rebase));
    assert_eq!(
        status.rebase_step,
        Some(RebaseStep {
            number: 2,
            total: 4,
            drops_joined: false,
            message_refused: false,
            head_moved: false,
        })
    );
    assert_eq!(newest(&writer).undo, UndoState::InProgress(OpKind::Rebase));
    assert_eq!(leftovers(&repo), ["rebase-merge/perseus"]);

    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert_eq!(
        status_of(&repo).rebase_step,
        Some(RebaseStep {
            number: 4,
            total: 4,
            drops_joined: false,
            message_refused: false,
            head_moved: false,
        })
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);

    assert_eq!(
        subjects(&repo, &other),
        [
            "four, after a stop",
            "three, after a stop",
            "two",
            "one, before the stop"
        ]
    );
    assert_eq!(message(&repo, "HEAD"), b"four, after a stop  \n\n# kept\n");
    assert_eq!(
        message(&repo, "HEAD~2"),
        b"two\n",
        "a continued pick keeps its message"
    );
    assert!(leftovers(&repo).is_empty());
    assert_eq!(status_of(&repo).rebase_step, None);
    for entry in oplog.list() {
        let text = format!("{}\n{}", entry.command, entry.output);
        assert!(
            !text.contains("after a stop") && !text.contains("before the stop"),
            "{text}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_conflict_in_a_joined_commit_keeps_the_joined_message() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // four: Pick (conflicts), three: Pick, two: Squash into one (conflicts), one: Pick.
    let mut p = plan(&l, from, &[Pick, Pick, Squash, Pick]);
    let joined = "one and two  \n\n# both\n";
    p.lines[3].message = Some(joined.into());
    let (writer, oplog) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    // Skip `four`: its changes are left out.
    assert_eq!(writer.op_skip(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["three", "one and two"]);
    assert_eq!(message(&repo, "HEAD~1"), joined.as_bytes());
    assert_eq!(repo.git(&["show", "HEAD:four.txt"]), "other four");
    assert!(leftovers(&repo).is_empty());
    for entry in oplog.list() {
        let text = format!("{}\n{}", entry.command, entry.output);
        assert!(
            !text.contains("one and two") && !text.contains("# both"),
            "{text}"
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn abort_puts_everything_back_and_leaves_nothing() {
    let (repo, _, _) = conflicting();
    let before = repo.state();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick, Pick, Reword]);
    p.lines[3].message = Some("typed\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    writer.op_abort().await.unwrap();
    assert_eq!(repo.state(), before);
    assert!(leftovers(&repo).is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn undo_puts_the_branch_back_where_it_was() {
    let (repo, ids) = four();
    let before = repo.state();
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Reword, Drop, Pick, Pick]);
    p.lines[0].message = Some("new four\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
}

#[tokio::test(flavor = "current_thread")]
async fn a_folder_left_by_a_killed_run_is_found_by_its_name() {
    let (repo, ids) = four();
    let staging = repo.path().join(".git/perseus-rebase");
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("todo"), b"pick nothing\n").unwrap();
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Drop, Pick]);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &ids[0]), ["four", "three", "one"]);
    assert!(leftovers(&repo).is_empty());
}

/// A rebase the app stopped while it was called memegit (up to 0.2.2) kept its messages in
/// `rebase-merge/memegit`: a continue after the rename still gives each reworded commit the
/// message typed in the dialog.
#[tokio::test(flavor = "current_thread")]
async fn a_rebase_stopped_before_the_rename_keeps_its_messages() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Reword, Reword, Pick, Reword]);
    p.lines[0].message = Some("four, after a stop\n".into());
    p.lines[1].message = Some("three, after a stop\n".into());
    p.lines[3].message = Some("one, before the stop\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    drop(writer);
    let rebase = repo.path().join(".git/rebase-merge");
    std::fs::rename(rebase.join("perseus"), rebase.join("memegit")).unwrap();

    let (writer, _) = repo.writer();
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert!(
        !rebase.join("perseus").exists(),
        "nothing moved into the new name"
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        subjects(&repo, &other),
        [
            "four, after a stop",
            "three, after a stop",
            "two",
            "one, before the stop"
        ]
    );
}

/// A link at the old name is never taken for the folder.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_link_at_the_old_rebase_folder_is_not_followed() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Reword, Reword, Pick, Reword]);
    p.lines[0].message = Some("four, after a stop\n".into());
    p.lines[1].message = Some("three, after a stop\n".into());
    p.lines[3].message = Some("one, before the stop\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    drop(writer);
    let rebase = repo.path().join(".git/rebase-merge");
    let elsewhere = tempfile::tempdir().unwrap();
    let moved = elsewhere.path().join("kept");
    std::fs::rename(rebase.join("perseus"), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, rebase.join("memegit")).unwrap();

    let (writer, _) = repo.writer();
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    writer.op_continue(false).await.unwrap();
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    // Git kept the commits' own messages: the folder behind the link was not read.
    assert_eq!(
        subjects(&repo, &other),
        ["four", "three", "two", "one, before the stop"]
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn what_the_app_writes_is_readable_by_the_person_only() {
    use std::os::unix::fs::PermissionsExt;
    let (repo, _, _) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Reword, Pick, Pick, Pick]);
    p.lines[0].message = Some("later\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    let kept = repo.path().join(".git/rebase-merge/perseus");
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&kept), 0o700);
    let files: Vec<_> = std::fs::read_dir(&kept)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(
        files.len(),
        2,
        "the todo list is gone; one message and the stop's record are left"
    );
    assert!(kept.join("stop").is_file());
    for file in &files {
        assert_eq!(mode(file), 0o600, "{file:?}");
    }
    writer.op_abort().await.unwrap();
}

// ----- more of the rebase, among them empty and joined commits, undo and restarts -----

/// `four()` plus a branch `other` from `base` that already holds `one`'s change: replayed
/// onto it, `one` becomes empty.
fn holding_one() -> (TestRepo, Vec<String>, String) {
    let (repo, ids) = four();
    repo.git(&["switch", "-q", "-c", "other", &ids[0]]);
    repo.write("one.txt", b"one\n");
    let other = repo.commit("one, on other");
    repo.git(&["switch", "-q", "main"]);
    (repo, ids, other)
}

fn count(repo: &TestRepo, base: &str) -> usize {
    repo.git(&["rev-list", "--count", &format!("{base}..HEAD")])
        .parse()
        .unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn a_pick_that_becomes_empty_stays_so_the_count_holds() {
    let (repo, _, other) = holding_one();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Pick, Pick]);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    // `Result: 4 commits.`
    assert_eq!(count(&repo, &other), 4);
    assert_eq!(subjects(&repo, &other), ["four", "three", "two", "one"]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_squash_target_that_becomes_empty_keeps_the_joined_message() {
    let (repo, _, other) = holding_one();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // four: Pick, three: Pick, two: Squash into one (which becomes empty), one: Pick.
    let mut p = plan(&l, from, &[Pick, Pick, Squash, Pick]);
    p.lines[3].message = Some("one and two, typed\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    // `Result: 3 commits.`
    assert_eq!(count(&repo, &other), 3);
    assert_eq!(message(&repo, "HEAD~2"), b"one and two, typed\n");
    assert_eq!(
        repo.git(&["diff", "--name-only", "HEAD~3", "HEAD~2"]),
        "two.txt"
    );
    assert_eq!(message(&repo, "HEAD~3"), b"one, on other\n");
}

#[tokio::test(flavor = "current_thread")]
async fn leading_blank_lines_reach_git_on_a_reword_and_are_refused_where_git_drops_them() {
    let (repo, ids) = four();
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Reword, Pick]);
    p.lines[2].message = Some("\n \nLone reword\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(message(&repo, "HEAD~2"), b"\n \nLone reword\n");

    // A joined message, and a reword with a fixup after it: Git keeps no leading blank
    // line there, so the plan may not hold one.
    let l = list(&repo, from.clone());
    for actions in [[Pick, Squash, Pick, Pick], [Pick, Fixup, Reword, Pick]] {
        let mut p = plan(&l, from.clone(), &actions);
        p.lines[2].message = Some("\t\nJoined\n".into());
        let error = run(&writer, &p).await.unwrap_err();
        assert_eq!(error.message, "The rebase plan is not valid.");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_unchanged_joined_message_is_the_messages_own_bytes_joined() {
    let (repo, ids) = four();
    // A message with a CRLF line, trailing spaces and a blank line at the end, written as
    // an object, as `git commit` would clean the message up.
    repo.write("five.txt", b"five\n");
    raw_commit(&repo, "", b"five \xc3\xa9\r\nbody  \n\n");
    let from = RebaseFrom::Commit(ids[3].clone());
    let l = list(&repo, from.clone());
    assert!(l.commits.iter().all(|c| c.utf8));
    // five: Squash into four, three: Pick; no message sent: the dialog's field was not edited.
    let p = plan(&l, from, &[Squash, Pick, Pick]);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    assert_eq!(message(&repo, "HEAD~1"), b"three\n");
    assert_eq!(message(&repo, "HEAD"), b"four\n\nfive \xc3\xa9\r\nbody\n");
}

#[tokio::test(flavor = "current_thread")]
async fn a_leftover_folder_goes_when_no_rebase_needs_it() {
    let (repo, _) = four();
    let git = repo.path().join(".git");
    let staging = git.join("perseus-rebase");

    // The app was killed mid-run and the rebase has ended since: a fresh writer removes it.
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("abc"), b"typed words\n").unwrap();
    let (_writer, _) = repo.writer();
    assert!(!staging.exists());

    // Killed mid-run, the rebase still going: kept while it is in progress.
    std::fs::create_dir(&staging).unwrap();
    std::fs::create_dir(git.join("rebase-merge")).unwrap();
    let (_writer, _) = repo.writer();
    assert!(staging.exists());
    status_of(&repo);
    assert!(staging.exists(), "a rebase in progress may still need it");
    // The rebase ended (in a terminal, say): the first status read without it removes it.
    std::fs::remove_dir(git.join("rebase-merge")).unwrap();
    status_of(&repo);
    assert!(!staging.exists());
}

#[tokio::test(flavor = "current_thread")]
async fn another_branch_at_the_same_commit_is_a_change() {
    let (repo, ids) = four();
    let from = RebaseFrom::Commit(ids[2].clone());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Drop, Pick]);
    repo.git(&["switch", "-q", "-c", "twin"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap_err().message, CHANGED);
    assert_eq!(repo.state(), before);
}

#[tokio::test(flavor = "current_thread")]
async fn the_step_counts_the_dialog_lines_from_the_oldest() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // Oldest first: one Drop (1), two Pick (2, conflicts), three Pick (3), four Fixup into
    // three (4, conflicts). Each line counts once, a joined one too.
    let p = plan(&l, from, &[Fixup, Pick, Pick, Drop]);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    let step = status_of(&repo).rebase_step.unwrap();
    assert_eq!((step.number, step.total), (2, 4));
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    let step = status_of(&repo).rebase_step.unwrap();
    assert_eq!((step.number, step.total), (4, 4));
    assert!(!step.drops_joined);
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["three", "two"]);
}

#[tokio::test(flavor = "current_thread")]
async fn skipping_a_commit_others_are_joined_into_drops_them_too() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // Oldest first: one Pick, two Pick (conflicts) with three squashed into it, four Pick.
    let mut p = plan(&l, from, &[Pick, Squash, Pick, Pick]);
    p.lines[2].message = Some("two and three\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    let step = status_of(&repo).rebase_step.unwrap();
    assert_eq!((step.number, step.drops_joined), (2, true));
    // Without the person's agreement nothing runs: the core answers that it must ask.
    let todo = std::fs::read(repo.path().join(".git/rebase-merge/git-rebase-todo")).unwrap();
    let asked = writer.op_skip(false).await.unwrap_err();
    assert_eq!(asked.kind, ErrorKind::ConfirmDrop, "{asked:?}");
    assert_eq!(status_of(&repo).rebase_step.unwrap().number, 2);
    assert_eq!(
        std::fs::read(repo.path().join(".git/rebase-merge/git-rebase-todo")).unwrap(),
        todo
    );
    // Four stops too.
    assert_eq!(writer.op_skip(true).await.unwrap(), OpOutcome::Conflicts);
    let step = status_of(&repo).rebase_step.unwrap();
    assert_eq!((step.number, step.drops_joined), (4, false));
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "one"]);
    assert_eq!(
        message(&repo, "HEAD~1"),
        b"one\n",
        "nothing joined into one"
    );
    assert!(!files_at(&repo, "HEAD").contains(&"three.txt".to_string()));
}

#[tokio::test(flavor = "current_thread")]
async fn undo_after_a_stop_and_a_continue_and_after_an_abort() {
    let (repo, _, _) = conflicting();
    let before = repo.state();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from.clone(), &[Pick, Pick, Pick, Reword]);
    p.lines[3].message = Some("typed\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);

    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Pick, Drop]);
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    writer.op_abort().await.unwrap();
    assert_eq!(repo.state(), before);
    // Nothing to undo, said in words: "Cannot be undone: the rebase was aborted."
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(perseus_core::steps::CannotUndo::Aborted(OpKind::Rebase))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn continue_after_the_app_started_again() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Reword, Pick, Pick, Pick]);
    p.lines[0].message = Some("four, typed before the restart  \n# kept\n".into());
    {
        let (writer, _) = repo.writer();
        assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    }
    let (writer, _) = repo.writer();
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        message(&repo, "HEAD"),
        b"four, typed before the restart  \n# kept\n"
    );
    assert_eq!(message(&repo, "HEAD~2"), b"two\n");
    assert_eq!(subjects(&repo, &other).len(), 4);
    assert!(leftovers(&repo).is_empty());
}

/// A writer over the repository at `path`, with `repo`'s isolated environment.
fn writer_at(repo: &TestRepo, path: &std::path::Path) -> RepoWriter {
    let (runner, _) = repo.runner();
    RepoWriter::new(perseus_core::Repo::open_isolated(path).unwrap(), runner, 2)
}

#[tokio::test(flavor = "current_thread")]
async fn in_a_linked_worktree_and_a_path_with_quotes_spaces_and_a_dollar() {
    let (repo, ids) = four();
    let parent = repo.path().parent().unwrap();
    // A linked worktree: its Git folder is not the common one.
    let linked = parent.join("linked");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "side",
        linked.to_str().unwrap(),
        &ids[4],
    ]);
    // A clone at a path with a space, both quotes and a dollar.
    let odd = parent.join("a b'c\"d$e").join("repo");
    repo.git(&["clone", "-q", ".", odd.to_str().unwrap()]);
    let d = odd.to_str().unwrap();
    repo.git(&["-C", d, "config", "user.name", "Test"]);
    repo.git(&["-C", d, "config", "user.email", "test@example.com"]);
    for path in [&linked, &odd] {
        let core = perseus_core::Repo::open_isolated(path).unwrap();
        let from = RebaseFrom::Commit(ids[2].clone());
        let l = rebase_list(&core, &from).unwrap();
        let mut p = plan(&l, from, &[Pick, Fixup, Reword]);
        p.lines[2].message = Some("two, typed  \n\n# kept\n".into());
        let writer = writer_at(&repo, path);
        assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
        let d = path.to_str().unwrap();
        let raw = repo.git_bytes(&["-C", d, "cat-file", "commit", "HEAD~1"]);
        let at = raw.windows(2).position(|w| w == b"\n\n").unwrap();
        assert_eq!(&raw[at + 2..], b"two, typed  \n\n# kept\n");
        assert_eq!(repo.git(&["-C", d, "log", "-1", "--format=%s"]), "four");
        let git_dir = core.git_dir().to_path_buf();
        assert!(!git_dir.join("perseus-rebase").exists());
        assert!(!git_dir.join("rebase-merge").exists());
    }
}

// ----- messages not stored as UTF-8, and stops -----

/// Commits on HEAD a commit whose message is `message` (bytes as given) with `headers`
/// before it (such as `encoding ISO-8859-2\n`), holding the index as it is; returns its id.
fn raw_commit(repo: &TestRepo, headers: &str, message: &[u8]) -> String {
    repo.git(&["add", "-A"]);
    let tree = repo.git(&["write-tree"]);
    let parent = repo.git(&["rev-parse", "HEAD"]);
    let mut object = format!(
        "tree {tree}\nparent {parent}\nauthor T <t@t> 1000000000 +0000\ncommitter T <t@t> 1000000000 +0000\n{headers}\n"
    )
    .into_bytes();
    object.extend_from_slice(message);
    std::fs::write(repo.path().join(".git/raw-commit"), object).unwrap();
    let id = repo.git(&["hash-object", "-t", "commit", "-w", ".git/raw-commit"]);
    repo.git(&["update-ref", "HEAD", &id]);
    repo.git(&["reset", "-q", "--hard"]);
    id
}

const NOT_UTF8: &str = "This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.";

#[tokio::test(flavor = "current_thread")]
async fn a_message_not_stored_as_utf8_is_picked_moved_dropped_or_fixed_up_only() {
    let (repo, ids) = four();
    repo.write("five.txt", b"five\n");
    raw_commit(&repo, "", b"five \xe9t\xe9\n");
    repo.write("six.txt", b"six\n");
    raw_commit(&repo, "encoding ISO-8859-2\n", b"six \xb1\n");
    let from = RebaseFrom::Commit(ids[3].clone());
    let l = list(&repo, from.clone());
    // six, five, four, three: newest first.
    assert_eq!(
        l.commits.iter().map(|c| c.utf8).collect::<Vec<_>>(),
        [false, false, true, true]
    );
    let (writer, _) = repo.writer();
    let refused = async |p: &RebasePlan| run(&writer, p).await.unwrap_err().message;
    for (actions, at) in [
        ([Reword, Pick, Pick, Pick], 0),
        ([Pick, Reword, Pick, Pick], 1),
        ([Squash, Pick, Pick, Pick], 0),
        ([Pick, Squash, Pick, Pick], 1),
        ([Squash, Pick, Pick, Pick], 5),
    ] {
        let mut p = plan(&l, from.clone(), &actions);
        if at < 4 && actions[at] == Reword {
            p.lines[at].message = Some("typed\n".into());
        }
        if at == 5 {
            // six squashed into five: nothing can be squashed into it.
            p.lines[1].message = Some("joined\n".into());
        }
        assert_eq!(refused(&p).await, NOT_UTF8, "{actions:?}");
    }
    // Squashed into four, with an edited joined message: six's bytes are not part of it.
    let mut p = plan(&l, from.clone(), &[Pick, Squash, Pick, Pick]);
    p.lines[1] = RebaseLine {
        id: l.commits[1].id.clone(),
        action: Pick,
        message: None,
    };
    p.lines[0] = RebaseLine {
        id: l.commits[0].id.clone(),
        action: Squash,
        message: None,
    };
    p.lines[2].message = None;
    assert_eq!(refused(&p).await, NOT_UTF8);
    // Moved, fixed up and dropped: allowed.
    let p = plan(&l, from.clone(), &[Fixup, Pick, Drop, Pick]);
    let mut p = p;
    p.lines.swap(1, 3);
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    // five (moved below three) and three; six's changes are in five, its message is gone.
    assert_eq!(subjects(&repo, &ids[2]).len(), 2);
    assert!(files_at(&repo, "HEAD").contains(&"six.txt".to_string()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_continued_pick_of_a_message_not_stored_as_utf8_is_saved_as_git_saves_it() {
    for (headers, raw, saved) in [
        ("", &b"two \xe9t\xe9\n"[..], "two \u{e9}t\u{e9}\n"),
        ("encoding ISO-8859-2\n", &b"two \xb1\n"[..], "two \u{105}\n"),
    ] {
        let (repo, ids) = four();
        // A fifth commit that changes two.txt, with that message.
        repo.write("two.txt", b"two again\n");
        raw_commit(&repo, headers, raw);
        repo.git(&["switch", "-q", "-c", "other", &ids[0]]);
        repo.write("two.txt", b"other two\n");
        let other = repo.commit("other");
        repo.git(&["switch", "-q", "main"]);
        let from = RebaseFrom::Onto("refs/heads/other".into());
        let l = list(&repo, from.clone());
        let mut p = plan(&l, from, &[Pick, Pick, Pick, Pick, Reword]);
        p.lines[4].message = Some("one, typed\n".into());
        let (writer, oplog) = repo.writer();
        assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
        repo.write("two.txt", b"two resolved\n");
        writer.conflict_mark_resolved("two.txt").await.unwrap();
        assert_eq!(
            writer.op_continue(false).await.unwrap(),
            OpOutcome::Conflicts
        );
        repo.write("two.txt", b"two resolved again\n");
        writer.conflict_mark_resolved("two.txt").await.unwrap();
        assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
        assert_eq!(message(&repo, "HEAD"), saved.as_bytes(), "{headers:?}");
        assert_eq!(subjects(&repo, &other).len(), 5);
        for entry in oplog.list() {
            assert!(!entry.output.contains("one, typed"), "{}", entry.output);
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_stop_names_no_subject_on_stderr() {
    let (repo, ids) = four();
    repo.write("two.txt", b"two again\n");
    repo.commit("Distinct subject words");
    repo.git(&["switch", "-q", "-c", "other", &ids[0]]);
    repo.write("two.txt", b"other two\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Pick, Pick, Pick]);
    let (writer, oplog) = repo.writer();
    // `two` stops (both add two.txt); resolved, `Distinct subject words` stops too.
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    let mut stops = 0;
    for entry in oplog.list() {
        for line in entry.output.lines() {
            if let Some(at) = line.find("could not apply ") {
                stops += 1;
                assert!(line[at..].ends_with("... (message not shown)"), "{line}");
            }
        }
        assert!(
            !entry.output.contains("Distinct subject"),
            "{}",
            entry.output
        );
    }
    assert!(stops >= 2, "both stops are logged");
    writer.op_abort().await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_stop_resolved_to_no_change_drops_the_commits_squashed_into_it_on_continue() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // Oldest first: one Pick, two Pick (conflicts) with three squashed into it, four Pick.
    let mut p = plan(&l, from, &[Pick, Squash, Pick, Pick]);
    p.lines[2].message = Some("two and three\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    // Resolved to what HEAD has: nothing is left of two.
    repo.write("two.txt", b"other two\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    let status = status_of(&repo);
    assert!(status.staged.is_empty() && status.conflicted.is_empty());
    assert!(status.rebase_step.unwrap().drops_joined);
    let asked = writer.op_continue(false).await.unwrap_err();
    assert_eq!(asked.kind, ErrorKind::ConfirmDrop, "{asked:?}");
    assert_eq!(status_of(&repo).rebase_step.unwrap().number, 2);
    assert_eq!(
        writer.op_continue(true).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "one"]);
    assert_eq!(
        message(&repo, "HEAD~1"),
        b"one\n",
        "nothing joined into one"
    );
    assert!(!files_at(&repo, "HEAD").contains(&"three.txt".to_string()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_step_git_cannot_apply_is_told_in_the_apps_words_with_no_subject() {
    let (repo, ids) = four();
    repo.write("five.txt", b"five\n");
    repo.commit("Distinct subject words");
    repo.git(&["switch", "-q", "-c", "other", &ids[0]]);
    repo.write("two.txt", b"other two\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Pick, Pick, Pick]);
    let (writer, oplog) = repo.writer();
    // `two` stops on a conflict. While it is stopped an untracked `five.txt` appears, so
    // the commit that adds it cannot be applied on Continue: a stop with no conflict.
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    repo.write("five.txt", b"in the way\n");
    let error = writer.op_continue(false).await.unwrap_err();
    // The sentence names the causes and where to see which one it was.
    assert_eq!(
        error.message,
        "Git stopped the rebase: unstaged changes, an untracked file in the way, a hook or \
         signing can stop it. Run git status in the terminal panel to see why. The rebase is \
         still in progress: continue or abort it."
    );
    // Git's words stay in the detail, with no subject: the todo line Git repeats is the
    // app's, which carries none.
    let detail = error.detail.unwrap_or_default();
    assert!(detail.contains("untracked working tree files"), "{detail}");
    assert!(!detail.contains("Distinct subject"), "{detail}");
    // `two`'s conflict stop is logged with `could not apply` cut after the id.
    let mut seen = false;
    for entry in oplog.list() {
        seen |= entry.output.contains("could not apply");
        assert!(
            !entry.output.contains("Distinct subject"),
            "{}",
            entry.output
        );
        assert!(!entry.output.contains("... two"), "{}", entry.output);
    }
    assert!(seen, "the stop is logged");
    std::fs::remove_file(repo.path().join("five.txt")).unwrap();
    writer.op_abort().await.unwrap();
}

// ----- more on messages and on Continue -----

#[tokio::test(flavor = "current_thread")]
async fn a_utf8_commit_squashed_into_a_message_not_stored_as_utf8_is_refused_by_the_core() {
    let (repo, ids) = four();
    repo.write("five.txt", b"five\n");
    raw_commit(&repo, "", b"five \xe9t\xe9\n");
    repo.write("six.txt", b"six\n");
    repo.commit("six");
    let from = RebaseFrom::Commit(ids[3].clone());
    let l = list(&repo, from.clone());
    // six (UTF-8) squashed into five; five itself is a plain Pick.
    let mut p = plan(&l, from, &[Squash, Pick, Pick, Pick]);
    p.lines[1].message = None;
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap_err().message, NOT_UTF8);
}

#[tokio::test(flavor = "current_thread")]
async fn a_fixup_stop_on_a_target_git_kept_is_continued_with_the_message_git_saves() {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.commit("base");
    repo.write("t.txt", b"t\n");
    let t = raw_commit(&repo, "encoding ISO-8859-2\n", b"t \xb1\n");
    repo.write("t.txt", b"t\nx\n");
    repo.commit("x");
    repo.write("t.txt", b"t\nx\nf\n");
    repo.commit("f");
    let from = RebaseFrom::Commit(t);
    let l = list(&repo, from.clone());
    // Newest first: f, x, t. f becomes a Fixup moved onto t: x, f, t.
    let mut p = plan(&l, from, &[Fixup, Pick, Pick]);
    p.lines.swap(0, 1);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("t.txt", b"t\nf\n");
    writer.conflict_mark_resolved("t.txt").await.unwrap();
    let mut outcome = writer.op_continue(false).await.unwrap();
    if outcome == OpOutcome::Conflicts {
        repo.write("t.txt", b"t\nf\nx\n");
        writer.conflict_mark_resolved("t.txt").await.unwrap();
        outcome = writer.op_continue(false).await.unwrap();
    }
    assert_eq!(outcome, OpOutcome::Done);
    // As a plain pick of t gives: its message converted to UTF-8, no `encoding` header.
    assert_eq!(message(&repo, "HEAD~1"), "t \u{105}\n".as_bytes());
    let object = repo.git(&["cat-file", "commit", "HEAD~1"]);
    assert!(!object.contains("encoding"), "{object}");
    assert_eq!(subjects(&repo, "HEAD~2"), ["x", "t ą"]);
}

#[tokio::test(flavor = "current_thread")]
async fn continue_with_unstaged_changes_says_to_stage_or_discard_them() {
    let (repo, _, _) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Pick, Pick]);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    repo.write("base.txt", b"changed, not staged\n");
    let todo = std::fs::read(repo.path().join(".git/rebase-merge/git-rebase-todo")).unwrap();
    let error = writer.op_continue(false).await.unwrap_err();
    assert_eq!(error.message, UNSTAGED);
    assert_eq!(
        std::fs::read(repo.path().join(".git/rebase-merge/git-rebase-todo")).unwrap(),
        todo
    );
    assert_eq!(status_of(&repo).rebase_step.unwrap().number, 2);
    repo.git(&["checkout", "--", "base.txt"]);
    writer.op_abort().await.unwrap();
}

// ----- stops that name no subject -----

/// Every run of 4 characters of `secret` that `text` holds.
fn runs_of(secret: &str, text: &str) -> Vec<String> {
    let chars: Vec<char> = secret.chars().collect();
    chars
        .windows(4)
        .map(|w| w.iter().collect::<String>())
        .filter(|run| text.contains(run.as_str()))
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn modify_delete_and_rename_delete_stops_name_no_subject() {
    // Words of the subjects no line of Git's own holds, and the subjects shaped exactly
    // like the lines the filter lets through.
    const SECRETS: [&str; 4] = ["Secret subject", "Quizzy jukebox", "zqjvx", "qzwkv"];
    let repo = TestRepo::new();
    let text = "a line of text long enough to be found as a rename\n".repeat(8);
    repo.write("f.txt", b"f\n");
    repo.write("g.txt", text.as_bytes());
    repo.write("k.txt", b"k\n");
    repo.write("c.txt", b"c\n");
    let base = repo.commit("base");
    // The new base deletes f, g and k and changes c.
    repo.git(&["switch", "-q", "-c", "other", &base]);
    repo.git(&["rm", "-q", "f.txt", "g.txt", "k.txt"]);
    repo.write("c.txt", b"other c\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    // Oldest first: modify/delete, rename/delete, modify/delete, content.
    repo.write("f.txt", b"f changed\n");
    repo.commit("Secret subject");
    repo.git(&["mv", "g.txt", "h.txt"]);
    repo.commit("Quizzy jukebox");
    repo.write("k.txt", b"k changed\n");
    repo.commit("Auto-merging zqjvx");
    repo.write("c.txt", b"main c\n");
    repo.commit("CONFLICT (content): Merge conflict in qzwkv");

    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    let p = plan(&l, from, &[Pick, Pick, Pick, Pick]);
    let (writer, oplog) = repo.writer();
    let shown = |text: &str| {
        for secret in SECRETS {
            assert_eq!(runs_of(secret, text), Vec::<String>::new(), "{text}");
        }
        assert!(!text.contains("Auto-merging zq"), "{text}");
        assert!(!text.contains("Merge conflict in qz"), "{text}");
    };
    // Each stop is a conflict: nothing is shown but the banner. Continue before it is
    // resolved is refused; its error is checked too.
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    for keep in ["f.txt", "h.txt", "k.txt", "c.txt"] {
        let refused = writer.op_continue(false).await.unwrap_err();
        shown(&refused.message);
        shown(refused.detail.as_deref().unwrap_or_default());
        repo.write(keep, b"resolved\n");
        writer.conflict_mark_resolved(keep).await.unwrap();
        let outcome = writer.op_continue(false).await;
        if keep == "c.txt" {
            assert_eq!(outcome.unwrap(), OpOutcome::Done);
        } else {
            assert_eq!(outcome.unwrap(), OpOutcome::Conflicts, "{keep}");
        }
    }
    let mut kinds = String::new();
    for entry in oplog.list() {
        shown(&entry.output);
        kinds.push_str(&entry.output);
    }
    // The stops were the kinds this test is about, each said without its subject.
    assert!(kinds.contains("CONFLICT (modify/delete)"), "{kinds}");
    assert!(kinds.contains("CONFLICT (rename/delete)"), "{kinds}");
    assert!(
        kinds.contains("CONFLICT (content): Merge conflict in c.txt"),
        "{kinds}"
    );
    // The run that finished says so in the app's words.
    let last = oplog
        .list()
        .into_iter()
        .rfind(|e| e.command == "git rebase --continue")
        .unwrap()
        .output;
    assert!(last.ends_with("Git finished the rebase.\n"), "{last}");
}

// ----- hooks, a commit made by hand at a stop, unstaged changes -----

/// A `commit-msg` hook that refuses every message until `.git/accept` exists.
fn refusing_hook(repo: &TestRepo) {
    crate::common::write_executable(
        &repo.path().join(".git/hooks/commit-msg"),
        "#!/bin/sh\ntest -e \"$(git rev-parse --git-dir)/accept\" || { echo refused >&2; exit 1; }\n",
    );
}

fn todo_of(repo: &TestRepo) -> Vec<u8> {
    std::fs::read(repo.path().join(".git/rebase-merge/git-rebase-todo")).unwrap()
}

#[tokio::test(flavor = "current_thread")]
async fn a_commit_made_by_hand_at_a_stop_keeps_the_commits_squashed_into_it() {
    let (repo, _, other) = conflicting();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(&repo, from.clone());
    // Oldest first: one Pick, two Pick (conflicts) with three fixed up into it, four Pick.
    let p = plan(&l, from, &[Pick, Fixup, Pick, Pick]);
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
    assert!(!status_of(&repo).rebase_step.unwrap().head_moved);
    // The commit box at the stop: the stopped commit is made by hand.
    writer.commit("by hand\n", false).await.unwrap();
    let status = status_of(&repo);
    assert!(status.staged.is_empty());
    assert!(!status.rebase_step.unwrap().drops_joined);
    assert!(status.rebase_step.unwrap().head_moved);
    // Nothing is asked; an agreement sent anyway changes nothing.
    assert_eq!(
        writer.op_continue(true).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "by hand", "one"]);
    assert!(files_at(&repo, "HEAD~1").contains(&"three.txt".to_string()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_hook_refusing_a_reword_keeps_the_typed_message_for_the_next_continue() {
    let (repo, _) = four();
    refusing_hook(&repo);
    let base = repo.git(&["rev-parse", "HEAD~4"]);
    let from = RebaseFrom::Commit(repo.git(&["rev-parse", "HEAD~3"]));
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick, Reword, Pick]);
    let typed = b"typed words  \r\n\n\tbody\n";
    p.lines[2].message = Some(String::from_utf8(typed.to_vec()).unwrap());
    let (writer, _) = repo.writer();
    let stop = run(&writer, &p).await.unwrap_err();
    assert_eq!(stop.message, MESSAGE_REFUSED);
    let step = status_of(&repo).rebase_step.unwrap();
    assert!(step.message_refused && !step.drops_joined, "{step:?}");
    // Still refused: nothing is asked or dropped, the message is kept.
    let again = writer.op_continue(false).await.unwrap_err();
    assert_eq!(again.message, MESSAGE_REFUSED);
    assert!(status_of(&repo).rebase_step.unwrap().message_refused);
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        subjects(&repo, &base),
        ["four", "three", "typed words", "one"]
    );
    assert_eq!(message(&repo, "HEAD~2"), typed);
}

#[tokio::test(flavor = "current_thread")]
async fn a_hook_refusing_a_squash_target_drops_nothing_and_keeps_the_message() {
    let (repo, _) = four();
    refusing_hook(&repo);
    let base = repo.git(&["rev-parse", "HEAD~4"]);
    let from = RebaseFrom::Commit(repo.git(&["rev-parse", "HEAD~3"]));
    let l = list(&repo, from.clone());
    // Oldest first: one Pick, two Pick with three squashed into it, four Pick.
    let mut p = plan(&l, from, &[Pick, Squash, Pick, Pick]);
    p.lines[2].message = Some("two and three\n".into());
    let (writer, _) = repo.writer();
    let stop = run(&writer, &p).await.unwrap_err();
    assert_eq!(stop.message, MESSAGE_REFUSED);
    let status = status_of(&repo);
    assert!(status.staged.is_empty() && status.conflicted.is_empty());
    let step = status.rebase_step.unwrap();
    assert!(step.message_refused && !step.drops_joined, "{step:?}");
    let todo = todo_of(&repo);
    let again = writer.op_continue(false).await.unwrap_err();
    assert_eq!(again.message, MESSAGE_REFUSED);
    assert_eq!(todo_of(&repo), todo, "nothing dropped");
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &base), ["four", "two and three", "one"]);
    assert_eq!(message(&repo, "HEAD~1"), b"two and three\n");
    assert!(files_at(&repo, "HEAD~1").contains(&"three.txt".to_string()));
}

#[tokio::test(flavor = "current_thread")]
async fn a_plain_rebase_git_refuses_for_unstaged_changes_says_to_stage_or_discard_them() {
    let (repo, _, _) = conflicting();
    assert!(!repo.try_git(&["rebase", "other"]));
    repo.write("two.txt", b"two resolved\n");
    repo.git(&["add", "two.txt"]);
    repo.write("base.txt", b"changed, not staged\n");
    let (writer, _) = repo.writer();
    let error = writer.op_continue(false).await.unwrap_err();
    assert_eq!(error.message, UNSTAGED);
    assert_eq!(status_of(&repo).in_progress, Some(OpKind::Rebase));
    repo.git(&["checkout", "--", "base.txt"]);
    writer.op_abort().await.unwrap();
}

// ----- the stop as recorded when it happened -----

/// A `commit-msg` hook that lets through a message holding `OK`, and every message once
/// `.git/accept` exists.
fn picky_hook(repo: &TestRepo) {
    crate::common::write_executable(
        &repo.path().join(".git/hooks/commit-msg"),
        "#!/bin/sh\ngrep -q OK \"$1\" && exit 0\ntest -e \"$(git rev-parse --git-dir)/accept\" || { echo refused >&2; exit 1; }\n",
    );
}

/// Whether any commit from `base` to HEAD has `file`, and which.
fn commits_with(repo: &TestRepo, base: &str, file: &str) -> Vec<String> {
    repo.git(&["log", "--format=%s", &format!("{base}..HEAD"), "--", file])
        .lines()
        .map(str::to_string)
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn s1_a_hook_refusing_a_reword_git_did_not_fast_forward_keeps_the_message() {
    let (repo, _) = four();
    picky_hook(&repo);
    let base = repo.git(&["rev-parse", "HEAD~4"]);
    let from = RebaseFrom::Commit(repo.git(&["rev-parse", "HEAD~3"]));
    let l = list(&repo, from.clone());
    // Oldest first: one Reword (let through), two Reword (refused; Git made a new commit
    // for it, on the new `one`, before the amend), three and four Pick.
    let mut p = plan(&l, from, &[Pick, Pick, Reword, Reword]);
    p.lines[3].message = Some("one OK\n".into());
    p.lines[2].message = Some("two typed\n".into());
    let (writer, _) = repo.writer();
    let stop = run(&writer, &p).await.unwrap_err();
    assert!(
        !repo.path().join(".git/rebase-merge/amend").exists(),
        "Git wrote no amend file"
    );
    assert_eq!(stop.message, MESSAGE_REFUSED);
    let step = status_of(&repo).rebase_step.unwrap();
    assert!(step.message_refused && !step.drops_joined, "{step:?}");
    let again = writer.op_continue(false).await.unwrap_err();
    assert_eq!(again.message, MESSAGE_REFUSED);
    assert!(status_of(&repo).rebase_step.unwrap().message_refused);
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        subjects(&repo, &base),
        ["four", "three", "two typed", "one OK"]
    );
    assert_eq!(message(&repo, "HEAD~2"), b"two typed\n");
}

/// `conflicting()` with one Pick, two Pick (conflicts) with three squashed into it, four
/// Pick: stopped at two, `two.txt` resolved and staged.
async fn stopped_at_a_squash_target(repo: &TestRepo, writer: &RepoWriter) {
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Squash, Pick, Pick]);
    p.lines[2].message = Some("two and three\n".into());
    assert_eq!(run(writer, &p).await.unwrap(), OpOutcome::Conflicts);
    repo.write("two.txt", b"two resolved\n");
    writer.conflict_mark_resolved("two.txt").await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn s2_a_stash_at_a_conflict_stop_still_asks_and_drops_the_squashed_commits() {
    let (repo, _, other) = conflicting();
    let (writer, _) = repo.writer();
    stopped_at_a_squash_target(&repo, &writer).await;
    writer.stash_save(None).await.unwrap();
    assert!(
        !repo.path().join(".git/MERGE_MSG").exists(),
        "the stash removed MERGE_MSG"
    );
    assert!(status_of(&repo).rebase_step.unwrap().drops_joined);
    let asked = writer.op_continue(false).await.unwrap_err();
    assert_eq!(asked.kind, ErrorKind::ConfirmDrop, "{asked:?}");
    assert_eq!(
        writer.op_continue(true).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "one"]);
    assert_eq!(
        commits_with(&repo, &other, "three.txt"),
        Vec::<String>::new()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn s2_a_hard_reset_at_a_conflict_stop_still_asks_and_skip_drops_the_squashed_commits() {
    let (repo, _, other) = conflicting();
    let (writer, _) = repo.writer();
    stopped_at_a_squash_target(&repo, &writer).await;
    let head = repo.git(&["rev-parse", "HEAD"]);
    writer.reset(&head, ResetMode::Hard).await.unwrap();
    assert!(
        !repo.path().join(".git/MERGE_MSG").exists(),
        "the reset removed MERGE_MSG"
    );
    let asked = writer.op_skip(false).await.unwrap_err();
    assert_eq!(asked.kind, ErrorKind::ConfirmDrop, "{asked:?}");
    assert_eq!(writer.op_skip(true).await.unwrap(), OpOutcome::Conflicts);
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "one"]);
    assert_eq!(
        commits_with(&repo, &other, "three.txt"),
        Vec::<String>::new()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_run_killed_before_its_stop_was_recorded_drops_nothing_and_amends_nothing() {
    let (repo, _, other) = conflicting();
    let (writer, _) = repo.writer();
    stopped_at_a_squash_target(&repo, &writer).await;
    // As a kill during the run leaves it: the app's folder where the run put it, nothing
    // recorded of the stop.
    let git = repo.path().join(".git");
    std::fs::rename(git.join("rebase-merge/perseus"), git.join("perseus-rebase")).unwrap();
    for entry in std::fs::read_dir(git.join("perseus-rebase")).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|n| n.len() < 40) {
            std::fs::remove_file(path).unwrap();
        }
    }
    let (writer, _) = repo.writer();
    // Nothing staged now would make Git make no commit for two; nothing is asked or dropped.
    repo.git(&["reset", "-q", "--", "two.txt"]);
    repo.git(&["checkout", "-q", "--", "two.txt"]);
    let status = status_of(&repo);
    assert!(!status.rebase_step.unwrap().drops_joined);
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert!(git.join("rebase-merge/perseus").is_dir(), "tidied first");
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    // Git's own doing with nothing dropped: three folded into the commit before.
    assert_eq!(commits_with(&repo, &other, "three.txt"), ["one"]);
}

#[tokio::test(flavor = "current_thread")]
async fn git_refusing_over_unstaged_changes_with_a_drop_pending_puts_the_todo_back() {
    let (repo, _, _) = conflicting();
    let (writer, _) = repo.writer();
    stopped_at_a_squash_target(&repo, &writer).await;
    // Resolved to the base's text: nothing staged, a drop pending; and an unstaged change.
    repo.write("two.txt", b"other two\n");
    repo.git(&["add", "two.txt"]);
    repo.write("base.txt", b"changed, not staged\n");
    let todo = todo_of(&repo);
    // Git would refuse: that is said first, not the drop question.
    let first = writer.op_continue(false).await.unwrap_err();
    assert_eq!(first.message, UNSTAGED, "{first:?}");
    assert_eq!(todo_of(&repo), todo);
    let error = writer.op_continue(true).await.unwrap_err();
    assert_eq!(error.message, UNSTAGED);
    assert_eq!(todo_of(&repo), todo, "the dropped lines are put back");
    assert!(String::from_utf8_lossy(&todo).contains("fixup"));
    repo.git(&["checkout", "--", "base.txt"]);
    writer.op_abort().await.unwrap();
}

/// `four()` stopped where the hook refused `two`'s typed message, Git not fast-forwarding it.
async fn refused_not_fast_forwarded(repo: &TestRepo, writer: &RepoWriter) {
    picky_hook(repo);
    let from = RebaseFrom::Commit(repo.git(&["rev-parse", "HEAD~3"]));
    let l = list(repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick, Reword, Reword]);
    p.lines[3].message = Some("one OK\n".into());
    p.lines[2].message = Some("two typed\n".into());
    assert_eq!(run(writer, &p).await.unwrap_err().message, MESSAGE_REFUSED);
}

#[tokio::test(flavor = "current_thread")]
async fn a_record_of_another_stop_amends_nothing() {
    let (repo, _) = four();
    let (writer, _) = repo.writer();
    refused_not_fast_forwarded(&repo, &writer).await;
    let record = repo.path().join(".git/rebase-merge/perseus/stop");
    let text = std::fs::read_to_string(&record).unwrap();
    let words: Vec<&str> = text.split_whitespace().collect();
    assert_eq!(words[0], "refused");
    std::fs::write(
        &record,
        format!("refused {} {}\n", "a".repeat(40), words[2]),
    )
    .unwrap();
    assert!(!status_of(&repo).rebase_step.unwrap().message_refused);
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    // Git's own Continue: the commit keeps its old message.
    assert_eq!(message(&repo, "HEAD~2"), b"two\n");
}

#[tokio::test(flavor = "current_thread")]
async fn an_amend_failing_for_another_reason_is_told_as_that() {
    let (repo, _) = four();
    let (writer, _) = repo.writer();
    refused_not_fast_forwarded(&repo, &writer).await;
    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, "").unwrap();
    let error = writer.op_continue(false).await.unwrap_err();
    assert_ne!(error.message, MESSAGE_REFUSED, "{error:?}");
    std::fs::remove_file(lock).unwrap();
    assert!(status_of(&repo).rebase_step.unwrap().message_refused);
    writer.op_abort().await.unwrap();
}

/// A signing failure (Git exits 128) on Continue's amend of the typed message is told
/// in the app's sentence, Git's words only in the detail.
#[tokio::test(flavor = "current_thread")]
async fn a_signing_failure_on_the_amend_is_told_in_the_apps_sentence() {
    let (repo, _) = four();
    let (writer, _) = repo.writer();
    refused_not_fast_forwarded(&repo, &writer).await;
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    let gpg = repo.path().join(".git/no-gpg");
    crate::common::write_executable(
        &gpg,
        "#!/bin/sh
echo 'no key here' >&2
exit 2
",
    );
    repo.git(&["config", "commit.gpgSign", "true"]);
    repo.git(&["config", "gpg.program", gpg.to_str().unwrap()]);
    let error = writer.op_continue(false).await.unwrap_err();
    assert_eq!(error.message, AMEND_FAILED, "{error:?}");
    assert!(error.detail.unwrap_or_default().contains("gpg"));
    assert!(status_of(&repo).rebase_step.unwrap().message_refused);
    repo.git(&["config", "--unset", "commit.gpgSign"]);
    writer.op_abort().await.unwrap();
}

// ----- a stop with no conflicted file where Git made no commit -----

/// `conflicting()` with rerere on, auto-staging, and `two.txt`'s resolution recorded by a
/// first run of the Squash plan, then aborted; the second run stops at `two` with the
/// recorded resolution staged and nothing conflicted.
async fn stopped_where_rerere_resolved(
    repo: &TestRepo,
    writer: &RepoWriter,
) -> Result<OpOutcome, perseus_core::CoreError> {
    repo.git(&["config", "rerere.enabled", "true"]);
    repo.git(&["config", "rerere.autoUpdate", "true"]);
    stopped_at_a_squash_target(repo, writer).await;
    repo.git(&["rerere"]);
    writer.op_abort().await.unwrap();
    let from = RebaseFrom::Onto("refs/heads/other".into());
    let l = list(repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Squash, Pick, Pick]);
    p.lines[2].message = Some("two and three\n".into());
    run(writer, &p).await
}

#[tokio::test(flavor = "current_thread")]
async fn s3_a_stop_rerere_resolved_asks_before_skip_drops_the_squashed_commits() {
    let (repo, _, other) = conflicting();
    let (writer, _) = repo.writer();
    let outcome = stopped_where_rerere_resolved(&repo, &writer).await;
    let git = repo.path().join(".git");
    // Git left the pending commit's message: it made no commit.
    assert!(outcome.is_err(), "{outcome:?}");
    assert!(git.join("MERGE_MSG").exists());
    let record = std::fs::read_to_string(git.join("rebase-merge/perseus/stop")).unwrap();
    assert!(record.starts_with("conflict "), "{record}");
    let status = status_of(&repo);
    assert!(status.conflicted.is_empty(), "{status:?}");
    assert_eq!(
        status.staged.len(),
        1,
        "rerere staged the resolution: {status:?}"
    );
    assert_eq!(status.in_progress, Some(OpKind::Rebase));
    assert!(status.rebase_step.unwrap().drops_joined);
    let asked = writer.op_skip(false).await;
    assert_eq!(
        asked.as_ref().map_err(|e| e.kind),
        Err(ErrorKind::ConfirmDrop),
        "{asked:?}"
    );
    assert_eq!(writer.op_skip(true).await.unwrap(), OpOutcome::Conflicts);
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "one"]);
    assert_eq!(
        commits_with(&repo, &other, "three.txt"),
        Vec::<String>::new()
    );
}

#[tokio::test(flavor = "current_thread")]
async fn s3_continue_with_rerere_s_resolution_staged_makes_the_commit_and_drops_nothing() {
    let (repo, _, other) = conflicting();
    let (writer, _) = repo.writer();
    let _ = stopped_where_rerere_resolved(&repo, &writer).await;
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(subjects(&repo, &other), ["four", "two and three", "one"]);
    assert_eq!(commits_with(&repo, &other, "three.txt"), ["two and three"]);
}

#[tokio::test(flavor = "current_thread")]
async fn b8_continue_at_a_refused_message_with_a_staged_change_is_refused() {
    let (repo, _) = four();
    let (writer, _) = repo.writer();
    refused_not_fast_forwarded(&repo, &writer).await;
    let head = repo.git(&["rev-parse", "HEAD"]);
    let before = repo.git(&["rev-parse", "HEAD^{tree}"]);
    let base = repo.git(&["rev-parse", "HEAD~2"]);
    repo.write("extra.txt", b"staged at the stop\n");
    repo.git(&["add", "extra.txt"]);
    std::fs::write(repo.path().join(".git/accept"), "").unwrap();
    // A second commit carrying the typed message would differ from the dialog: nothing runs.
    let error = writer.op_continue(false).await.unwrap_err();
    assert_eq!(error.message, STAGED_AT_REFUSED_MESSAGE);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(status_of(&repo).staged.len(), 1);
    assert!(status_of(&repo).rebase_step.unwrap().message_refused);
    // Stashed, the message alone is committed again, and the amended commit keeps its tree.
    writer.stash_save(None).await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    let amended = repo.git(&["rev-list", "--reverse", &format!("{base}..HEAD")]);
    let amended = amended.lines().nth(1).unwrap().to_string();
    assert_eq!(message(&repo, &amended), b"two typed\n");
    assert_eq!(
        repo.git(&["rev-parse", &format!("{amended}^{{tree}}")]),
        before
    );
    assert_eq!(
        commits_with(&repo, &base, "extra.txt"),
        Vec::<String>::new()
    );
}

// ----- a stop after a same-message commit, a killed start's folder, a message's encoding -----

/// `conflicting()`, except that `one` and `two` share their message (`wip`) and their
/// author, date included.
fn wip_conflicting() -> (TestRepo, String) {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    let base = repo.commit("base");
    for name in ["one", "two"] {
        repo.write(&format!("{name}.txt"), format!("{name}\n").as_bytes());
        repo.git(&["add", "-A"]);
        repo.commit_at("wip", 1_700_000_000);
    }
    for name in ["three", "four"] {
        repo.write(&format!("{name}.txt"), format!("{name}\n").as_bytes());
        repo.commit(name);
    }
    repo.git(&["switch", "-q", "-c", "other", &base]);
    repo.write("two.txt", b"other two\n");
    repo.write("four.txt", b"other four\n");
    let other = repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    (repo, other)
}

#[tokio::test(flavor = "current_thread")]
async fn b7_an_unmade_stop_after_a_commit_with_the_same_message_and_author_is_a_conflict() {
    let (repo, other) = wip_conflicting();
    let (writer, _) = repo.writer();
    let _ = stopped_where_rerere_resolved(&repo, &writer).await;
    let record =
        std::fs::read_to_string(repo.path().join(".git/rebase-merge/perseus/stop")).unwrap();
    assert!(record.starts_with("conflict "), "{record}");
    assert!(!status_of(&repo).rebase_step.unwrap().message_refused);
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("four.txt", b"four resolved\n");
    writer.conflict_mark_resolved("four.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    // The commit before keeps its own message.
    assert_eq!(subjects(&repo, &other), ["four", "two and three", "wip"]);
}

#[tokio::test(flavor = "current_thread")]
async fn b81_a_killed_start_s_folder_is_not_taken_into_a_rebase_begun_in_a_terminal() {
    let (repo, _, _) = conflicting();
    // A start killed before Git began: the app's folder for commits of another branch.
    let git = repo.path().join(".git");
    let staging = git.join("perseus-rebase");
    std::fs::create_dir(&staging).unwrap();
    let other_id = "a".repeat(40);
    std::fs::write(staging.join("todo"), format!("reword {other_id}\n")).unwrap();
    std::fs::write(staging.join(&other_id), b"typed for another branch\n").unwrap();
    // A plain rebase begun in a terminal stops at `two`.
    assert!(!repo.try_git(&["rebase", "other"]));
    repo.write("two.txt", b"two resolved\n");
    repo.git(&["add", "two.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert!(leftovers(&repo).is_empty(), "{:?}", leftovers(&repo));
    writer.op_abort().await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn b86_a_typed_message_is_labelled_utf8_whatever_the_repository_says() {
    let (repo, ids) = four();
    repo.git(&["config", "i18n.commitEncoding", "ISO-8859-1"]);
    let from = RebaseFrom::Commit(ids[1].clone());
    let l = list(&repo, from.clone());
    let mut p = plan(&l, from, &[Pick, Pick, Reword, Pick]);
    p.lines[2].message = Some("deux \u{e9}t\u{e9}\n".into());
    let (writer, _) = repo.writer();
    assert_eq!(run(&writer, &p).await.unwrap(), OpOutcome::Done);
    let raw = repo.git_bytes(&["cat-file", "commit", "HEAD~2"]);
    let headers = &raw[..raw.windows(2).position(|w| w == b"\n\n").unwrap()];
    assert!(
        !String::from_utf8_lossy(headers).contains("\nencoding "),
        "{}",
        String::from_utf8_lossy(&raw)
    );
    assert_eq!(message(&repo, "HEAD~2"), "deux \u{e9}t\u{e9}\n".as_bytes());
}

#[tokio::test(flavor = "current_thread")]
async fn b81_a_killed_start_s_folder_is_not_taken_into_a_terminal_rebase_of_the_same_commits() {
    let (repo, _, _) = conflicting();
    let two = repo.git(&["rev-parse", "HEAD~2"]);
    // A start killed before Git began, that would have reworded `two`.
    let git = repo.path().join(".git");
    let staging = git.join("perseus-rebase");
    std::fs::create_dir(&staging).unwrap();
    std::fs::write(staging.join("todo"), format!("reword {two}\n")).unwrap();
    std::fs::write(staging.join(&two), b"stale typed message\n").unwrap();
    // A plain rebase of the same commits begun in a terminal: `two` is a pick there.
    assert!(!repo.try_git(&["rebase", "other"]));
    repo.write("two.txt", b"two resolved\n");
    repo.git(&["add", "two.txt"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert!(leftovers(&repo).is_empty(), "{:?}", leftovers(&repo));
    writer.op_abort().await.unwrap();
}

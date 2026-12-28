//! Continuing, skipping and aborting stopped operations, and resolving conflicts, on real
//! conflicts made by real Git.

use crate::common::{TestRepo, is_executable, symlink, write_executable};
use perseus_core::read;
use perseus_core::read::diff::MAX_DIFF_BYTES;
use perseus_core::read::status::{OpKind, Status};
use perseus_core::write::{ConflictSide, FastForward, OpOutcome};
use perseus_core::{ErrorKind, HeadState};

fn status_of(repo: &TestRepo) -> Status {
    crate::common::status(&repo.repo()).expect("status")
}

fn read_file(repo: &TestRepo, rel: &str) -> Vec<u8> {
    std::fs::read(repo.path().join(rel)).unwrap()
}

fn head(repo: &TestRepo) -> String {
    repo.git(&["rev-parse", "HEAD"])
}

/// The index entries of `path` as `git ls-files --stage` prints them.
fn index_entries(repo: &TestRepo, path: &str) -> String {
    repo.git(&["ls-files", "--stage", "--", path])
}

/// The files of the folder `rel` (`""` for the working tree root), sorted, `.git` left out.
fn listing(repo: &TestRepo, rel: &str) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo.path().join(rel))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != ".git")
        .collect();
    names.sort();
    names
}

/// `main` with `a.txt` = "base", then `other` changing it to "other" and `main` changing
/// it to "main"; `main` checked out.
fn diverged() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", b"other\n");
    repo.commit("other change");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"main\n");
    repo.commit("main change");
    repo
}

/// A repository stopped part way through `kind` with `a.txt` conflicted.
struct Stopped {
    repo: TestRepo,
    /// HEAD before the operation started.
    before: String,
    /// `a.txt` before the operation started.
    before_content: Vec<u8>,
    /// What the new commit's first parent is once the operation completes.
    parent_after: String,
}

async fn stopped(kind: OpKind) -> Stopped {
    let repo = match kind {
        OpKind::Revert => {
            let repo = TestRepo::new();
            repo.write("a.txt", b"base\n");
            repo.commit("base");
            repo.write("a.txt", b"one\n");
            repo.commit("one");
            repo.write("a.txt", b"two\n");
            repo.commit("two");
            repo
        }
        _ => diverged(),
    };
    let before = head(&repo);
    let before_content = read_file(&repo, "a.txt");
    let (writer, _) = repo.writer();
    let outcome = match kind {
        OpKind::Merge => writer.merge("other", FastForward::Never).await,
        OpKind::Rebase => writer.rebase("other").await,
        OpKind::CherryPick => writer.cherry_pick(&repo.git(&["rev-parse", "other"])).await,
        OpKind::Revert => writer.revert(&repo.git(&["rev-parse", "HEAD~1"])).await,
    };
    assert_eq!(outcome.unwrap(), OpOutcome::Conflicts);
    let status = status_of(&repo);
    assert_eq!(status.in_progress, Some(kind));
    assert_eq!(status.conflicted, ["a.txt"]);
    let parent_after = match kind {
        OpKind::Rebase => repo.git(&["rev-parse", "other"]),
        _ => before.clone(),
    };
    Stopped {
        repo,
        before,
        before_content,
        parent_after,
    }
}

macro_rules! for_each_operation {
    ($($name:ident: $kind:expr,)*) => {$(
        mod $name {
            use super::*;

            #[tokio::test(flavor = "current_thread")]
            async fn abort_restores_the_pre_operation_head() {
                let s = stopped($kind).await;
                let (writer, _) = s.repo.writer();
                writer.op_abort().await.unwrap();
                assert_eq!(head(&s.repo), s.before);
                assert_eq!(s.repo.repo().head().unwrap(), HeadState::Branch("main".into()));
                assert_eq!(read_file(&s.repo, "a.txt"), s.before_content);
                assert_eq!(status_of(&s.repo), Status::default());
            }

            #[tokio::test(flavor = "current_thread")]
            async fn resolve_all_then_continue_completes() {
                let s = stopped($kind).await;
                let (writer, _) = s.repo.writer();
                s.repo.write("a.txt", b"resolved\n");
                writer.conflict_mark_resolved("a.txt").await.unwrap();
                assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
                assert_eq!(status_of(&s.repo), Status::default());
                assert_eq!(s.repo.repo().head().unwrap(), HeadState::Branch("main".into()));
                assert_eq!(s.repo.git(&["show", "HEAD:a.txt"]), "resolved");
                assert_eq!(s.repo.git(&["rev-parse", "HEAD^1"]), s.parent_after);
                if $kind == OpKind::Merge {
                    assert_eq!(
                        s.repo.git(&["rev-parse", "HEAD^2"]),
                        s.repo.git(&["rev-parse", "other"])
                    );
                }
            }
        }
    )*};
}

for_each_operation! {
    merge: OpKind::Merge,
    rebase: OpKind::Rebase,
    cherry_pick: OpKind::CherryPick,
    revert: OpKind::Revert,
}

#[tokio::test(flavor = "current_thread")]
async fn continue_with_unresolved_files_fails_and_stays_in_progress() {
    let s = stopped(OpKind::Merge).await;
    let (writer, oplog) = s.repo.writer();
    let err = writer.op_continue(false).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.message.contains("conflicts"), "{}", err.message);
    assert!(oplog.list().is_empty(), "nothing ran");
    let status = status_of(&s.repo);
    assert_eq!(status.in_progress, Some(OpKind::Merge));
    assert_eq!(status.conflicted, ["a.txt"]);
    assert_eq!(head(&s.repo), s.before);
    // The queue is still usable: resolving and continuing now succeed.
    s.repo.write("a.txt", b"resolved\n");
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
}

#[tokio::test(flavor = "current_thread")]
async fn rebase_skip_drops_the_conflicting_commit() {
    let repo = diverged();
    repo.write("b.txt", b"b\n");
    repo.commit("add b");
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    assert_eq!(writer.op_skip(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(status_of(&repo), Status::default());
    assert_eq!(
        repo.git(&["log", "--format=%s", "other..HEAD"]),
        "add b",
        "only the commit that did not conflict was replayed"
    );
    assert_eq!(
        repo.git(&["rev-parse", "HEAD^"]),
        repo.git(&["rev-parse", "other"])
    );
    assert_eq!(read_file(&repo, "a.txt"), b"other\n");
    assert_eq!(read_file(&repo, "b.txt"), b"b\n");
}

#[tokio::test(flavor = "current_thread")]
async fn b104_a_skip_that_did_nothing_is_a_failure_not_a_new_stop() {
    for kind in [OpKind::Rebase, OpKind::CherryPick] {
        let s = stopped(kind).await;
        let (writer, _) = s.repo.writer();
        let lock = s.repo.path().join(".git/index.lock");
        std::fs::write(&lock, "").unwrap();
        let outcome = writer.op_skip(false).await;
        assert!(outcome.is_err(), "{kind:?}: {outcome:?}");
        std::fs::remove_file(&lock).unwrap();
        let status = status_of(&s.repo);
        assert_eq!(status.in_progress, Some(kind));
        assert_eq!(status.conflicted, ["a.txt"]);
        writer.op_abort().await.unwrap();
    }
}

#[tokio::test(flavor = "current_thread")]
async fn skip_during_merge_is_refused() {
    let s = stopped(OpKind::Merge).await;
    let (writer, oplog) = s.repo.writer();
    let content = read_file(&s.repo, "a.txt");
    let err = writer.op_skip(false).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.message.contains("merge"), "{}", err.message);
    assert!(oplog.list().is_empty(), "nothing ran");
    let status = status_of(&s.repo);
    assert_eq!(status.in_progress, Some(OpKind::Merge));
    assert_eq!(status.conflicted, ["a.txt"]);
    assert_eq!(read_file(&s.repo, "a.txt"), content);
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_in_progress_is_refused_for_continue_skip_and_abort() {
    let repo = diverged();
    let (writer, oplog) = repo.writer();
    let before = head(&repo);
    for err in [
        writer.op_continue(false).await.unwrap_err(),
        writer.op_skip(false).await.unwrap_err(),
        writer.op_abort().await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(err.message.contains("nothing to"), "{}", err.message);
    }
    assert!(oplog.list().is_empty(), "nothing ran");
    assert_eq!(head(&repo), before);
}

#[tokio::test(flavor = "current_thread")]
async fn abort_of_a_merge_keeps_uncommitted_changes_made_before_it_started() {
    let repo = diverged();
    repo.write("z.txt", b"z\n");
    repo.commit("add z");
    let before = head(&repo);
    // A change in a file the merge does not touch, and an untracked file.
    repo.write("z.txt", b"local edit\n");
    repo.write("untracked.txt", b"mine\n");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Conflicts
    );
    writer.op_abort().await.unwrap();
    assert_eq!(head(&repo), before);
    assert_eq!(read_file(&repo, "a.txt"), b"main\n");
    assert_eq!(read_file(&repo, "z.txt"), b"local edit\n");
    assert_eq!(read_file(&repo, "untracked.txt"), b"mine\n");
    let status = status_of(&repo);
    assert_eq!(status.in_progress, None);
    assert!(status.conflicted.is_empty());
    assert!(status.staged.is_empty());
    let unstaged: Vec<_> = status.unstaged.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(unstaged, ["untracked.txt", "z.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn multi_step_rebase_stops_again_at_the_next_conflict() {
    let repo = diverged();
    repo.write("a.txt", b"main two\n");
    repo.commit("main second change");
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    repo.write("a.txt", b"first resolved\n");
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_eq!(
        writer.op_continue(false).await.unwrap(),
        OpOutcome::Conflicts
    );
    let status = status_of(&repo);
    assert_eq!(status.in_progress, Some(OpKind::Rebase));
    assert_eq!(status.conflicted, ["a.txt"]);
    repo.write("a.txt", b"second resolved\n");
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(status_of(&repo), Status::default());
    assert_eq!(
        repo.git(&["log", "--format=%s", "other..HEAD"]),
        "main second change\nmain change"
    );
    assert_eq!(repo.git(&["show", "HEAD~1:a.txt"]), "first resolved");
    assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "second resolved");
}

/// `main` and a branch `other` with two commits, the first conflicting with `main`,
/// cherry-picked from the command line, the first resolved and committed by hand: only
/// Git's `sequencer/` says the cherry-pick is in progress.
fn pick_stopped_between_commits() -> (TestRepo, String) {
    let repo = diverged();
    repo.git(&["switch", "-q", "other"]);
    repo.write("k.txt", b"second\n");
    repo.commit("second on other");
    repo.git(&["switch", "-q", "main"]);
    let before = head(&repo);
    assert!(!repo.try_git(&["cherry-pick", "other~1", "other"]));
    repo.write("a.txt", b"resolved\n");
    repo.git(&["add", "a.txt"]);
    repo.git(&["commit", "-q", "--no-edit"]);
    assert!(!repo.path().join(".git/CHERRY_PICK_HEAD").exists());
    assert_eq!(status_of(&repo).in_progress, Some(OpKind::CherryPick));
    (repo, before)
}

#[tokio::test(flavor = "current_thread")]
async fn continue_finishes_a_cherry_pick_stopped_between_commits() {
    let (repo, before) = pick_stopped_between_commits();
    let (writer, _) = repo.writer();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(status_of(&repo), Status::default());
    assert_eq!(repo.git(&["rev-parse", "HEAD~2"]), before);
    assert_eq!(read_file(&repo, "k.txt"), b"second\n");
}

#[tokio::test(flavor = "current_thread")]
async fn abort_ends_a_cherry_pick_stopped_between_commits() {
    let (repo, before) = pick_stopped_between_commits();
    let (writer, _) = repo.writer();
    writer.op_abort().await.unwrap();
    assert_eq!(status_of(&repo), Status::default());
    // Git does not rewind past a commit made by hand since the last pick (it warns
    // "You seem to have moved HEAD"): that commit stays, the remaining pick is dropped.
    assert_eq!(repo.git(&["rev-parse", "HEAD^"]), before);
    assert_eq!(read_file(&repo, "a.txt"), b"resolved\n");
    assert!(!repo.path().join("k.txt").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn abort_of_a_cherry_pick_run_stopped_part_way_puts_the_branch_back() {
    // The run's older commit `l` lands; its newer one, `other`'s change, conflicts: the
    // abort takes back the pick the run already made.
    let repo = diverged();
    repo.git(&["switch", "-q", "-c", "late", "main~1"]);
    repo.write("l.txt", b"l\n");
    let l = repo.commit("l");
    repo.git(&["switch", "-q", "main"]);
    let before = head(&repo);
    let content = read_file(&repo, "a.txt");
    let conflicting = repo.git(&["rev-parse", "other"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .cherry_pick_run(&[conflicting.clone(), l.clone()])
            .await
            .unwrap(),
        OpOutcome::Conflicts
    );
    assert_ne!(head(&repo), before);
    let status = status_of(&repo);
    assert_eq!(status.in_progress, Some(OpKind::CherryPick));
    writer.op_abort().await.unwrap();
    assert_eq!(head(&repo), before);
    assert_eq!(read_file(&repo, "a.txt"), content);
    assert!(!repo.path().join("l.txt").exists());
    assert_eq!(status_of(&repo), Status::default());
}

/// A merge of `other` into `main` where each of `files` was changed differently on both.
fn merge_conflicting_in(files: &[&str]) -> TestRepo {
    let repo = TestRepo::new();
    for f in files {
        repo.write(f, b"base\n");
    }
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for f in files {
        repo.write(f, format!("theirs {f}\n").as_bytes());
    }
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    for f in files {
        repo.write(f, format!("ours {f}\n").as_bytes());
    }
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "other"]));
    repo
}

#[tokio::test(flavor = "current_thread")]
async fn b105_a_side_taken_under_a_clean_filter_is_not_left_modified() {
    let repo = merge_conflicting_in(&["a.txt"]);
    // A clean filter that changes what it reads: Git stages what it would store.
    repo.git(&["config", "filter.upper.clean", "tr e E"]);
    repo.git(&["config", "filter.upper.smudge", "cat"]);
    std::fs::write(
        repo.path().join(".git/info/attributes"),
        "*.txt filter=upper\n",
    )
    .unwrap();
    let (writer, _) = repo.writer();
    writer
        .conflict_take("a.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "a.txt"), b"theirs a.txt\n");
    let status = status_of(&repo);
    assert!(status.conflicted.is_empty(), "{status:?}");
    assert!(status.unstaged.is_empty(), "{status:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn take_ours_and_take_theirs_produce_the_right_content() {
    let repo = merge_conflicting_in(&["a.txt", "c.txt", "d.txt"]);
    let untouched = read_file(&repo, "d.txt");
    let (writer, _) = repo.writer();
    writer
        .conflict_take("a.txt", ConflictSide::Ours)
        .await
        .unwrap();
    writer
        .conflict_take("c.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "a.txt"), b"ours a.txt\n");
    assert_eq!(read_file(&repo, "c.txt"), b"theirs c.txt\n");
    assert_eq!(
        repo.git(&["rev-parse", ":a.txt"]),
        repo.git(&["rev-parse", "main:a.txt"])
    );
    assert_eq!(
        repo.git(&["rev-parse", ":c.txt"]),
        repo.git(&["rev-parse", "other:c.txt"])
    );
    let status = status_of(&repo);
    assert_eq!(
        status.conflicted,
        ["d.txt"],
        "the other conflict is untouched"
    );
    assert_eq!(read_file(&repo, "d.txt"), untouched);
    assert!(status.unstaged.is_empty(), "{:?}", status.unstaged);
    let staged: Vec<_> = status.staged.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(staged, ["c.txt"], "a.txt now matches HEAD");
}

#[tokio::test(flavor = "current_thread")]
async fn take_and_mark_resolved_treat_paths_literally() {
    let repo = merge_conflicting_in(&["*.txt", "--theirs", "a.txt", "b.txt"]);
    let (writer, _) = repo.writer();
    writer
        .conflict_take("*.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    writer.conflict_mark_resolved("--theirs").await.unwrap();
    assert_eq!(read_file(&repo, "*.txt"), b"theirs *.txt\n");
    assert_eq!(status_of(&repo).conflicted, ["a.txt", "b.txt"]);
    assert!(read_file(&repo, "a.txt").starts_with(b"<<<<<<<"));
}

#[tokio::test(flavor = "current_thread")]
async fn take_side_on_a_delete_modify_conflict() {
    // `main` modifies `a.txt`; `other` deletes it.
    let deleted_by_theirs = || {
        let repo = TestRepo::new();
        repo.write("a.txt", b"base\n");
        repo.write("keep.txt", b"keep\n");
        repo.commit("base");
        repo.git(&["switch", "-q", "-c", "other"]);
        repo.git(&["rm", "-q", "a.txt"]);
        repo.commit("delete");
        repo.git(&["switch", "-q", "main"]);
        repo.write("a.txt", b"modified\n");
        repo.commit("modify");
        assert!(!repo.try_git(&["merge", "other"]));
        assert_eq!(status_of(&repo).conflicted, ["a.txt"]);
        repo
    };

    // Taking the deleting side removes the file and stages the removal.
    let repo = deleted_by_theirs();
    let (writer, _) = repo.writer();
    writer
        .conflict_take("a.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert!(!repo.path().join("a.txt").exists());
    assert_eq!(index_entries(&repo, "a.txt"), "");
    let status = status_of(&repo);
    assert!(status.conflicted.is_empty());
    assert_eq!(status.staged.len(), 1);
    assert_eq!(status.staged[0].path, "a.txt");
    assert_eq!(read_file(&repo, "keep.txt"), b"keep\n");

    // Taking the modifying side keeps it.
    let repo = deleted_by_theirs();
    let (writer, _) = repo.writer();
    writer
        .conflict_take("a.txt", ConflictSide::Ours)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "a.txt"), b"modified\n");
    assert_eq!(
        status_of(&repo),
        Status {
            in_progress: Some(OpKind::Merge),
            ..Status::default()
        }
    );

    // The other way round: `ours` deleted it, so taking ours removes it.
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", b"modified\n");
    repo.commit("modify");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["rm", "-q", "a.txt"]);
    repo.commit("delete");
    assert!(!repo.try_git(&["merge", "other"]));
    let (writer, _) = repo.writer();
    writer
        .conflict_take("a.txt", ConflictSide::Ours)
        .await
        .unwrap();
    assert!(!repo.path().join("a.txt").exists());
    assert_eq!(
        status_of(&repo),
        Status {
            in_progress: Some(OpKind::Merge),
            ..Status::default()
        }
    );
}

#[tokio::test(flavor = "current_thread")]
async fn take_side_on_a_both_added_conflict() {
    let repo = TestRepo::new();
    repo.write("base.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("new.txt", b"theirs\n");
    repo.commit("add theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.write("new.txt", b"ours\n");
    repo.commit("add ours");
    assert!(!repo.try_git(&["merge", "other"]));
    let (writer, _) = repo.writer();
    writer
        .conflict_take("new.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "new.txt"), b"theirs\n");
    assert!(status_of(&repo).conflicted.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn take_side_on_a_file_directory_conflict() {
    // `other` replaces the file `x` with a folder `x/`; `main` modifies `x`. Git moves
    // ours aside to `x~HEAD`, which is the conflicted path.
    let make = || {
        let repo = TestRepo::new();
        repo.write("x", b"base\n");
        repo.commit("base");
        repo.git(&["switch", "-q", "-c", "other"]);
        repo.git(&["rm", "-q", "x"]);
        repo.write("x/y", b"y\n");
        repo.commit("folder");
        repo.git(&["switch", "-q", "main"]);
        repo.write("x", b"mine\n");
        repo.commit("modify");
        assert!(!repo.try_git(&["merge", "other"]));
        assert_eq!(status_of(&repo).conflicted, ["x~HEAD"]);
        repo
    };
    let repo = make();
    let (writer, _) = repo.writer();
    writer
        .conflict_take("x~HEAD", ConflictSide::Theirs)
        .await
        .unwrap();
    assert!(!repo.path().join("x~HEAD").exists());
    assert_eq!(read_file(&repo, "x/y"), b"y\n");
    assert!(status_of(&repo).conflicted.is_empty());

    let repo = make();
    let (writer, _) = repo.writer();
    writer
        .conflict_take("x~HEAD", ConflictSide::Ours)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "x~HEAD"), b"mine\n");
    assert_eq!(read_file(&repo, "x/y"), b"y\n");
    assert!(status_of(&repo).conflicted.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn take_side_on_a_conflicted_symlink() {
    let repo = TestRepo::new();
    let link = repo.path().join("link");
    symlink("base-target", &link);
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    std::fs::remove_file(&link).unwrap();
    symlink("/outside/theirs", &link);
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    std::fs::remove_file(&link).unwrap();
    symlink("ours-target", &link);
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "other"]));
    assert_eq!(status_of(&repo).conflicted, ["link"]);
    let (writer, _) = repo.writer();
    writer
        .conflict_take("link", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_link(&link).unwrap().to_str(),
        Some("/outside/theirs")
    );
    assert!(index_entries(&repo, "link").starts_with("120000 "));
    let status = status_of(&repo);
    assert!(status.conflicted.is_empty());
    assert!(status.unstaged.is_empty(), "{:?}", status.unstaged);
}

#[tokio::test(flavor = "current_thread")]
async fn take_side_on_a_binary_file() {
    let repo = TestRepo::new();
    repo.write("img.bin", b"\0base\x01\x02");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("img.bin", b"\0theirs\xff\xfe");
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.write("img.bin", b"\0ours\x03");
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "other"]));
    let (writer, _) = repo.writer();
    writer
        .conflict_take("img.bin", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "img.bin"), b"\0theirs\xff\xfe");
    let status = status_of(&repo);
    assert!(status.conflicted.is_empty());
    assert!(status.unstaged.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn take_side_on_a_submodule_conflict_is_refused() {
    // Submodule entries (gitlinks) at commits that need not exist: Git cannot merge
    // them without the submodule checked out, so the path conflicts.
    let gitlink = |repo: &TestRepo, id: &str| {
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{id},sub"),
        ]);
        repo.git(&["commit", "-q", "-m", id]);
    };
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    gitlink(&repo, "1111111111111111111111111111111111111111");
    repo.git(&["switch", "-q", "-c", "other"]);
    gitlink(&repo, "2222222222222222222222222222222222222222");
    repo.git(&["switch", "-q", "main"]);
    gitlink(&repo, "3333333333333333333333333333333333333333");
    assert!(!repo.try_git(&["merge", "other"]));
    assert_eq!(status_of(&repo).conflicted, ["sub"]);
    let entries = index_entries(&repo, "sub");
    let (writer, oplog) = repo.writer();
    let err = writer
        .conflict_take("sub", ConflictSide::Ours)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(err.message.contains("submodule"), "{}", err.message);
    assert!(oplog.list().is_empty(), "nothing ran");
    assert_eq!(index_entries(&repo, "sub"), entries);
}

#[tokio::test(flavor = "current_thread")]
async fn take_and_mark_resolved_refuse_a_path_that_is_not_conflicted() {
    let repo = merge_conflicting_in(&["a.txt"]);
    repo.write("clean.txt", b"clean\n");
    let (writer, oplog) = repo.writer();
    for path in ["clean.txt", "missing.txt", "../a.txt", ".git/config"] {
        let err = writer
            .conflict_take(path, ConflictSide::Theirs)
            .await
            .unwrap_err();
        assert!(
            matches!(err.kind, ErrorKind::GitFailed | ErrorKind::PathOutsideRepo),
            "{err:?}"
        );
        let err = writer.conflict_mark_resolved(path).await.unwrap_err();
        assert!(
            matches!(err.kind, ErrorKind::GitFailed | ErrorKind::PathOutsideRepo),
            "{err:?}"
        );
    }
    assert!(oplog.list().is_empty(), "nothing ran");
    assert_eq!(read_file(&repo, "clean.txt"), b"clean\n");
    assert_eq!(status_of(&repo).conflicted, ["a.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn mark_resolved_clears_the_path_from_conflicted() {
    let repo = merge_conflicting_in(&["a.txt", "b.txt"]);
    let (writer, _) = repo.writer();
    repo.write("a.txt", b"by hand\n");
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    let status = status_of(&repo);
    assert_eq!(status.conflicted, ["b.txt"]);
    assert_eq!(repo.git(&["show", ":a.txt"]), "by hand");
    assert!(status.unstaged.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn mark_resolved_stages_a_deletion() {
    let repo = merge_conflicting_in(&["a.txt"]);
    std::fs::remove_file(repo.path().join("a.txt")).unwrap();
    let (writer, _) = repo.writer();
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_eq!(index_entries(&repo, "a.txt"), "");
    let status = status_of(&repo);
    assert!(status.conflicted.is_empty());
    assert_eq!(status.staged[0].path, "a.txt");
}

#[tokio::test(flavor = "current_thread")]
async fn conflicts_from_a_stash_apply_resolve_without_an_operation() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.write("b.txt", b"base\n");
    repo.commit("base");
    repo.write("a.txt", b"stashed\n");
    repo.write("b.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q"]);
    repo.write("a.txt", b"committed\n");
    repo.write("b.txt", b"committed\n");
    repo.commit("change");
    let (writer, _) = repo.writer();
    let oid = repo.git(&["rev-parse", "stash@{0}"]);
    assert_eq!(
        writer.stash_apply(0, &oid).await.unwrap(),
        OpOutcome::Conflicts
    );
    let status = status_of(&repo);
    assert_eq!(status.in_progress, None);
    assert_eq!(status.conflicted, ["a.txt", "b.txt"]);

    let err = writer.op_continue(false).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("nothing to continue"),
        "{}",
        err.message
    );

    writer
        .conflict_take("a.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "a.txt"), b"stashed\n");
    repo.write("b.txt", b"merged\n");
    writer.conflict_mark_resolved("b.txt").await.unwrap();
    assert!(status_of(&repo).conflicted.is_empty());
}

// --- Reading and saving files for the conflict editor. ---

#[test]
fn file_text_is_the_file_as_on_disk() {
    let repo = TestRepo::new();
    repo.write("dir/crlf.txt", b"one\r\ntwo\r\n");
    repo.write("café.txt", "naïve\n".as_bytes());
    assert_eq!(
        read::file_text(&repo.repo(), "dir/crlf.txt").unwrap(),
        "one\r\ntwo\r\n"
    );
    assert_eq!(
        read::file_text(&repo.repo(), "café.txt").unwrap(),
        "naïve\n"
    );
}

#[test]
fn file_text_refuses_what_it_cannot_edit() {
    let repo = TestRepo::new();
    repo.write("target.txt", b"text\n");
    symlink("target.txt", &repo.path().join("link"));
    repo.write("bin", b"a\0b");
    repo.write("latin1.txt", b"caf\xe9\n");
    repo.write("dir/x", b"x");
    repo.write("big.txt", &vec![b'a'; MAX_DIFF_BYTES as usize + 1]);
    let r = repo.repo();
    for (path, says) in [
        ("link", "symbolic link"),
        ("bin", "binary"),
        ("latin1.txt", "UTF-8"),
        ("dir", "folder"),
        ("big.txt", "too large"),
        ("missing.txt", "not in the working tree"),
    ] {
        let err = read::file_text(&r, path).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Io, "{path}");
        assert!(err.message.contains(says), "{path}: {}", err.message);
    }
    for path in ["../x", "/etc/hosts", ".git/config"] {
        let err = read::file_text(&r, path).unwrap_err();
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn file_write_refuses_when_the_file_changed_since_it_was_read() {
    let repo = TestRepo::new();
    repo.write(
        "a.txt",
        b"<<<<<<< ours\none\n=======\ntwo\n>>>>>>> theirs\n",
    );
    let (writer, _) = repo.writer();
    let read = read::file_text(&repo.repo(), "a.txt").unwrap();
    // Something else rewrites the file between the read and the save.
    repo.write("a.txt", b"changed elsewhere\n");
    let err = writer
        .file_write("a.txt", "one and two\n", Some(&read))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::FileChanged, "{err:?}");
    assert!(err.message.contains("changed on disk"), "{}", err.message);
    assert_eq!(
        read_file(&repo, "a.txt"),
        b"changed elsewhere\n",
        "untouched"
    );
    assert_eq!(listing(&repo, ""), ["a.txt"], "no temporary file left");

    // Saved when the file is still what was read.
    let read = read::file_text(&repo.repo(), "a.txt").unwrap();
    writer
        .file_write("a.txt", "one and two\n", Some(&read))
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "a.txt"), b"one and two\n");
}

#[tokio::test(flavor = "current_thread")]
async fn file_write_replaces_the_bytes_and_keeps_the_mode() {
    let repo = TestRepo::new();
    write_executable(&repo.path().join("run.sh"), "#!/bin/sh\r\necho old\r\n");
    repo.write("dir/plain.txt", b"old\n");
    let (writer, _) = repo.writer();
    writer
        .file_write("run.sh", "#!/bin/sh\r\necho new\r\n", None)
        .await
        .unwrap();
    writer
        .file_write("dir/plain.txt", "new\n", None)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "run.sh"), b"#!/bin/sh\r\necho new\r\n");
    assert!(is_executable(&repo.path().join("run.sh")));
    assert_eq!(read_file(&repo, "dir/plain.txt"), b"new\n");
    assert!(!is_executable(&repo.path().join("dir/plain.txt")));
    assert_eq!(listing(&repo, ""), ["dir", "run.sh"]);
    assert_eq!(listing(&repo, "dir"), ["plain.txt"]);
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn b16_file_write_refuses_a_read_only_file() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TestRepo::new();
    repo.write("locked.txt", b"old\n");
    let path = repo.path().join("locked.txt");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let (writer, _) = repo.writer();
    let err = writer
        .file_write("locked.txt", "new\n", None)
        .await
        .unwrap_err();
    assert_eq!(
        err.message,
        "\"locked.txt\" was not saved: it is read-only. Make it writable, then save again."
    );
    assert_eq!(read_file(&repo, "locked.txt"), b"old\n");
    assert_eq!(listing(&repo, ""), ["locked.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn b16_file_write_refuses_a_file_an_acl_denies_writing() {
    let repo = TestRepo::new();
    repo.write("denied.txt", b"old\n");
    let path = repo.path().join("denied.txt");
    let user = String::from_utf8(
        std::process::Command::new("/usr/bin/id")
            .arg("-un")
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let rule = format!("{} deny write", user.trim());
    let chmod = |args: &[&std::ffi::OsStr]| {
        let out = std::process::Command::new("/bin/chmod")
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    // The mode bits still say the owner may write.
    chmod(&["+a".as_ref(), rule.as_ref(), path.as_os_str()]);
    let (writer, _) = repo.writer();
    let err = writer
        .file_write("denied.txt", "new\n", None)
        .await
        .unwrap_err();
    chmod(&["-a".as_ref(), rule.as_ref(), path.as_os_str()]);
    assert_eq!(
        err.message,
        "\"denied.txt\" was not saved: it is read-only. Make it writable, then save again."
    );
    assert_eq!(read_file(&repo, "denied.txt"), b"old\n");
}

#[tokio::test(flavor = "current_thread")]
async fn b16_file_write_keeps_the_extended_attributes() {
    let repo = TestRepo::new();
    repo.write("tagged.txt", b"old\n");
    let path = repo.path().join("tagged.txt");
    let xattr = |args: &[&std::ffi::OsStr]| {
        std::process::Command::new("/usr/bin/xattr")
            .args(args)
            .output()
            .unwrap()
    };
    let set = xattr(&[
        "-w".as_ref(),
        "com.gitperseus.test".as_ref(),
        "kept".as_ref(),
        path.as_os_str(),
    ]);
    assert!(set.status.success(), "{set:?}");
    let (writer, _) = repo.writer();
    writer
        .file_write("tagged.txt", "new\n", None)
        .await
        .unwrap();
    assert_eq!(read_file(&repo, "tagged.txt"), b"new\n");
    let read = xattr(&[
        "-p".as_ref(),
        "com.gitperseus.test".as_ref(),
        path.as_os_str(),
    ]);
    assert_eq!(
        String::from_utf8_lossy(&read.stdout).trim(),
        "kept",
        "{read:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn file_write_outside_the_repo_is_refused() {
    let repo = TestRepo::new();
    let outside = tempfile::tempdir().unwrap();
    let outside_file = outside.path().join("victim.txt");
    std::fs::write(&outside_file, b"safe\n").unwrap();
    symlink(
        outside.path().to_str().unwrap(),
        &repo.path().join("escape"),
    );
    symlink(
        outside_file.to_str().unwrap(),
        &repo.path().join("escape-file"),
    );
    let (writer, _) = repo.writer();
    let absolute = outside_file.to_str().unwrap().to_owned();
    for path in [
        "../victim.txt",
        absolute.as_str(),
        "escape/victim.txt",
        "escape-file",
        ".git/config",
        ".GIT/config",
    ] {
        let err = writer.file_write(path, "pwned\n", None).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{path}: {err:?}");
    }
    assert_eq!(std::fs::read(&outside_file).unwrap(), b"safe\n");
    assert!(!repo.git(&["config", "--list"]).contains("pwned"));
    assert_eq!(listing(&repo, ""), ["escape", "escape-file"]);
    assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn file_write_refuses_links_folders_missing_files_and_oversize_text() {
    let repo = TestRepo::new();
    repo.write("target.txt", b"target\n");
    repo.write("dir/inner.txt", b"inner\n");
    symlink("target.txt", &repo.path().join("link"));
    symlink("dir", &repo.path().join("dirlink"));
    let (writer, _) = repo.writer();
    for (path, says) in [
        ("link", "symbolic link"),
        ("dirlink/inner.txt", "symbolic link"),
        ("dir", "folder"),
        ("new.txt", "no such file"),
    ] {
        let err = writer
            .file_write(path, "changed\n", None)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Io, "{path}");
        assert!(err.message.contains(says), "{path}: {}", err.message);
    }
    let big = "a".repeat(MAX_DIFF_BYTES as usize + 1);
    let err = writer
        .file_write("target.txt", &big, None)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io);
    assert!(err.message.contains("limit"), "{}", err.message);
    assert_eq!(read_file(&repo, "target.txt"), b"target\n");
    assert_eq!(read_file(&repo, "dir/inner.txt"), b"inner\n");
    assert_eq!(listing(&repo, ""), ["dir", "dirlink", "link", "target.txt"]);
    assert_eq!(listing(&repo, "dir"), ["inner.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn file_write_that_fails_leaves_nothing_behind() {
    let repo = TestRepo::new();
    repo.write("dir/a.txt", b"old\n");
    let dir = repo.path().join("dir");
    let writable = std::fs::metadata(&dir).unwrap().permissions();
    let mut read_only = writable.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&dir, read_only).unwrap();
    let (writer, _) = repo.writer();
    let result = writer.file_write("dir/a.txt", "new\n", None).await;
    std::fs::set_permissions(&dir, writable).unwrap();
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io);
    assert_eq!(read_file(&repo, "dir/a.txt"), b"old\n");
    assert_eq!(listing(&repo, "dir"), ["a.txt"]);
    // The queue is still usable.
    writer.file_write("dir/a.txt", "new\n", None).await.unwrap();
    assert_eq!(read_file(&repo, "dir/a.txt"), b"new\n");
}

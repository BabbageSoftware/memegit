//! The writer's stash methods on real repositories: save (untracked files included), and
//! apply, pop and drop of a chosen entry. Among what they pin: a conflict keeps the entry,
//! a missing entry is an error, a stale one is refused with every stash kept, and two
//! saves at once stash once.

use crate::common::TestRepo;
use perseus_core::ErrorKind;
use perseus_core::read::refs;
use perseus_core::write::OpOutcome;

fn base() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo
}

fn read(repo: &TestRepo, rel: &str) -> String {
    std::fs::read_to_string(repo.path().join(rel)).unwrap()
}

/// The commit of `stash@{index}`, or a made-up id when there is none.
fn stash_oid(repo: &TestRepo, index: u32) -> String {
    let spec = format!("stash@{{{index}}}");
    if repo.try_git(&["rev-parse", "--verify", "--quiet", &spec]) {
        repo.git(&["rev-parse", &spec])
    } else {
        "1".repeat(40)
    }
}

fn stash_messages(repo: &TestRepo) -> Vec<String> {
    refs::list(&repo.repo())
        .unwrap()
        .stashes
        .into_iter()
        .map(|s| s.message)
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn stash_save_includes_untracked_files() {
    let repo = base();
    repo.write("a.txt", b"edited\n");
    repo.write("staged.txt", b"staged\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("untracked.txt", b"new\n");
    let (writer, _) = repo.writer();

    writer.stash_save(Some("-m --keep-index")).await.unwrap();
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    assert!(!repo.path().join("untracked.txt").exists());
    assert_eq!(stash_messages(&repo), ["On main: -m --keep-index"]);
    assert_eq!(
        repo.git(&["show", "--format=", "--name-only", "stash@{0}^3"]),
        "untracked.txt"
    );

    repo.write("a.txt", b"again\n");
    writer.stash_save(None).await.unwrap();
    assert_eq!(stash_messages(&repo).len(), 2);
    assert!(stash_messages(&repo)[0].starts_with("WIP on main:"));
}

#[tokio::test(flavor = "current_thread")]
async fn stash_save_with_nothing_to_stash_fails_and_leaves_no_stash() {
    let repo = base();
    let (writer, _) = repo.writer();
    let err = writer.stash_save(Some("empty")).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("no local changes to stash"),
        "{}",
        err.message
    );
    assert!(stash_messages(&repo).is_empty());
    assert!(!repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/stash"]));
}

#[tokio::test(flavor = "current_thread")]
async fn stash_apply_restores_the_changes_and_keeps_the_entry() {
    let repo = base();
    repo.write("a.txt", b"edited\n");
    repo.write("untracked.txt", b"new\n");
    repo.git(&["stash", "push", "-q", "--include-untracked"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.stash_apply(0, &stash_oid(&repo, 0)).await.unwrap(),
        OpOutcome::Done
    );
    assert_eq!(read(&repo, "a.txt"), "edited\n");
    assert_eq!(read(&repo, "untracked.txt"), "new\n");
    assert_eq!(stash_messages(&repo).len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn stash_pop_restores_the_chosen_entry_and_drops_it() {
    let repo = base();
    repo.write("a.txt", b"older\n");
    repo.git(&["stash", "push", "-q", "-m", "older"]);
    repo.write("b.txt", b"newer\n");
    repo.git(&["stash", "push", "-q", "--include-untracked", "-m", "newer"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.stash_pop(1, &stash_oid(&repo, 1)).await.unwrap(),
        OpOutcome::Done
    );
    assert_eq!(read(&repo, "a.txt"), "older\n");
    assert!(!repo.path().join("b.txt").exists());
    assert_eq!(stash_messages(&repo), ["On main: newer"]);
}

#[tokio::test(flavor = "current_thread")]
async fn stash_drop_deletes_the_chosen_entry() {
    let repo = base();
    repo.write("a.txt", b"older\n");
    repo.git(&["stash", "push", "-q", "-m", "older"]);
    repo.write("a.txt", b"newer\n");
    repo.git(&["stash", "push", "-q", "-m", "newer"]);
    let (writer, _) = repo.writer();
    writer.stash_drop(0, &stash_oid(&repo, 0)).await.unwrap();
    assert_eq!(stash_messages(&repo), ["On main: older"]);
    assert_eq!(read(&repo, "a.txt"), "base\n");
}

#[tokio::test(flavor = "current_thread")]
async fn stash_pop_with_conflict_keeps_the_stash() {
    let repo = base();
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q", "-m", "mine"]);
    repo.write("a.txt", b"committed meanwhile\n");
    repo.commit("meanwhile");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.stash_pop(0, &stash_oid(&repo, 0)).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert_eq!(stash_messages(&repo), ["On main: mine"]);
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.conflicted, vec!["a.txt".to_string()]);

    // With conflicts unresolved, applying another stash is refused and changes nothing.
    let err = writer
        .stash_apply(0, &stash_oid(&repo, 0))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("unresolved conflicts"),
        "{}",
        err.message
    );
}

#[tokio::test(flavor = "current_thread")]
async fn stash_apply_with_conflict_returns_conflicts() {
    let repo = base();
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q"]);
    repo.write("a.txt", b"committed meanwhile\n");
    repo.commit("meanwhile");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.stash_apply(0, &stash_oid(&repo, 0)).await.unwrap(),
        OpOutcome::Conflicts
    );
    assert_eq!(stash_messages(&repo).len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_stash_index_that_does_not_exist_is_an_error() {
    let repo = base();
    let (writer, oplog) = repo.writer();
    for err in [
        writer
            .stash_apply(0, &stash_oid(&repo, 0))
            .await
            .unwrap_err(),
        writer.stash_pop(0, &stash_oid(&repo, 0)).await.unwrap_err(),
        writer
            .stash_drop(0, &stash_oid(&repo, 0))
            .await
            .unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(err.message.contains("no stash entry 0"), "{}", err.message);
    }
    repo.write("a.txt", b"edited\n");
    repo.git(&["stash", "push", "-q"]);
    for err in [
        writer
            .stash_apply(1, &stash_oid(&repo, 1))
            .await
            .unwrap_err(),
        writer.stash_pop(1, &stash_oid(&repo, 1)).await.unwrap_err(),
        writer
            .stash_drop(u32::MAX, &stash_oid(&repo, 0))
            .await
            .unwrap_err(),
    ] {
        assert!(err.message.contains("no stash entry"), "{}", err.message);
    }
    assert!(oplog.list().is_empty());
    assert_eq!(stash_messages(&repo).len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_stale_index_is_refused_and_every_stash_survives() {
    let repo = base();
    repo.write("a.txt", b"chosen\n");
    repo.git(&["stash", "push", "-q", "-m", "chosen"]);
    let chosen = stash_oid(&repo, 0);
    // Saved after the interface listed the stash: "chosen" is now stash@{1}.
    repo.write("a.txt", b"newer\n");
    repo.git(&["stash", "push", "-q", "-m", "newer"]);
    let (writer, _) = repo.writer();

    for err in [
        writer.stash_drop(0, &chosen).await.unwrap_err(),
        writer.stash_pop(0, &chosen).await.unwrap_err(),
        writer.stash_apply(0, &chosen).await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert_eq!(
            err.message,
            "The stash list changed. Refresh and try again."
        );
    }
    assert_eq!(stash_messages(&repo), ["On main: newer", "On main: chosen"]);
    assert_eq!(read(&repo, "a.txt"), "base\n");

    // The matching pair acts on the chosen entry.
    writer.stash_drop(1, &chosen).await.unwrap();
    assert_eq!(stash_messages(&repo), ["On main: newer"]);
}

#[tokio::test(flavor = "current_thread")]
async fn two_saves_together_stash_once_and_the_other_has_nothing_to_stash() {
    let repo = base();
    repo.write("a.txt", b"edited\n");
    let (writer, _) = repo.writer();
    let (a, b) = tokio::join!(writer.stash_save(Some("a")), writer.stash_save(Some("b")));
    let results = [a, b];
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    let err = results.into_iter().find_map(Result::err).unwrap();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.message.contains("no local changes to stash"),
        "{}",
        err.message
    );
    assert_eq!(stash_messages(&repo).len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn stash_methods_in_a_repository_without_commits_fail_clearly() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"new\n");
    let (writer, _) = repo.writer();
    let err = writer.stash_save(None).await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(
        err.detail
            .as_deref()
            .unwrap_or("")
            .contains("initial commit"),
        "{err:?}"
    );
    let oid = "1".repeat(40);
    for err in [
        writer.stash_apply(0, &oid).await.unwrap_err(),
        writer.stash_pop(0, &oid).await.unwrap_err(),
        writer.stash_drop(0, &oid).await.unwrap_err(),
    ] {
        assert_eq!(err.kind, ErrorKind::GitFailed);
        assert!(err.message.contains("no stash entry 0"), "{}", err.message);
    }
    assert!(repo.path().join("a.txt").exists());
}

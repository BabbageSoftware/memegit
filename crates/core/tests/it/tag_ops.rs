//! Making an annotated tag (`Tag BRANCH as NAME`, with its undo) and pushing one tag
//! (`Push tag NAME`, a Push step), against real repositories and local bare remotes over
//! `file://`.

use crate::common::{TestRepo, newest, undo_newest};
use perseus_core::steps::{Block, CannotUndo, StepKind, UndoState, UndoTarget};
use perseus_core::write::CancelToken;
use perseus_core::write::progress::Progress;
use perseus_core::{CoreError, ErrorKind};

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

/// Tag signing off in `repo`, so a developer's own `tag.gpgSign=true` cannot make
/// `git tag -a` ask for a key.
fn no_signing(repo: &TestRepo) {
    repo.git(&["config", "tag.gpgSign", "false"]);
}

/// A repository with one commit on `main` and tag signing off.
fn one_commit() -> TestRepo {
    let repo = TestRepo::new();
    no_signing(&repo);
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    repo
}

/// A bare remote whose `main` has one commit.
fn remote_with_commit() -> TestRepo {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    remote
}

/// A clone of `remote` with tag signing off.
fn clone_of(remote: &TestRepo) -> TestRepo {
    let repo = TestRepo::clone_from(remote);
    no_signing(&repo);
    repo
}

/// Every reference of `repo`, with its value.
fn all_refs(repo: &TestRepo) -> String {
    repo.git(&["for-each-ref", "--format=%(refname) %(objectname)"])
}

fn has_ref(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&["rev-parse", "--verify", "--quiet", name])
}

fn assert_refused(err: &CoreError, words: &str) {
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(err.message, words, "{err:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_tag_is_annotated_on_the_branch_tip_with_its_message() {
    let repo = one_commit();
    let main = repo.git(&["rev-parse", "main"]);
    let (writer, oplog) = repo.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();

    assert_eq!(repo.git(&["cat-file", "-t", "1.4.0"]), "tag");
    assert_eq!(repo.git(&["rev-parse", "1.4.0^{commit}"]), main);
    assert_eq!(
        repo.git(&["tag", "-l", "--format=%(contents:subject)", "1.4.0"]),
        "Release 1.4.0"
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Tag);
    assert_eq!(step.title, "Tag main as 1.4.0");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    // The message went on standard input, not on the command line.
    let commands: Vec<String> = oplog.list().into_iter().map(|e| e.command).collect();
    assert_eq!(
        commands,
        ["git tag -a --cleanup=whitespace -F - --end-of-options 1.4.0 'main^{commit}'"],
        "{commands:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_tag_is_refused_when_its_name_or_message_will_not_do() {
    let repo = one_commit();
    repo.git(&["tag", "-a", "-m", "old", "1.3.0"]);
    let before = all_refs(&repo);
    let (writer, oplog) = repo.writer();

    for name in ["-x", "a..b", "", "a:b", "*"] {
        let err = writer
            .tag_create(name, "refs/heads/main", "Release")
            .await
            .unwrap_err();
        assert_refused(&err, &format!("“{name}” is not a valid tag name."));
    }
    let err = writer
        .tag_create("1.3.0", "refs/heads/main", "Release 1.3.0")
        .await
        .unwrap_err();
    assert_refused(&err, "Tag 1.3.0 exists already.");
    let err = writer
        .tag_create("1.4.0", "refs/heads/main", "  \n ")
        .await
        .unwrap_err();
    assert_refused(&err, "A tag needs a message.");

    assert_eq!(all_refs(&repo), before);
    assert!(oplog.list().is_empty(), "{:?}", oplog.list());
    // A name that is not a tag name is not kept in the step's title.
    let titles: Vec<String> = writer.steps().steps.into_iter().map(|s| s.title).collect();
    assert_eq!(
        titles,
        [
            "Tag main as 1.4.0",
            "Tag main as 1.3.0",
            "Make a tag",
            "Make a tag",
            "Make a tag",
            "Make a tag",
            "Make a tag",
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undoing_a_tag_deletes_it_with_head_elsewhere() {
    let repo = one_commit();
    let (writer, oplog) = repo.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();
    let object = repo.git(&["rev-parse", "refs/tags/1.4.0"]);
    repo.git(&["switch", "-q", "-c", "develop"]);
    repo.write("b.txt", b"b\n");
    repo.commit("on develop");

    undo_newest(&writer).await.unwrap();
    assert!(!has_ref(&repo, "refs/tags/1.4.0"));
    assert_eq!(repo.git(&["branch", "--show-current"]), "develop");
    let undo = oplog.list().into_iter().last().unwrap().command;
    assert_eq!(
        undo,
        format!(
            "git update-ref -m 'GitPerseus: undo Tag main as 1.4.0' -d refs/tags/1.4.0 {object}"
        )
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undoing_a_tag_that_moved_is_refused() {
    let repo = one_commit();
    let (writer, _) = repo.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();
    let was = repo.git(&["rev-parse", "refs/tags/1.4.0"]);
    repo.git(&["tag", "-f", "-a", "-m", "again", "1.4.0"]);
    let now = repo.git(&["rev-parse", "refs/tags/1.4.0"]);
    assert_ne!(was, now);

    let plan = writer.undo_plan().await.unwrap();
    let refusal = plan.refusal.expect("refused");
    assert!(
        refusal.contains(&format!(
            "1.4.0 has moved since this step (it was {}, it is now {})",
            &was[..7],
            &now[..7]
        )),
        "{refusal}"
    );
    assert!(undo_newest(&writer).await.is_err());
    assert_eq!(repo.git(&["rev-parse", "refs/tags/1.4.0"]), now);
}

#[tokio::test(flavor = "current_thread")]
async fn pushing_a_tag_sends_that_tag_only() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let ours = clone_of(&remote);
    let (writer, oplog) = ours.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();
    ours.git(&["tag", "-a", "-m", "other", "1.3.0"]);
    let object = ours.git(&["rev-parse", "refs/tags/1.4.0"]);

    writer
        .push_tag(None, "1.4.0", ignore(), &never)
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/tags/1.4.0"]), object);
    assert!(!has_ref(&remote, "refs/tags/1.3.0"));
    let push = oplog.list().into_iter().last().unwrap().command;
    assert!(
        push.ends_with(
            "push --progress --porcelain --no-follow-tags -- origin \
             refs/tags/1.4.0:refs/tags/1.4.0"
        ),
        "{push}"
    );

    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Push);
    assert_eq!(step.title, "Push tag 1.4.0");
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::LeftThisMachine));
    // The tag step before it now waits on the push.
    assert_eq!(
        writer.steps().target,
        UndoTarget::Blocked {
            number: step.number,
            block: Block::Push
        }
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_tag_the_remote_has_elsewhere_is_refused_in_gits_words() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let ours = clone_of(&remote);
    // The remote gets its own 1.4.0 after the clone.
    let theirs = clone_of(&remote);
    theirs.git(&["tag", "-a", "-m", "theirs", "1.4.0"]);
    theirs.git(&["push", "-q", "origin", "refs/tags/1.4.0"]);
    let on_remote = remote.git(&["rev-parse", "refs/tags/1.4.0"]);

    ours.write("b.txt", b"b\n");
    ours.commit("ours");
    let (writer, _) = ours.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();
    let err = writer
        .push_tag(None, "1.4.0", ignore(), &never)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        err.message.starts_with("The remote refused tag 1.4.0:"),
        "{err:?}"
    );
    assert_eq!(err.message, "The remote refused tag 1.4.0: already exists");
    assert!(err.detail.is_some_and(|d| !d.is_empty()));
    assert_eq!(remote.git(&["rev-parse", "refs/tags/1.4.0"]), on_remote);
    // A push that failed leaves undo alone: nothing to undo, and nothing waits on it.
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::NothingToUndo)
    );
    assert!(
        !matches!(writer.steps().target, UndoTarget::Blocked { .. }),
        "{:?}",
        writer.steps().target
    );
}

#[tokio::test(flavor = "current_thread")]
async fn pushing_a_tag_needs_a_remote_and_a_tag() {
    let never = CancelToken::new();
    // No remote.
    let repo = one_commit();
    repo.git(&["tag", "-a", "-m", "Release", "1.4.0"]);
    let (writer, oplog) = repo.writer();
    let err = writer
        .push_tag(None, "1.4.0", ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, "There is no remote to push to. Add a remote first.");
    assert!(!oplog.list().iter().any(|e| e.command.contains(" push ")));

    // No such tag, or a name that is not a tag name.
    let remote = remote_with_commit();
    let ours = clone_of(&remote);
    let (writer, oplog) = ours.writer();
    let err = writer
        .push_tag(None, "9.9.9", ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, "There is no tag named “9.9.9”.");
    let err = writer
        .push_tag(None, "-x", ignore(), &never)
        .await
        .unwrap_err();
    assert_refused(&err, "“-x” is not a valid tag name.");
    assert!(oplog.list().is_empty(), "{:?}", oplog.list());
    let titles: Vec<String> = writer.steps().steps.into_iter().map(|s| s.title).collect();
    assert_eq!(titles, ["Push a tag", "Push tag 9.9.9"]);
    assert!(!has_ref(&remote, "refs/tags/9.9.9"));
}

/// The message the tag `name` of `repo` holds, as stored (after its header).
fn stored_message(repo: &TestRepo, name: &str) -> String {
    let object = String::from_utf8(repo.git_bytes(&["cat-file", "tag", name])).unwrap();
    let (_, message) = object.split_once("\n\n").expect("a tag message");
    message.to_string()
}

#[tokio::test(flavor = "current_thread")]
async fn a_tag_says_what_was_written_with_only_surrounding_blank_space_gone() {
    let repo = one_commit();
    let (writer, _) = repo.writer();
    writer
        .tag_create("1.4.0", "refs/heads/main", "#42 fixed\nRelease 1.4.0\n\n\n")
        .await
        .unwrap();
    assert_eq!(stored_message(&repo, "1.4.0"), "#42 fixed\nRelease 1.4.0\n");
    writer
        .tag_create("1.5.0", "refs/heads/main", "# only")
        .await
        .unwrap();
    assert_eq!(stored_message(&repo, "1.5.0"), "# only\n");
    let err = writer
        .tag_create("1.6.0", "refs/heads/main", " \n  \n")
        .await
        .unwrap_err();
    assert_refused(&err, "A tag needs a message.");
    assert!(!has_ref(&repo, "refs/tags/1.6.0"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_tag_whose_target_is_a_tag_is_put_on_that_tags_commit() {
    let repo = one_commit();
    let main = repo.git(&["rev-parse", "main"]);
    repo.git(&["tag", "-a", "-m", "old", "1.3.0"]);
    let (writer, _) = repo.writer();
    writer
        .tag_create("1.4.0", "refs/tags/1.3.0", "Release 1.4.0")
        .await
        .unwrap();
    let object = repo.git(&["cat-file", "-p", "1.4.0"]);
    assert!(object.contains("\ntype commit\n"), "{object}");
    assert!(object.starts_with(&format!("object {main}\n")), "{object}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_tag_named_with_a_plus_is_pushed_alone() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let ours = clone_of(&remote);
    ours.git(&["tag", "-a", "-m", "plus", "v+1"]);
    ours.git(&["tag", "-a", "-m", "other", "v1"]);
    let before = all_refs(&remote);
    let (writer, _) = ours.writer();
    writer
        .push_tag(None, "v+1", ignore(), &never)
        .await
        .unwrap();
    let object = ours.git(&["rev-parse", "refs/tags/v+1"]);
    let mut expected: Vec<String> = before.lines().map(String::from).collect();
    expected.push(format!("refs/tags/v+1 {object}"));
    expected.sort();
    let mut after: Vec<String> = all_refs(&remote).lines().map(String::from).collect();
    after.sort();
    assert_eq!(after, expected);
}

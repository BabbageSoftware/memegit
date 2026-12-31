//! The active remote: which remote it is (the references read and `home_remote` must
//! agree), choosing it as a step and undoing that, and Fetch, Push and Pull, which follow
//! each branch's upstream whatever remote is active (remotes design). Remotes are local
//! bare repositories over `file://`, or addresses never contacted.

use crate::common::{TestRepo, newest, undo_newest};
use perseus_core::oplog::OpLog;
use perseus_core::read::refs;
use perseus_core::read::upstream::{Upstream, home_remote};
use perseus_core::steps::{CannotUndo, StepKind, UndoState};
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops::{ForcedPush, PullMode, PushTarget, PushTo};
use perseus_core::write::{CancelToken, OpOutcome};
use perseus_core::{CoreError, ErrorKind};

const KEY: &str = "perseus.activeRemote";

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

/// The key in the repository's own configuration; `None` when unset.
fn key(repo: &TestRepo) -> Option<String> {
    repo.try_git(&["config", "--local", "--get", KEY])
        .then(|| repo.git(&["config", "--local", "--get", KEY]))
}

/// Writes `value` into the key by hand, as a person could.
fn set_key(repo: &TestRepo, value: &str) {
    repo.git(&["config", "--local", "--replace-all", "--", KEY, value]);
}

/// The active remote as the references read says it.
fn active(repo: &TestRepo) -> Option<String> {
    refs::list(&repo.repo()).unwrap().active_remote
}

/// The active remote as the references read says it, checked against `home_remote` with
/// no branch (which must agree): the remote a first push and pull requests default to.
async fn active_both(repo: &TestRepo) -> Option<String> {
    let read = active(repo);
    assert_eq!(
        home_remote(&repo.repo(), None).unwrap(),
        read,
        "home_remote and read"
    );
    read
}

/// A repository with one commit on `main` and remotes `names` at addresses never contacted.
fn with_remotes(names: &[&str]) -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    for name in names {
        repo.git(&[
            "config",
            &format!("remote.{name}.url"),
            &format!("https://github.com/o/{name}.git"),
        ]);
    }
    repo
}

fn logged(oplog: &OpLog) -> String {
    oplog
        .list()
        .iter()
        .map(|e| format!("{}\n{}\n", e.command, e.output))
        .collect()
}

fn last_command(oplog: &OpLog, needle: &str) -> String {
    oplog
        .list()
        .into_iter()
        .rev()
        .map(|e| e.command)
        .find(|c| c.contains(needle))
        .unwrap_or_else(|| panic!("no command with {needle:?}"))
}

fn assert_refused(err: &CoreError, message: &str) {
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(err.message, message);
}

fn has_ref(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&["rev-parse", "--verify", "--quiet", name])
}

fn rev(repo: &TestRepo, name: &str) -> String {
    repo.git(&["rev-parse", name])
}

/// The forced push the person confirmed for `target`: its lease, remote, branch and
/// source.
fn confirmed(target: &PushTarget) -> ForcedPush {
    ForcedPush {
        lease: target.tracking_oid.clone().expect("a copy to lease on"),
        remote: target.remote.clone(),
        branch: target.branch.clone(),
        source: target.source.clone(),
        source_oid: target.source_oid.clone(),
    }
}

// ---- which remote is active ----

#[tokio::test(flavor = "current_thread")]
async fn the_chosen_remote_is_active_while_it_is_configured() {
    let repo = with_remotes(&["a", "origin", "z"]);
    assert_eq!(active_both(&repo).await.as_deref(), Some("origin"));
    set_key(&repo, "z");
    assert_eq!(active_both(&repo).await.as_deref(), Some("z"));
    set_key(&repo, "a");
    assert_eq!(active_both(&repo).await.as_deref(), Some("a"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_chosen_remote_that_was_removed_falls_back_to_origin_then_the_first_by_name() {
    let repo = with_remotes(&["origin", "b", "a", "Z"]);
    set_key(&repo, "gone");
    assert_eq!(active_both(&repo).await.as_deref(), Some("origin"));
    repo.git(&["remote", "remove", "origin"]);
    // Byte order: `Z` before `a`.
    assert_eq!(active_both(&repo).await.as_deref(), Some("Z"));
    repo.git(&["remote", "remove", "Z"]);
    assert_eq!(active_both(&repo).await.as_deref(), Some("a"));
}

#[tokio::test(flavor = "current_thread")]
async fn no_remotes_no_active_remote() {
    let repo = with_remotes(&[]);
    assert_eq!(active_both(&repo).await, None);
    set_key(&repo, "origin");
    assert_eq!(active_both(&repo).await, None);
}

#[tokio::test(flavor = "current_thread")]
async fn only_the_repositorys_own_setting_counts() {
    let repo = with_remotes(&["origin", "other"]);
    // Git's processes see the test's global file (the in-process read: its own binary,
    // `active_remote_global.rs`).
    repo.git(&["config", "--global", KEY, "other"]);
    assert_eq!(active_both(&repo).await.as_deref(), Some("origin"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_bad_value_falls_back_and_nothing_of_it_reaches_git() {
    let remote = TestRepo::new_bare();
    let local = TestRepo::clone_from(&remote);
    local.write("a.txt", b"base\n");
    local.commit("base");
    local.git(&["push", "-q", "-u", "origin", "main"]);
    // A remote whose name starts with `-` is configured, but never active; `b` is what
    // the values below look like.
    local.git(&["config", "remote.-x.url", "https://github.com/o/x.git"]);
    local.git(&["config", "remote.b.url", "https://github.com/o/b.git"]);
    for value in ["-x", "", "b\n", " b", "B", "-", "--all"] {
        set_key(&local, value);
        assert_eq!(
            active_both(&local).await.as_deref(),
            Some("origin"),
            "{value:?}"
        );
        let (writer, oplog) = local.writer();
        writer
            .fetch_remote(None, "origin", ignore(), &CancelToken::new())
            .await
            .unwrap();
        assert!(
            last_command(&oplog, " fetch ").ends_with(" fetch --prune --progress -- origin"),
            "{value:?}: {}",
            logged(&oplog)
        );
        writer
            .push(None, None, None, None, ignore(), &CancelToken::new())
            .await
            .unwrap();
        assert!(
            last_command(&oplog, " push ").ends_with(
                " push --progress --porcelain --no-follow-tags -- origin \
                 refs/heads/main:refs/heads/main"
            ),
            "{value:?}: {}",
            logged(&oplog)
        );
    }
    // With no `origin`, the first by name (byte order) that does not start with `-`.
    local.git(&["remote", "remove", "origin"]);
    set_key(&local, "-x");
    assert_eq!(active_both(&local).await.as_deref(), Some("b"));
}

// ---- choosing it ----

#[tokio::test(flavor = "current_thread")]
async fn making_a_remote_active_writes_the_key_as_a_step() {
    let repo = with_remotes(&["origin", "upstream"]);
    let (writer, oplog) = repo.writer();
    writer.remote_set_active("upstream").await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("upstream"));
    assert_eq!(active(&repo).as_deref(), Some("upstream"));
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteSetActive);
    assert_eq!(step.title, "Make upstream the active remote");
    assert!(step.ok);
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_eq!(
        step.main_command.as_deref(),
        Some("git config --local --replace-all -- perseus.activeRemote upstream")
    );
    // Several values written by hand are replaced by the one.
    repo.git(&["config", "--local", "--add", KEY, "origin"]);
    writer.remote_set_active("origin").await.unwrap();
    assert_eq!(repo.git(&["config", "--local", "--get-all", KEY]), "origin");
    assert!(!logged(&oplog).contains("fetch"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_name_that_is_not_a_remote_is_refused_and_nothing_changes() {
    let repo = with_remotes(&["origin", "Upstream"]);
    // Configured, but starting with `-`: never passed to Git.
    repo.git(&["config", "remote.-x.url", "https://github.com/o/x.git"]);
    let long = "a".repeat(41);
    let cases: Vec<(&str, String)> = vec![
        ("nope", r#"There is no remote named "nope"."#.into()),
        (
            "-x",
            r#"The remote "-x" cannot be used: its name starts with "-"."#.into(),
        ),
        ("-y", r#"There is no remote named "-y"."#.into()),
        ("", r#"There is no remote named ""."#.into()),
        ("upstream", r#"There is no remote named "upstream"."#.into()),
        ("origin ", "There is no remote with that name.".into()),
        ("a\"b", r#"There is no remote named "a\"b"."#.into()),
        (long.as_str(), "There is no remote with that name.".into()),
        (
            "o\u{202e}x",
            r#"There is no remote named "o\u{202e}x"."#.into(),
        ),
    ];
    for (name, message) in cases {
        let (writer, oplog) = repo.writer();
        let err = writer.remote_set_active(name).await.unwrap_err();
        assert_refused(&err, &message);
        assert_eq!(key(&repo), None, "{name:?}");
        assert!(
            oplog.list().iter().all(|e| !e.command.contains(" config")),
            "{name:?}: {}",
            logged(&oplog)
        );
        let step = newest(&writer);
        assert_eq!(step.kind, StepKind::RemoteSetActive);
        assert!(!step.ok);
        assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_token_shaped_name_reaches_no_log_no_step_and_no_error() {
    let repo = with_remotes(&["origin"]);
    let secrets = ["ghp_abc", "u:p", "s3cret"];
    for name in [
        "https://ghp_abc@github.com/o/r",
        "https://u:p@github.com/o/r",
        "ssh://git:s3cret@github.com/o/r",
        "git@github.com:o/r@s3cret",
    ] {
        let (writer, oplog) = repo.writer();
        let err = writer.remote_set_active(name).await.unwrap_err();
        assert_refused(&err, "There is no remote with that name.");
        let step = newest(&writer);
        assert_eq!(step.title, "Change the active remote", "{name}");
        let shown = format!(
            "{}\n{}\n{}\n{:?}",
            err.message,
            err.detail.as_deref().unwrap_or(""),
            logged(&oplog),
            writer.steps()
        );
        assert!(!shown.contains(name), "{name} in {shown}");
        for secret in secrets {
            assert!(!shown.contains(secret), "{name}: {secret} in {shown}");
        }
        assert_eq!(key(&repo), None);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_configured_remote_whose_name_could_hold_a_secret_is_logged_by_its_key_only() {
    // Configured by hand (Git's `remote add` refuses neither): names a secret could hide in.
    let names = ["team/ghp_abc123", "u:s3cret", "x\ttoken s3cret"];
    let repo = with_remotes(&["origin"]);
    for name in names {
        repo.git(&[
            "config",
            &format!("remote.{name}.url"),
            "https://github.com/o/r.git",
        ]);
    }
    for name in names {
        let (writer, oplog) = repo.writer();
        writer.remote_set_active(name).await.unwrap();
        assert_eq!(key(&repo).as_deref(), Some(name));
        let step = newest(&writer);
        assert!(step.ok, "{name}");
        assert_eq!(
            step.main_command.as_deref(),
            Some("git config --local --replace-all -- perseus.activeRemote <name>"),
            "{name}"
        );
        // The write (`git remote`'s own listing names every configured remote, as it does
        // in every step that lists them).
        let written: String = oplog
            .list()
            .iter()
            .filter(|e| e.command.contains(" config "))
            .map(|e| format!("{}\n{}\n", e.command, e.output))
            .collect();
        let shown = format!("{written}\n{:?}", writer.steps());
        assert!(!shown.contains(name), "{name} in {shown}");
        for secret in ["ghp_abc123", "s3cret"] {
            assert!(!shown.contains(secret), "{name}: {secret} in {shown}");
        }
    }
}

/// No remote name is registered as a secret: with hand-written remotes named `/`, `-`,
/// `HEAD` and `git@`, no text of the log is masked for them, and a later log line holding
/// an address with a password is logged without it by the usual pass.
#[tokio::test(flavor = "current_thread")]
async fn no_hand_written_remote_name_is_registered_as_a_secret() {
    let repo = with_remotes(&["origin"]);
    for name in ["/", "-", "HEAD", "git@"] {
        repo.git(&[
            "config",
            &format!("remote.{name}.url"),
            "https://github.com/o/r.git",
        ]);
    }
    let (writer, oplog) = repo.writer();
    writer.remote_set_active("origin").await.unwrap();
    let listing = oplog
        .list()
        .into_iter()
        .find(|e| e.command == "git remote")
        .expect("git remote ran");
    for name in ["-", "HEAD", "git@"] {
        assert!(
            listing.output.lines().any(|l| l == name),
            "{name:?} in {:?}",
            listing.output
        );
    }
    let plain = "- HEAD / git@";
    assert_eq!(oplog.redact(plain), plain, "nothing registered");
    writer
        .run(perseus_core::write::GitCmd::new([
            "config",
            "--local",
            "perseus.test",
            "https://u:pass@host/r",
        ]))
        .await
        .unwrap();
    let written = last_command(&oplog, " config ");
    assert_eq!(
        written,
        "git config --local perseus.test https://[…]@host/r"
    );
}

/// A remote named by hand in an address's form shows in the log as Git prints it, its
/// user and password stripped by the pass every log line goes through.
#[tokio::test(flavor = "current_thread")]
async fn a_remote_named_like_an_address_shows_without_its_credentials() {
    let repo = with_remotes(&["origin"]);
    repo.git(&[
        "config",
        "remote.https://u:s3cret@host/r.url",
        "https://github.com/o/r.git",
    ]);
    let (writer, oplog) = repo.writer();
    writer.remote_set_active("origin").await.unwrap();
    let listing = oplog
        .list()
        .into_iter()
        .find(|e| e.command == "git remote")
        .expect("git remote ran");
    assert!(
        listing.output.lines().any(|l| l == "https://[…]@host/r"),
        "{:?}",
        listing.output
    );
    let shown = format!("{:?}", oplog.list());
    assert!(!shown.contains("s3cret"), "{shown}");
}

#[tokio::test(flavor = "current_thread")]
async fn an_add_that_keeps_a_hand_configured_active_remote_logs_the_key_only() {
    let repo = with_remotes(&[]);
    repo.git(&[
        "config",
        "remote.team/ghp_abc123.url",
        "https://github.com/o/r.git",
    ]);
    let (writer, oplog) = repo.writer();
    // `origin` would be active after the add: the remote active before is written.
    writer
        .remote_add("origin", "https://github.com/o/origin.git")
        .await
        .unwrap();
    assert_eq!(key(&repo).as_deref(), Some("team/ghp_abc123"));
    let written = last_command(&oplog, " config ");
    assert_eq!(
        written,
        "git config --local --replace-all -- perseus.activeRemote <name>"
    );
}

// ---- undoing the choice ----

#[tokio::test(flavor = "current_thread")]
async fn undo_restores_no_choice_and_the_earlier_choice() {
    let repo = with_remotes(&["a", "b", "origin"]);
    let (writer, oplog) = repo.writer();
    writer.remote_set_active("a").await.unwrap();
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.commands,
        ["git config --local --unset-all -- perseus.activeRemote"]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo), None);
    assert_eq!(active(&repo).as_deref(), Some("origin"));

    writer.remote_set_active("a").await.unwrap();
    writer.remote_set_active("b").await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("a"));
    assert!(
        last_command(&oplog, " config ")
            .ends_with("config --local --replace-all -- perseus.activeRemote a")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_is_refused_once_the_key_was_changed_by_hand() {
    let repo = with_remotes(&["a", "b", "origin"]);
    let (writer, _) = repo.writer();
    writer.remote_set_active("a").await.unwrap();
    for (by_hand, expected) in [(Some("b"), Some("b")), (None, None)] {
        match by_hand {
            Some(value) => set_key(&repo, value),
            None => {
                repo.git(&["config", "--local", "--unset-all", KEY]);
            }
        }
        let plan = writer.undo_plan().await.unwrap();
        assert_eq!(
            plan.refusal.as_deref(),
            Some(
                "The active remote was changed since this step (perseus.activeRemote in this \
                 repository's settings); undoing it would lose that change."
            ),
            "{by_hand:?}"
        );
        assert!(undo_newest(&writer).await.is_err());
        assert_eq!(key(&repo).as_deref(), expected);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn undo_is_refused_once_the_chosen_remote_was_removed() {
    let repo = with_remotes(&["a", "origin"]);
    let (writer, _) = repo.writer();
    writer.remote_set_active("a").await.unwrap();
    repo.git(&["config", "--remove-section", "remote.a"]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("There is no remote named a now; it is no longer the active remote.")
    );
    assert!(undo_newest(&writer).await.is_err());
    assert_eq!(key(&repo).as_deref(), Some("a"));
}

#[tokio::test(flavor = "current_thread")]
async fn undo_is_refused_once_the_earlier_remote_was_removed() {
    let repo = with_remotes(&["a", "b", "origin"]);
    let (writer, oplog) = repo.writer();
    writer.remote_set_active("a").await.unwrap();
    writer.remote_set_active("b").await.unwrap();
    repo.git(&["config", "--remove-section", "remote.a"]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("There is no remote named a now; it cannot be the active remote again.")
    );
    let before = oplog.list().len();
    assert!(undo_newest(&writer).await.is_err());
    assert_eq!(key(&repo).as_deref(), Some("b"));
    assert!(
        oplog.list()[before..]
            .iter()
            .all(|e| !e.command.contains(" config "))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_earlier_value_outside_the_name_rule_is_not_kept_and_the_step_is_not_undone() {
    let repo = with_remotes(&["a", "origin"]);
    for earlier in ["https://ghp_abc@github.com/o/r", "-x"] {
        set_key(&repo, earlier);
        let (writer, oplog) = repo.writer();
        writer.remote_set_active("a").await.unwrap();
        let plan = writer.undo_plan().await.unwrap();
        assert!(plan.refusal.is_some(), "{earlier:?}: {plan:?}");
        assert!(undo_newest(&writer).await.is_err());
        assert_eq!(key(&repo).as_deref(), Some("a"));
        let shown = format!("{}\n{:?}\n{plan:?}", logged(&oplog), writer.steps());
        assert!(!shown.contains("ghp_abc"), "{shown}");
    }
}

// ---- the key of the app before its rename ----

/// The key memegit (the app's name up to 0.2.5) wrote: read when the app's own is absent.
const OLD_KEY: &str = "memegit.activeRemote";

/// The old key in the repository's own configuration; `None` when unset.
fn old_key(repo: &TestRepo) -> Option<String> {
    repo.try_git(&["config", "--local", "--get", OLD_KEY])
        .then(|| repo.git(&["config", "--local", "--get", OLD_KEY]))
}

#[tokio::test(flavor = "current_thread")]
async fn the_old_key_is_read_only_while_the_new_one_is_absent() {
    let repo = with_remotes(&["a", "b", "origin"]);
    repo.git(&["config", "--local", OLD_KEY, "a"]);
    assert_eq!(active_both(&repo).await.as_deref(), Some("a"));
    // The new key wins, even when it names no configured remote: it is not absent.
    set_key(&repo, "b");
    assert_eq!(active_both(&repo).await.as_deref(), Some("b"));
    set_key(&repo, "gone");
    assert_eq!(active_both(&repo).await.as_deref(), Some("origin"));
    repo.git(&["config", "--local", "--unset-all", KEY]);
    assert_eq!(active_both(&repo).await.as_deref(), Some("a"));
    // A global value of the old key: `active_remote_global.rs`.
}

#[tokio::test(flavor = "current_thread")]
async fn the_old_key_is_checked_as_the_new_one_and_nothing_of_it_reaches_git() {
    let repo = with_remotes(&["origin", "b"]);
    repo.git(&["config", "remote.-x.url", "https://github.com/o/x.git"]);
    for value in [
        "-x",
        "",
        "b\n",
        " b",
        "B",
        "-",
        "--all",
        "gone",
        "https://ghp_abc@github.com/o/r",
    ] {
        repo.git(&["config", "--local", "--replace-all", "--", OLD_KEY, value]);
        assert_eq!(
            active_both(&repo).await.as_deref(),
            Some("origin"),
            "{value:?}"
        );
        let before = old_key(&repo);
        let (writer, oplog) = repo.writer();
        writer.remote_set_active("b").await.unwrap();
        undo_newest(&writer).await.unwrap();
        let shown = format!("{}\n{:?}", logged(&oplog), writer.steps());
        assert!(!shown.contains("ghp_abc"), "{shown}");
        assert!(!shown.contains(OLD_KEY), "{value:?}: {shown}");
        assert_eq!(old_key(&repo), before, "{value:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn writing_the_new_key_leaves_the_old_one_and_undo_falls_back_to_it() {
    let repo = with_remotes(&["a", "b", "origin"]);
    repo.git(&["config", "--local", OLD_KEY, "a"]);
    let (writer, _oplog) = repo.writer();
    writer.remote_set_active("b").await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("b"));
    assert_eq!(old_key(&repo).as_deref(), Some("a"));
    assert_eq!(active_both(&repo).await.as_deref(), Some("b"));
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo), None);
    assert_eq!(old_key(&repo).as_deref(), Some("a"));
    assert_eq!(active_both(&repo).await.as_deref(), Some("a"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_rename_of_the_remote_the_old_key_names_writes_the_new_key_only() {
    let repo = with_remotes(&["a", "origin"]);
    repo.git(&["config", "--local", OLD_KEY, "a"]);
    let (writer, _oplog) = repo.writer();
    writer.remote_rename("a", "c").await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("c"));
    assert_eq!(old_key(&repo).as_deref(), Some("a"));
    assert_eq!(active_both(&repo).await.as_deref(), Some("c"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_removal_of_the_remote_the_old_key_names_touches_neither_key() {
    let repo = with_remotes(&["a", "origin"]);
    repo.git(&["config", "--local", OLD_KEY, "a"]);
    let seen = perseus_core::write::remote_manage::look(&repo.repo(), "a").unwrap();
    let (writer, oplog) = repo.writer();
    writer.remote_remove("a", &seen).await.unwrap();
    assert!(
        oplog.list().iter().all(|e| !e.command.contains(" config")),
        "{}",
        logged(&oplog)
    );
    assert_eq!(key(&repo), None);
    assert_eq!(old_key(&repo).as_deref(), Some("a"));
    assert_eq!(active_both(&repo).await.as_deref(), Some("origin"));
}

// ---- fetch ----

/// `origin` (a bare remote with one commit on `main`), `fork` (a bare remote with the same
/// `main`), and a clone of `origin` that has `fork` too, fetched, `main` tracking
/// `origin/main`.
fn two_remotes() -> (TestRepo, TestRepo, TestRepo) {
    let origin = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&origin);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    let fork = TestRepo::new_bare();
    seed.git(&["push", "-q", &fork.url(), "main"]);
    let local = TestRepo::clone_from(&origin);
    local.git(&["remote", "add", "fork", &fork.url()]);
    local.git(&["fetch", "-q", "fork"]);
    (origin, fork, local)
}

/// A new commit on `branch` of `remote` (made in a clone), its id.
fn advance(remote: &TestRepo, branch: &str, file: &str) -> String {
    let other = TestRepo::clone_from(remote);
    if !has_ref(&other, &format!("refs/remotes/origin/{branch}")) {
        other.git(&["switch", "-q", "-c", branch]);
    } else if branch != "main" {
        other.git(&["switch", "-q", branch]);
    }
    other.write(file, b"new\n");
    let id = other.commit(file);
    other.git(&["push", "-q", "origin", branch]);
    id
}

/// Changed on purpose (remotes design): Fetch is every remote, one run each, whatever
/// remote is active; `fetch_remote` is one.
#[tokio::test(flavor = "current_thread")]
async fn fetch_all_fetches_every_remote_and_fetch_remote_one_whatever_is_active() {
    let (origin, fork, local) = two_remotes();
    let (writer, oplog) = local.writer();
    writer.remote_set_active("fork").await.unwrap();
    let origin_was = rev(&local, "refs/remotes/origin/main");
    let on_origin = advance(&origin, "main", "o.txt");
    let on_fork = advance(&fork, "main", "f.txt");

    writer
        .fetch_remote(None, "fork", ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&local, "refs/remotes/fork/main"), on_fork);
    assert_eq!(rev(&local, "refs/remotes/origin/main"), origin_was);
    assert!(
        last_command(&oplog, " fetch ").ends_with(
            "-c protocol.ext.allow=never -c protocol.fd.allow=never fetch --prune --progress \
             -- fork"
        ),
        "{}",
        logged(&oplog)
    );

    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&local, "refs/remotes/origin/main"), on_origin);
    let fetches: Vec<String> = oplog
        .list()
        .into_iter()
        .map(|e| e.command)
        .filter(|c| c.contains(" fetch "))
        .collect();
    assert_eq!(fetches.len(), 3, "{fetches:?}");
    // In the order `git remote` lists them.
    assert!(fetches[1].ends_with(" fetch --prune --progress -- fork"));
    assert!(fetches[2].ends_with(" fetch --prune --progress -- origin"));
    let steps = writer.steps().steps;
    assert_eq!(steps[0].kind, StepKind::Fetch);
    assert_eq!(steps[0].title, "Fetch all remotes");
    assert_eq!(steps[1].kind, StepKind::Fetch);
    assert_eq!(steps[1].title, "Fetch fork");
}

#[tokio::test(flavor = "current_thread")]
async fn fetch_all_with_no_remotes_does_nothing() {
    let repo = with_remotes(&[]);
    let (writer, oplog) = repo.writer();
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(oplog.list().iter().all(|e| !e.command.contains(" fetch ")));
}

// ---- push ----

/// Changed on purpose (remotes design): a push follows the upstream; the active remote no
/// longer overrides it.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_pushes_to_its_upstream_whatever_remote_is_active() {
    let (origin, fork, local) = two_remotes();
    let (writer, oplog) = local.writer();
    writer.remote_set_active("fork").await.unwrap();
    local.write("m.txt", b"m\n");
    let tip = local.commit("mine");
    let fork_main = rev(&fork, "refs/heads/main");

    let target = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(target.remote, "origin");
    assert_eq!(target.branch, "main");
    assert_eq!(target.tracking, "origin/main");
    assert!(!target.sets_upstream);

    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&origin, "refs/heads/main"), tip);
    assert_eq!(rev(&fork, "refs/heads/main"), fork_main);
    assert!(
        last_command(&oplog, " push ").ends_with(
            " push --progress --porcelain --no-follow-tags -- origin \
             refs/heads/main:refs/heads/main"
        ),
        "{}",
        logged(&oplog)
    );
    assert_eq!(local.git(&["config", "branch.main.remote"]), "origin");
}

// ---- pull ----

/// Changed on purpose (remotes design): a pull fetches the upstream's remote and merges its
/// branch, whatever remote is active; the settings stay.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_pulls_from_its_upstream_whatever_remote_is_active() {
    let (origin, fork, local) = two_remotes();
    let new = advance(&origin, "main", "o.txt");
    advance(&fork, "main", "f.txt");
    let (writer, oplog) = local.writer();
    writer.remote_set_active("fork").await.unwrap();
    let outcome = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    assert_eq!(rev(&local, "HEAD"), new);
    assert!(
        last_command(&oplog, " fetch ").ends_with(" fetch --prune --progress -- origin"),
        "{}",
        logged(&oplog)
    );
    assert!(!logged(&oplog).contains("-- fork"), "{}", logged(&oplog));
    assert_eq!(local.git(&["config", "branch.main.remote"]), "origin");
}

// ---- a token in the key ----

#[tokio::test(flavor = "current_thread")]
async fn a_token_in_the_key_reaches_no_log_line_no_step_and_no_error() {
    // A name-shaped token, and an address with one in it.
    for token in ["ghp_SECRETTOKEN123", "https://ghp_x@github.com/o/r"] {
        let (_origin, _fork, local) = two_remotes();
        let (writer, oplog) = local.writer();
        let mut shown = String::new();
        let mut note = |r: Result<(), CoreError>| {
            if let Err(e) = r {
                shown.push_str(&format!("{}\n{:?}\n", e.message, e.detail));
            }
        };
        set_key(&local, token);
        note(writer.fetch_all(None, ignore(), &CancelToken::new()).await);
        note(writer.fetch_all(None, ignore(), &CancelToken::new()).await);
        note(
            writer
                .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
                .await
                .map(|_| ()),
        );
        note(
            writer
                .push_target(None, None, &CancelToken::new())
                .await
                .map(|_| ()),
        );
        note(
            writer
                .push(None, None, None, None, ignore(), &CancelToken::new())
                .await
                .map(|_| ()),
        );
        // A choice made over the token, its undo refused (the token was not kept), and a
        // choice made over that undone with the token back by hand.
        note(writer.remote_set_active("fork").await);
        let plan = writer.undo_plan().await.unwrap();
        note(undo_newest(&writer).await.map(|_| ()));
        writer.remote_set_active("origin").await.unwrap();
        set_key(&local, token);
        let plan_after_hand_change = writer.undo_plan().await.unwrap();
        note(undo_newest(&writer).await.map(|_| ()));
        // Every step's records, before and after.
        let steps = writer.steps();
        let records: String = steps
            .steps
            .iter()
            .map(|s| writer.step_records(s.number).expect("a kept step"))
            .collect();
        assert!(records.contains("active_remote"), "{records}");
        let all = format!(
            "{shown}\n{}\n{steps:?}\n{plan:?}\n{plan_after_hand_change:?}\n{records}",
            logged(&oplog),
        );
        assert!(!all.contains(token), "{token:?}: {all}");
        assert!(!all.contains("ghp_"), "{token:?}: {all}");
    }
}

// ---- an upstream that is configured but does not resolve ----

/// The repository's own `branch.main.*` settings, as Git lists them.
fn main_settings(repo: &TestRepo) -> String {
    repo.git(&["config", "--local", "--get-regexp", r"^branch\.main\."])
}

/// Where the push dialog says `main` goes: `origin`'s `main`, the upstream not set.
fn to_origin_main() -> PushTo {
    PushTo {
        remote: "origin".into(),
        name: "main".into(),
        set_upstream: false,
    }
}

/// Changed on purpose (remotes design): with `branch.main.*` set by `configure` to an
/// upstream that does not validate, `main` has none. Push without a destination and Pull
/// are refused before Git runs; the references read says the same; a push where the dialog
/// says goes there without `--set-upstream`; and the settings are unchanged, byte for byte.
async fn push_keeps_the_upstream(configure: impl Fn(&TestRepo, &TestRepo)) {
    let (origin, fork, local) = two_remotes();
    configure(&local, &fork);
    local.write("m.txt", b"m\n");
    let tip = local.commit("mine");
    let before = main_settings(&local);
    let (writer, oplog) = local.writer();
    let refs = refs::list(&local.repo()).unwrap();
    let main = refs.locals.iter().find(|b| b.name == "main").unwrap();
    assert!(main.upstream_configured, "{before}");
    assert_eq!(main.upstream_kind, None, "{before}");

    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Choose where to push it.");
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.command.contains(" push ") && !e.command.contains(" fetch ")),
        "{}",
        logged(&oplog)
    );

    let to = to_origin_main();
    let target = writer
        .push_target(None, Some(&to), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "main")
    );
    assert!(!target.sets_upstream, "{before}");
    writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&origin, "refs/heads/main"), tip);
    let push = last_command(&oplog, " push ");
    assert!(
        push.ends_with(
            " push --progress --porcelain --no-follow-tags -- origin \
             refs/heads/main:refs/heads/main"
        ),
        "{push}"
    );
    assert_eq!(main_settings(&local), before);
}

#[tokio::test(flavor = "current_thread")]
async fn an_upstream_on_a_remote_that_is_gone_is_kept() {
    push_keeps_the_upstream(|local, _| {
        local.git(&["config", "branch.main.remote", "gone"]);
    })
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn an_upstream_given_as_an_address_is_kept() {
    push_keeps_the_upstream(|local, fork| {
        local.git(&["config", "branch.main.remote", &fork.url()]);
    })
    .await;
}

/// A listed remote whose fetch refspec does not cover the branch is still the upstream:
/// the push goes there.
#[tokio::test(flavor = "current_thread")]
async fn an_upstream_the_fetch_refspec_does_not_cover_is_pushed_to() {
    let (origin, fork, local) = two_remotes();
    local.git(&["remote", "add", "-t", "other", "narrow", &fork.url()]);
    local.git(&["config", "branch.main.remote", "narrow"]);
    local.write("m.txt", b"m\n");
    let tip = local.commit("mine");
    let before = main_settings(&local);
    let origin_main = rev(&origin, "refs/heads/main");
    let refs = refs::list(&local.repo()).unwrap();
    let main = refs.locals.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(
        main.upstream_kind,
        Some(Upstream::Remote {
            remote: "narrow".into(),
            branch: "main".into()
        })
    );
    let (writer, oplog) = local.writer();
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&fork, "refs/heads/main"), tip);
    assert_eq!(rev(&origin, "refs/heads/main"), origin_main);
    assert!(
        last_command(&oplog, " push ").ends_with(" -- narrow refs/heads/main:refs/heads/main"),
        "{}",
        logged(&oplog)
    );
    assert_eq!(main_settings(&local), before);
}

#[tokio::test(flavor = "current_thread")]
async fn half_an_upstream_counts_as_configured() {
    // Only `merge`, or only `remote`: a push sets neither (it would rewrite the other).
    push_keeps_the_upstream(|local, _| {
        local.git(&["config", "--unset", "branch.main.remote"]);
    })
    .await;
    push_keeps_the_upstream(|local, _| {
        local.git(&["config", "--unset", "branch.main.merge"]);
    })
    .await;
}

// ---- a branch with no commits yet ----

/// A bare remote with `main` (one commit) and `other` (one more); their ids.
fn remote_with_main_and_other() -> (TestRepo, String, String) {
    let remote = TestRepo::new_bare();
    let theirs = TestRepo::clone_from(&remote);
    theirs.write("a.txt", b"first\n");
    let first = theirs.commit("first");
    theirs.git(&["push", "-q", "origin", "main"]);
    theirs.git(&["switch", "-q", "-c", "other"]);
    theirs.write("b.txt", b"other\n");
    let other = theirs.commit("other");
    theirs.git(&["push", "-q", "origin", "other"]);
    (remote, first, other)
}

/// A branch with no commits follows the rule of any other: its upstream's remote fetched
/// and its branch taken, whatever remote is active; no upstream, no pull.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_with_no_commits_yet_pulls_as_any_other_once_it_has_an_upstream() {
    let (remote, _first, other) = remote_with_main_and_other();

    // A valid upstream.
    let ours = TestRepo::new();
    ours.git(&["remote", "add", "origin", &remote.url()]);
    ours.git(&["config", "branch.main.remote", "origin"]);
    ours.git(&["config", "branch.main.merge", "refs/heads/other"]);
    let (writer, oplog) = ours.writer();
    let outcome = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    assert_eq!(rev(&ours, "main"), other);
    assert!(last_command(&oplog, " fetch ").ends_with(" fetch --prune --progress -- origin"));

    // Changed on purpose (remotes design): the active remote no longer overrides it.
    let ours = TestRepo::new();
    ours.git(&["remote", "add", "origin", &remote.url()]);
    ours.git(&["remote", "add", "fork", &remote.url()]);
    ours.git(&["config", "perseus.activeRemote", "fork"]);
    ours.git(&["config", "branch.main.remote", "origin"]);
    ours.git(&["config", "branch.main.merge", "refs/heads/other"]);
    let (writer, oplog) = ours.writer();
    let outcome = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    assert_eq!(rev(&ours, "main"), other);
    assert!(last_command(&oplog, " fetch ").ends_with(" fetch --prune --progress -- origin"));

    // A removed remote's name with a valid `.merge`: no upstream; the name reaches nothing.
    let ours = TestRepo::new();
    ours.git(&["remote", "add", "origin", &remote.url()]);
    ours.git(&["config", "branch.main.remote", "gone-remote-x"]);
    ours.git(&["config", "branch.main.merge", "refs/heads/other"]);
    let (writer, oplog) = ours.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    assert!(!has_ref(&ours, "refs/heads/main"));
    assert_nowhere("gone-remote-x", &oplog, &writer, &err.message);

    // Without an upstream: refused.
    let bare = TestRepo::new();
    bare.git(&["remote", "add", "origin", &remote.url()]);
    let (writer, oplog) = bare.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    assert!(oplog.list().iter().all(|e| !e.command.contains(" fetch ")));
}

/// A new repository (no commits), a remote added: Pull is refused until the branch has an
/// upstream (changed on purpose, remotes design); then the branch gets the remote's
/// commits. When the remote has no such branch, the pull says so and nothing changes.
#[tokio::test(flavor = "current_thread")]
async fn a_new_repository_with_a_remote_added_pulls_its_branch_once_it_has_an_upstream() {
    let (remote, first, _) = remote_with_main_and_other();
    let ours = TestRepo::new();
    ours.git(&["remote", "add", "origin", &remote.url()]);
    assert_eq!(refs::list(&ours.repo()).unwrap().unborn_upstream, None);
    let (writer, oplog) = ours.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    // Set by hand: the branch has no commits, so it has no menu yet.
    ours.git(&["config", "branch.main.remote", "origin"]);
    ours.git(&["config", "branch.main.merge", "refs/heads/main"]);
    let outcome = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    assert_eq!(rev(&ours, "main"), first);
    assert_eq!(rev(&ours, "HEAD"), first);
    assert!(
        last_command(&oplog, " fetch ").ends_with(" fetch --prune --progress -- origin"),
        "{}",
        logged(&oplog)
    );

    // A remote that has no branch of that name.
    let ours = TestRepo::new();
    ours.git(&["remote", "add", "origin", &remote.url()]);
    ours.git(&["switch", "-q", "--orphan", "nowhere"]);
    ours.git(&["config", "branch.nowhere.remote", "origin"]);
    ours.git(&["config", "branch.nowhere.merge", "refs/heads/nowhere"]);
    let config = ours.read(".git/config");
    let (writer, _) = ours.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "origin has no branch nowhere that this repository fetches, so there is nothing to \
         pull into nowhere.",
    );
    assert!(!has_ref(&ours, "refs/heads/nowhere"));
    assert!(!has_ref(&ours, "HEAD"));
    assert_eq!(ours.read(".git/config"), config);
}

// ---- one decision for the read and the writes, from the configuration ----

/// The references read's view of local branch `branch`: (upstream_remote,
/// upstream_branch).
fn read_upstream(repo: &TestRepo, branch: &str) -> (Option<String>, Option<String>) {
    let refs = refs::list(&repo.repo()).unwrap();
    let info = refs.locals.into_iter().find(|b| b.name == branch).unwrap();
    (info.upstream_remote, info.upstream_branch)
}

/// A clone of a remote with `main` and `trunk` whose fetch refspec covers only `main`, as
/// a single-branch clone has, with `main` tracking `origin`'s `trunk`.
#[tokio::test(flavor = "current_thread")]
async fn an_upstream_the_fetch_refspec_does_not_map_is_still_pushed_to() {
    let origin = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&origin);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main", "main:trunk"]);
    let local = TestRepo::clone_from(&origin);
    local.git(&[
        "config",
        "--replace-all",
        "remote.origin.fetch",
        "+refs/heads/main:refs/remotes/origin/main",
    ]);
    local.git(&["config", "branch.main.merge", "refs/heads/trunk"]);
    let before = main_settings(&local);
    assert_eq!(
        read_upstream(&local, "main"),
        (Some("origin".into()), Some("trunk".into()))
    );

    // Changed on purpose (remotes design): Pull merges the upstream's remote-tracking
    // branch, which the fetch never writes here (the copy the clone left may be stale),
    // so it says so and nothing moves.
    let was = rev(&local, "HEAD");
    let (writer, oplog) = local.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(
        &err,
        "origin has no branch trunk that this repository fetches, so there is nothing to \
         pull into main.",
    );
    assert_eq!(rev(&local, "HEAD"), was);

    // Push goes to `trunk`, the preview says so, and the settings stay as they were.
    local.write("m.txt", b"m\n");
    let tip = local.commit("mine");
    let main_was = rev(&origin, "refs/heads/main");
    let target = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "trunk")
    );
    assert!(!target.sets_upstream);
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&origin, "refs/heads/trunk"), tip);
    assert_eq!(rev(&origin, "refs/heads/main"), main_was);
    assert!(
        last_command(&oplog, " push ").ends_with(
            " push --progress --porcelain --no-follow-tags -- origin \
             refs/heads/main:refs/heads/trunk"
        ),
        "{}",
        logged(&oplog)
    );
    assert_eq!(main_settings(&local), before);
    assert_eq!(
        read_upstream(&local, "main"),
        (Some("origin".into()), Some("trunk".into()))
    );
}

/// `.merge` values Git resolves but that are not a valid `refs/heads/NAME`, with `.remote`
/// the active remote: no upstream (changed on purpose, remotes design), so Pull and a Push
/// with no destination are refused before Git runs, and a push where the dialog says goes
/// there; the raw value reaches no argument, log line, step or error.
#[tokio::test(flavor = "current_thread")]
async fn an_invalid_merge_is_no_upstream_and_never_reaches_git_or_the_log() {
    const TOKEN: &str = "ghp_SECRETTOKEN123";
    let token_merge = format!("refs/heads/a:{TOKEN}");
    let cases: Vec<(&str, bool)> = vec![
        ("refs/heads/-x", false),
        ("refs/heads/a..b", false),
        ("refs/heads/x.lock", false),
        ("refs/heads/", false),
        (token_merge.as_str(), false),
        ("refs/tags/x", false),
        // A mirror-like refspec, under which Git resolves `refs/tags/x` too.
        ("refs/tags/x", true),
    ];
    for (merge, mirror) in cases {
        let (origin, _fork, local) = two_remotes();
        if mirror {
            local.git(&[
                "config",
                "--add",
                "remote.origin.fetch",
                "+refs/*:refs/remotes/origin/*",
            ]);
        }
        local.git(&["config", "branch.main.merge", merge]);
        let before = main_settings(&local);
        assert_eq!(read_upstream(&local, "main"), (Some("origin".into()), None));
        let (writer, oplog) = local.writer();
        let mut shown = String::new();

        let err = writer
            .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
            .await
            .unwrap_err();
        assert_refused(&err, "main has no upstream. Set one from its menu.");
        shown.push_str(&format!("{}\n{:?}\n", err.message, err.detail));
        assert!(
            oplog.list().iter().all(|e| !e.command.contains(" fetch ")),
            "{merge:?}: {}",
            logged(&oplog)
        );

        local.write("m.txt", merge.as_bytes());
        let tip = local.commit("mine");
        let err = writer
            .push(None, None, None, None, ignore(), &CancelToken::new())
            .await
            .unwrap_err();
        assert_refused(&err, "main has no upstream. Choose where to push it.");
        shown.push_str(&format!("{}\n{:?}\n", err.message, err.detail));
        let to = to_origin_main();
        let target = writer
            .push_target(None, Some(&to), &CancelToken::new())
            .await
            .unwrap();
        assert_eq!(target.branch, "main", "{merge:?}");
        assert!(!target.sets_upstream, "{merge:?}");
        match writer
            .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
            .await
        {
            Ok(None) => assert_eq!(rev(&origin, "refs/heads/main"), tip, "{merge:?}"),
            Ok(Some(notice)) => panic!("{merge:?}: {notice:?}"),
            Err(e) => panic!("{merge:?}: {e:?}"),
        }
        let push = last_command(&oplog, " push ");
        assert!(
            push.ends_with(
                " push --progress --porcelain --no-follow-tags -- origin \
                 refs/heads/main:refs/heads/main"
            ),
            "{merge:?}: {push}"
        );
        assert_eq!(main_settings(&local), before, "{merge:?}");
        let all = format!(
            "{shown}\n{}\n{:?}\n{target:?}",
            logged(&oplog),
            writer.steps()
        );
        assert!(!all.contains(TOKEN), "{merge:?}: {all}");
        if merge != "refs/heads/" {
            assert!(!all.contains(merge), "{merge:?}: {all}");
        }
    }
}

/// Several `.merge` values (`git config --add`): no upstream, so the read names no branch,
/// and Push without a destination and Pull are refused; the two agree.
#[tokio::test(flavor = "current_thread")]
async fn several_merge_values_name_no_branch_on_both_sides() {
    let (origin, _fork, local) = two_remotes();
    local.git(&["push", "-q", "origin", "main:trunk"]);
    local.git(&["config", "branch.main.merge", "refs/heads/trunk"]);
    local.git(&["config", "--add", "branch.main.merge", "refs/heads/main"]);
    assert_eq!(read_upstream(&local, "main"), (Some("origin".into()), None));
    local.write("m.txt", b"m\n");
    local.commit("mine");
    let trunk_was = rev(&origin, "refs/heads/trunk");
    let (writer, oplog) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Choose where to push it.");
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    assert_eq!(rev(&origin, "refs/heads/trunk"), trunk_was);
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.command.contains(" push ") && !e.command.contains(" fetch "))
    );
}

// ---- an upstream remote only where the core compared `.remote` ----

const RAW_REMOTES: [&str; 3] = [
    "gone",
    "https://u:ghp_SECRETTOKEN123@127.0.0.1:9/r.git",
    "ghp_SECRETTOKEN123",
];

/// The log, the steps and `shown` (an error's text) hold none of `raw` (nor its token).
fn assert_nowhere(raw: &str, oplog: &OpLog, writer: &perseus_core::write::RepoWriter, shown: &str) {
    let all = format!("{shown}\n{}\n{:?}", logged(oplog), writer.steps());
    assert!(!all.contains(raw), "{raw:?} in {all}");
    assert!(!all.contains("SECRETTOKEN"), "{raw:?}: token in {all}");
    if raw == "gone" {
        assert!(!all.contains("'gone'") && !all.contains(" gone"), "{all}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn with_no_remote_an_upstream_remote_that_is_not_dot_is_refused_and_never_read_by_git() {
    for raw in RAW_REMOTES {
        let repo = with_remotes(&[]);
        repo.git(&["config", "branch.main.remote", raw]);
        repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
        let (writer, oplog) = repo.writer();
        let err = writer
            .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
            .await
            .unwrap_err();
        assert_refused(&err, "main has no upstream. Set one from its menu.");
        assert!(
            oplog.list().iter().all(|e| !e.command.contains(" fetch ")),
            "{raw:?}: {}",
            logged(&oplog)
        );
        assert_nowhere(
            raw,
            &oplog,
            &writer,
            &format!("{}\n{:?}", err.message, err.detail),
        );
    }
}

/// Changed on purpose (remotes design): a `.remote` that is no listed remote is no
/// upstream, so Pull is refused; it never pulls from the active remote instead.
#[tokio::test(flavor = "current_thread")]
async fn with_an_active_remote_an_upstream_remote_that_is_not_listed_is_refused() {
    for raw in RAW_REMOTES {
        let (origin, _fork, local) = two_remotes();
        local.git(&["config", "branch.main.remote", raw]);
        advance(&origin, "main", "o.txt");
        let was = rev(&local, "HEAD");
        let (writer, oplog) = local.writer();
        let err = writer
            .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
            .await
            .unwrap_err();
        assert_refused(&err, "main has no upstream. Set one from its menu.");
        assert_eq!(rev(&local, "HEAD"), was, "{raw:?}");
        assert!(oplog.list().iter().all(|e| !e.command.contains(" fetch ")));
        assert_nowhere(
            raw,
            &oplog,
            &writer,
            &format!("{}\n{:?}", err.message, err.detail),
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_branch_with_no_commits_and_an_empty_or_invalid_merge_has_no_upstream() {
    let (remote, _first, _) = remote_with_main_and_other();
    for merge in ["", "refs/heads/-x", "main"] {
        let ours = TestRepo::new();
        ours.git(&["remote", "add", "origin", &remote.url()]);
        ours.git(&["config", "branch.main.remote", "origin"]);
        ours.git(&["config", "branch.main.merge", merge]);
        let (writer, oplog) = ours.writer();
        // Changed on purpose (remotes design): with no upstream it is refused.
        let err = writer
            .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
            .await
            .unwrap_err();
        assert_refused(&err, "main has no upstream. Set one from its menu.");
        assert!(!has_ref(&ours, "refs/heads/main"), "{merge:?}");
        assert!(
            oplog.list().iter().all(|e| !e.command.contains(" fetch ")),
            "{merge:?}"
        );
        assert_eq!(
            ours.git(&["config", "branch.main.merge"]),
            merge,
            "{merge:?}"
        );
    }
}

/// The references read reports a branch with no commits yet's upstream from the settings the
/// pull decides by: `Some` exactly when `.merge` names a branch, its remote carried only when
/// it is a configured remote's name or `.`.
#[test]
fn the_references_read_reports_an_unborn_branchs_upstream_as_the_pull_decides() {
    use perseus_core::read::refs::UnbornUpstream;
    let read = |remote: Option<&str>, merge: Option<&str>| {
        let ours = TestRepo::new();
        ours.git(&["remote", "add", "origin", "https://github.com/acme/r.git"]);
        if let Some(r) = remote {
            ours.git(&["config", "branch.main.remote", r]);
        }
        if let Some(m) = merge {
            ours.git(&["config", "branch.main.merge", m]);
        }
        refs::list(&ours.repo()).unwrap().unborn_upstream
    };
    let up = |remote: Option<&str>, branch: &str| {
        Some(UnbornUpstream {
            remote: remote.map(str::to_string),
            branch: branch.to_string(),
        })
    };
    assert_eq!(
        read(Some("origin"), Some("refs/heads/other")),
        up(Some("origin"), "other")
    );
    assert_eq!(
        read(Some("."), Some("refs/heads/side")),
        up(Some("."), "side")
    );
    // Set and valid, but naming no configured remote: not carried, and the pull goes to the
    // active remote.
    for raw in RAW_REMOTES {
        assert_eq!(
            read(Some(raw), Some("refs/heads/main")),
            up(None, "main"),
            "{raw:?}"
        );
    }
    // Changed on purpose (final review, Minor 1, ruled): the pull no longer refuses a branch
    // whose `.remote` is unset or empty, so its valid `.merge` is reported, with no remote.
    // Before: `None` for both.
    assert_eq!(read(None, Some("refs/heads/main")), up(None, "main"));
    assert_eq!(read(Some(""), Some("refs/heads/main")), up(None, "main"));
    // No branch named.
    assert_eq!(read(None, None), None);
    assert_eq!(read(Some("origin"), Some("")), None);
    assert_eq!(read(Some("origin"), None), None);
    // A branch with commits is in `locals`, not here.
    let born = with_remotes(&["origin"]);
    born.git(&["config", "branch.main.remote", "origin"]);
    born.git(&["config", "branch.main.merge", "refs/heads/main"]);
    assert_eq!(refs::list(&born.repo()).unwrap().unborn_upstream, None);
}

/// With no remote, a branch whose upstream is configured but resolves to no reference (a
/// local upstream whose branch was deleted, or a removed remote's name): no active remote,
/// the upstream configured, no tracking name. The toolbar's Push tip then says "its
/// configured upstream".
#[test]
fn with_no_remote_a_configured_upstream_with_no_reference_is_read_as_configured_only() {
    for remote in [".", "gone"] {
        let repo = with_remotes(&[]);
        repo.git(&["config", "branch.main.remote", remote]);
        repo.git(&["config", "branch.main.merge", "refs/heads/deleted"]);
        let refs = refs::list(&repo.repo()).unwrap();
        assert_eq!(refs.active_remote, None, "{remote}");
        let main = refs.locals.iter().find(|b| b.name == "main").unwrap();
        assert!(main.upstream_configured, "{remote}");
        assert_eq!(main.upstream, None, "{remote}");
    }
}

// ---- a `branch.<b>.remote` that is not UTF-8 ----

/// Appends `text` to the repository's own configuration file, byte for byte, as a person
/// editing it by hand could.
fn append_config(repo: &TestRepo, text: &[u8]) {
    use std::io::Write;
    std::fs::OpenOptions::new()
        .append(true)
        .open(repo.path().join(".git/config"))
        .unwrap()
        .write_all(text)
        .unwrap();
}

/// `branch.main.remote = o\xff` (not UTF-8), after any earlier value.
const NOT_UTF8_REMOTE: &[u8] = b"[branch \"main\"]\n\tremote = o\xff\n";

/// A `branch.main.remote` that is not UTF-8 on a branch with commits: the references read
/// returns (no panic), carrying no remote and no tracking branch but the upstream as
/// configured; for the writes the branch has no upstream (remotes design): Pull and a Push
/// with no destination are refused, a push where the dialog says goes there, and the
/// configuration is left as it is.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_remote_that_is_not_utf8_is_unset_for_the_read_and_no_upstream_for_the_writes() {
    let (origin, _fork, local) = two_remotes();
    append_config(&local, NOT_UTF8_REMOTE);
    let refs = refs::list(&local.repo()).unwrap();
    let main = refs.locals.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.upstream_remote, None);
    assert_eq!(main.upstream, None);
    assert_eq!(main.upstream_branch.as_deref(), Some("main"));
    assert_eq!(main.upstream_kind, None);
    assert!(main.upstream_configured);
    assert_eq!(refs.active_remote.as_deref(), Some("origin"));

    let (writer, oplog) = local.writer();
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");

    local.write("m.txt", b"m\n");
    let tip = local.commit("mine");
    let before = local.read(".git/config");
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Choose where to push it.");
    let to = to_origin_main();
    let target = writer
        .push_target(None, Some(&to), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "main")
    );
    assert_eq!(target.tracking, "origin/main");
    assert!(!target.sets_upstream);
    writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&origin, "refs/heads/main"), tip);
    assert!(
        last_command(&oplog, " push ").ends_with(
            " push --progress --porcelain --no-follow-tags -- origin \
             refs/heads/main:refs/heads/main"
        ),
        "{}",
        logged(&oplog)
    );
    assert_eq!(local.read(".git/config"), before);
}

/// The same on a branch with no commits yet: the read returns with no remote carried, and
/// Pull is refused (no upstream).
#[tokio::test(flavor = "current_thread")]
async fn an_unborn_branch_remote_that_is_not_utf8_is_unset_for_the_read_and_the_pull() {
    use perseus_core::read::refs::UnbornUpstream;
    let (remote, _first, _) = remote_with_main_and_other();
    let ours = TestRepo::new();
    ours.git(&["remote", "add", "origin", &remote.url()]);
    append_config(&ours, NOT_UTF8_REMOTE);
    ours.git(&["config", "branch.main.merge", "refs/heads/main"]);
    let refs = refs::list(&ours.repo()).unwrap();
    assert_eq!(
        refs.unborn_upstream,
        Some(UnbornUpstream {
            remote: None,
            branch: "main".into()
        })
    );
    let (writer, oplog) = ours.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    assert!(!has_ref(&ours, "refs/heads/main"));
    assert!(oplog.list().iter().all(|e| !e.command.contains(" fetch ")));
}

/// An active remote named `o\u{FFFD}` is not the upstream's remote when `branch.main.remote`
/// holds the bytes `o\xff` (which a lossy copy would turn into that name): compared byte
/// for byte, the branch has no upstream, and nothing runs against the lookalike.
#[tokio::test(flavor = "current_thread")]
async fn a_remote_named_like_the_lossy_copy_is_not_matched_by_the_raw_bytes() {
    const LOOKALIKE: &str = "o\u{FFFD}";
    let (_origin, fork, local) = two_remotes();
    local.git(&["remote", "add", LOOKALIKE, &fork.url()]);
    local.git(&["fetch", "-q", LOOKALIKE]);
    set_key(&local, LOOKALIKE);
    append_config(&local, NOT_UTF8_REMOTE);
    let refs = refs::list(&local.repo()).unwrap();
    assert_eq!(refs.active_remote.as_deref(), Some(LOOKALIKE));
    let main = refs.locals.iter().find(|b| b.name == "main").unwrap();
    assert_eq!(main.upstream_remote, None);
    assert_eq!(main.upstream_kind, None);

    let (writer, oplog) = local.writer();
    let err = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Choose where to push it.");
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Set one from its menu.");
    assert!(
        oplog.list().iter().all(|e| !e.command.contains(" fetch ")),
        "{}",
        logged(&oplog)
    );
}

// ---- adding a remote never moves the active remote ----

/// The address `remote_add` takes for `name`.
fn github(name: &str) -> String {
    format!("https://github.com/o/{name}.git")
}

/// `git remote`'s list.
fn remote_list(repo: &TestRepo) -> Vec<String> {
    repo.git(&["remote"]).lines().map(str::to_string).collect()
}

/// Adds `added` beside `existing` (nothing chosen): the remote active before stays active,
/// written into the key in the same step; its undo plan says so; the undo removes the key
/// again, then the remote.
async fn adding_keeps_the_active_remote(existing: &str, added: &str) {
    let repo = with_remotes(&[existing]);
    let (writer, oplog) = repo.writer();
    assert_eq!(active(&repo).as_deref(), Some(existing));
    writer.remote_add(added, &github(added)).await.unwrap();
    assert_eq!(active_both(&repo).await.as_deref(), Some(existing));
    assert_eq!(key(&repo).as_deref(), Some(existing));
    assert!(
        last_command(&oplog, " config ").ends_with(&format!(
            "config --local --replace-all -- perseus.activeRemote {existing}"
        )),
        "{}",
        logged(&oplog)
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteAdd);
    assert_eq!(step.title, format!("Add remote {added}"));

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        [
            format!("Removes the remote {added}."),
            format!("{existing} stays the active remote."),
        ]
    );
    assert_eq!(
        plan.commands,
        [
            "git config --local --unset-all -- perseus.activeRemote".to_string(),
            format!("git remote remove -- {added}"),
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo), None);
    assert_eq!(remote_list(&repo), [existing]);
    assert_eq!(active(&repo).as_deref(), Some(existing));
}

#[tokio::test(flavor = "current_thread")]
async fn adding_a_remote_that_sorts_first_keeps_the_active_remote() {
    adding_keeps_the_active_remote("upstream", "fork").await;
}

#[tokio::test(flavor = "current_thread")]
async fn adding_origin_keeps_the_active_remote() {
    adding_keeps_the_active_remote("fork", "origin").await;
}

/// With no remote before, the add also records the new remote as the active remote, in the
/// same step (every route that adds a remote adds through `remote_add`). The undo removes the
/// key it wrote, then the remote, and leaves no key behind. An add that would not move the
/// active remote writes nothing.
#[tokio::test(flavor = "current_thread")]
async fn the_first_remote_is_recorded_as_the_active_remote_and_its_undo_leaves_no_key() {
    let repo = with_remotes(&[]);
    let (writer, oplog) = repo.writer();
    writer.remote_add("fork", &github("fork")).await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("fork"));
    assert_eq!(active_both(&repo).await.as_deref(), Some("fork"));
    assert!(
        last_command(&oplog, " config ")
            .ends_with("config --local --replace-all -- perseus.activeRemote fork"),
        "{}",
        logged(&oplog)
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteAdd);
    assert_eq!(step.title, "Add remote fork");
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.commands,
        [
            "git config --local --unset-all -- perseus.activeRemote",
            "git remote remove -- fork",
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo), None);
    assert!(remote_list(&repo).is_empty());
    assert_eq!(active(&repo), None);
}

/// A second remote never moves the active mark by itself: the key the first add wrote
/// stays, nothing more is written, and the second add's undo only removes it.
#[tokio::test(flavor = "current_thread")]
async fn adding_a_remote_writes_the_key_only_when_the_add_would_move_the_active_remote() {
    let repo = with_remotes(&[]);
    let (writer, oplog) = repo.writer();
    writer.remote_add("fork", &github("fork")).await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("fork"));
    let configs = || {
        oplog
            .list()
            .iter()
            .filter(|e| e.command.contains(" config "))
            .count()
    };
    assert_eq!(configs(), 1, "{}", logged(&oplog));
    for added in ["zed", "origin"] {
        writer.remote_add(added, &github(added)).await.unwrap();
        assert_eq!(active(&repo).as_deref(), Some("fork"));
        assert_eq!(key(&repo).as_deref(), Some("fork"));
    }
    assert_eq!(configs(), 1, "{}", logged(&oplog));
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.commands, ["git remote remove -- origin"]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("fork"));

    // A choice that names a configured remote is never moved by an add.
    set_key(&repo, "zed");
    writer
        .remote_add("origin", &github("origin"))
        .await
        .unwrap();
    assert_eq!(key(&repo).as_deref(), Some("zed"));
    assert_eq!(active(&repo).as_deref(), Some("zed"));
}

/// The key changed since the add: the undo is refused and changes nothing, the key
/// included.
#[tokio::test(flavor = "current_thread")]
async fn the_undo_of_an_add_that_kept_the_active_remote_is_refused_once_the_key_changed() {
    let repo = with_remotes(&["upstream"]);
    let (writer, _) = repo.writer();
    writer.remote_add("fork", &github("fork")).await.unwrap();
    set_key(&repo, "fork");
    let sentence = "The active remote was changed since this step (perseus.activeRemote in this \
                    repository's settings); undoing it would lose that change.";
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    let err = undo_newest(&writer).await.unwrap_err();
    assert_refused(&err, sentence);
    assert_eq!(key(&repo).as_deref(), Some("fork"));
    assert_eq!(remote_list(&repo), ["fork", "upstream"]);
}

// ---- the undo of an add that removes the chosen remote ----

/// The remote the undo of `Add remote` removes is the one the key names (set by hand
/// after the add): its plan says so and names the remote active once it is removed.
#[tokio::test(flavor = "current_thread")]
async fn the_undo_of_an_add_says_when_it_removes_the_chosen_remote() {
    let lines = |plan: perseus_core::steps::UndoPlan| {
        assert_eq!(plan.refusal, None, "{plan:?}");
        plan.lines.into_iter().map(|l| l.text).collect::<Vec<_>>()
    };
    let repo = with_remotes(&["origin", "a"]);
    let (writer, _) = repo.writer();
    writer.remote_add("zfork", &github("zfork")).await.unwrap();
    assert_eq!(
        lines(writer.undo_plan().await.unwrap()),
        ["Removes the remote zfork."]
    );
    set_key(&repo, "zfork");
    assert_eq!(
        lines(writer.undo_plan().await.unwrap()),
        [
            "Removes the remote zfork.",
            "zfork is the active remote now; once it is removed, origin is the active remote.",
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(active(&repo).as_deref(), Some("origin"));

    // No other remote: said plainly.
    let repo = with_remotes(&[]);
    let (writer, _) = repo.writer();
    writer.remote_add("fork", &github("fork")).await.unwrap();
    set_key(&repo, "fork");
    assert_eq!(
        lines(writer.undo_plan().await.unwrap()),
        ["Removes the remote fork; the repository then has no remote."]
    );
}

/// A key left naming a remote removed outside the app (so naming no remote) before the
/// first add: the add replaces it, and the undo unsets it; it never survives naming the
/// removed remote.
#[tokio::test(flavor = "current_thread")]
async fn the_undo_of_a_first_add_over_a_stale_key_leaves_no_key() {
    let repo = with_remotes(&[]);
    set_key(&repo, "gone");
    let (writer, _) = repo.writer();
    writer.remote_add("fork", &github("fork")).await.unwrap();
    assert_eq!(key(&repo).as_deref(), Some("fork"));
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.commands,
        [
            "git config --local --unset-all -- perseus.activeRemote",
            "git remote remove -- fork",
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(key(&repo), None);
    assert!(remote_list(&repo).is_empty());
}

// ---- the tracking copy of a branch that is not the upstream's ----

/// `fork` keeps its branches under `refs/remotes/mirror/` (its fetch refspec), and `main`'s
/// upstream is on `origin`: a push the dialog sends to `fork`'s `main` finds the tracking
/// copy through that refspec, so a rejected push offers a forced one, with the lease on
/// that copy's commit; `origin` and the upstream settings are left alone.
#[tokio::test(flavor = "current_thread")]
async fn the_tracking_copy_of_a_chosen_destination_follows_its_fetch_refspec() {
    let (origin, fork, local) = two_remotes();
    local.git(&[
        "config",
        "--replace-all",
        "remote.fork.fetch",
        "+refs/heads/*:refs/remotes/mirror/*",
    ]);
    local.git(&["fetch", "-q", "fork"]);
    let seen = rev(&local, "refs/remotes/mirror/main");
    local.git(&["commit", "-q", "--amend", "-m", "rewritten"]);
    let settings = main_settings(&local);
    let origin_main = rev(&origin, "refs/heads/main");
    let (writer, oplog) = local.writer();
    let to = PushTo {
        remote: "fork".into(),
        name: "main".into(),
        set_upstream: false,
    };

    let target = writer
        .push_target(None, Some(&to), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("fork", "main")
    );
    assert_eq!(target.tracking, "mirror/main");
    assert_eq!(target.tracking_oid.as_deref(), Some(seen.as_str()));
    let err = writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");

    writer
        .push(
            None,
            None,
            Some(&to),
            Some(&confirmed(&target)),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(rev(&fork, "refs/heads/main"), rev(&local, "HEAD"));
    assert_eq!(rev(&origin, "refs/heads/main"), origin_main);
    assert!(
        last_command(&oplog, " push ").ends_with(&format!(
            " push --progress --porcelain --no-follow-tags \
             --force-with-lease=refs/heads/main:{seen} -- fork {}:refs/heads/main",
            rev(&local, "HEAD")
        )),
        "{}",
        logged(&oplog)
    );
    assert_eq!(main_settings(&local), settings);
}

/// Where a push would go is read in-process, without the write turn: a fetch or push
/// running meanwhile does not hold up the Force push… confirmation, and no Git command
/// runs for it.
#[tokio::test(flavor = "current_thread")]
async fn the_push_target_is_read_without_waiting_for_a_running_write() {
    let (_origin, fork, local) = two_remotes();
    let (writer, oplog) = local.writer();
    let before = oplog.list().len();
    let held = writer.turn().await.unwrap();
    let never = CancelToken::new();
    let target = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        writer.push_target(None, None, &never),
    )
    .await
    .expect("not held up by the running write")
    .unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "main")
    );
    assert_eq!(
        target.tracking_oid.as_deref(),
        Some(rev(&local, "refs/remotes/origin/main").as_str())
    );
    let to = PushTo {
        remote: "fork".into(),
        name: "side".into(),
        set_upstream: true,
    };
    let target = writer.push_target(None, Some(&to), &never).await.unwrap();
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("fork", "side")
    );
    assert_eq!(target.tracking_oid, None);
    assert!(target.sets_upstream);
    let bad = PushTo {
        name: "a..b".into(),
        ..to.clone()
    };
    let err = writer
        .push_target(None, Some(&bad), &never)
        .await
        .unwrap_err();
    assert_eq!(err.message, r#""a..b" is not a valid branch name."#);
    drop(held);
    assert_eq!(oplog.list().len(), before, "{}", logged(&oplog));
    let _ = fork;
}

// ---- a remote named `.` ----

/// A hand-written `[remote "."]` (Git refuses to add one) is never the active remote, and a
/// local upstream (`branch.main.remote = .`) is never taken for an upstream on it: Pull
/// merges the local branch and fetches nothing. Making it active is refused.
#[tokio::test(flavor = "current_thread")]
async fn a_remote_named_dot_is_never_the_active_remote() {
    let (_origin, fork, local) = two_remotes();
    local.git(&["remote", "remove", "origin"]);
    append_config(
        &local,
        format!(
            "[remote \".\"]\n\turl = {}\n\tfetch = +refs/heads/*:refs/remotes/dot/*\n",
            fork.url()
        )
        .as_bytes(),
    );
    assert_eq!(remote_list(&local), [".", "fork"]);
    // Not listed as a remote: nothing can be done with it ("Set as active" was offered,
    // then refused).
    let read = refs::list(&local.repo()).unwrap();
    assert_eq!(read.remote_names, ["fork"]);
    assert_eq!(read.remote_addresses.len(), 1);
    local.git(&["switch", "-q", "-c", "side"]);
    local.git(&["switch", "-q", "main"]);
    local.git(&["config", "branch.main.remote", "."]);
    local.git(&["config", "branch.main.merge", "refs/heads/side"]);
    assert_eq!(active_both(&local).await.as_deref(), Some("fork"));
    set_key(&local, ".");
    assert_eq!(active_both(&local).await.as_deref(), Some("fork"));

    let (writer, oplog) = local.writer();
    advance(&fork, "main", "f.txt");
    local.git(&["switch", "-q", "side"]);
    local.write("s.txt", b"s\n");
    let side = local.commit("side");
    local.git(&["switch", "-q", "main"]);
    writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(rev(&local, "HEAD"), side);
    assert!(
        oplog.list().iter().all(|e| !e.command.contains(" fetch ")),
        "{}",
        logged(&oplog)
    );

    let err = writer.remote_set_active(".").await.unwrap_err();
    assert_refused(
        &err,
        "The remote \".\" cannot be used: Git reads \".\" as this repository.",
    );
    assert_eq!(key(&local).as_deref(), Some("."));
}

// ---- a forced push goes only where it was confirmed ----

const PUSH_CHANGED: &str =
    "The push changed since you confirmed it. Push again to see what it does now.";

/// `two_remotes` with `main` rewritten (so a plain push is rejected on either remote), and
/// `prepare` run on it; the push target, confirmed.
async fn rewritten(prepare: impl Fn(&TestRepo)) -> (TestRepo, TestRepo, TestRepo, ForcedPush) {
    let (origin, fork, local) = two_remotes();
    prepare(&local);
    local.git(&["commit", "-q", "--amend", "-m", "rewritten"]);
    let (writer, _) = local.writer();
    let target = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    (origin, fork, local, confirmed(&target))
}

/// The push is refused, nothing is pushed (no `push` command runs), and every remote
/// branch is where it was.
async fn assert_not_pushed(local: &TestRepo, remotes: &[&TestRepo], forced: &ForcedPush) {
    let before: Vec<String> = remotes.iter().map(|r| r.git(&["for-each-ref"])).collect();
    let (writer, oplog) = local.writer();
    let err = writer
        .push(
            None,
            None,
            None,
            Some(forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(&err, PUSH_CHANGED);
    assert!(
        oplog.list().iter().all(|e| !e.command.contains(" push ")),
        "{}",
        logged(&oplog)
    );
    let after: Vec<String> = remotes.iter().map(|r| r.git(&["for-each-ref"])).collect();
    assert_eq!(after, before);
}

/// Confirmed for `fork/main` (the dialog's destination), then asked for `origin/main` (both
/// remotes' `main` at the same commit, as a mirror's is): refused, nothing pushed. Changing
/// the active remote changes nothing (remotes design).
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_is_refused_once_the_destination_changed() {
    let (origin, fork, local) = two_remotes();
    local.git(&["commit", "-q", "--amend", "-m", "rewritten"]);
    let to_fork = PushTo {
        remote: "fork".into(),
        name: "main".into(),
        set_upstream: false,
    };
    let (writer, oplog) = local.writer();
    let target = writer
        .push_target(None, Some(&to_fork), &CancelToken::new())
        .await
        .unwrap();
    let forced = confirmed(&target);
    assert_eq!(
        (forced.remote.as_str(), forced.branch.as_str()),
        ("fork", "main")
    );
    assert_eq!(
        rev(&origin, "refs/heads/main"),
        rev(&fork, "refs/heads/main")
    );
    let before: Vec<String> = [&origin, &fork]
        .iter()
        .map(|r| r.git(&["for-each-ref"]))
        .collect();
    // The upstream (`origin/main`), and the same asked for by the dialog.
    for to in [None, Some(to_origin_main())] {
        let err = writer
            .push(
                None,
                None,
                to.as_ref(),
                Some(&forced),
                ignore(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_refused(&err, PUSH_CHANGED);
    }
    // The active remote is not a destination.
    set_key(&local, "fork");
    let err = writer
        .push(
            None,
            None,
            None,
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_refused(&err, PUSH_CHANGED);
    assert!(oplog.list().iter().all(|e| !e.command.contains(" push ")));
    let after: Vec<String> = [&origin, &fork]
        .iter()
        .map(|r| r.git(&["for-each-ref"]))
        .collect();
    assert_eq!(after, before);
}

/// The same when `branch.main.remote` or `.merge` changed: the plan names another branch.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_is_refused_once_the_upstream_settings_changed() {
    let trunk = |local: &TestRepo| {
        local.git(&["push", "-q", "origin", "main:trunk"]);
        local.git(&["fetch", "-q", "origin"]);
        local.git(&["config", "branch.main.merge", "refs/heads/trunk"]);
    };
    // `.merge` changed: `origin/trunk` confirmed, `origin/main` now.
    let (origin, fork, local, forced) = rewritten(trunk).await;
    assert_eq!(
        (forced.remote.as_str(), forced.branch.as_str()),
        ("origin", "trunk")
    );
    local.git(&["config", "branch.main.merge", "refs/heads/main"]);
    assert_not_pushed(&local, &[&origin, &fork], &forced).await;

    // `.remote` changed: the upstream is no longer on the active remote.
    let (origin, fork, local, forced) = rewritten(trunk).await;
    local.git(&["config", "branch.main.remote", "fork"]);
    assert_not_pushed(&local, &[&origin, &fork], &forced).await;
}

/// The confirmed remote and branch are only compared: a value that is not where the push
/// goes reaches no command, log line, step or error.
#[tokio::test(flavor = "current_thread")]
async fn a_confirmed_destination_is_only_compared() {
    const TOKEN: &str = "ghp_SECRETTOKEN123";
    let (origin, fork, local, forced) = rewritten(|_| {}).await;
    for (remote, branch) in [(TOKEN, "main"), ("origin", TOKEN), ("-x", "main")] {
        let forced = ForcedPush {
            remote: remote.into(),
            branch: branch.into(),
            ..forced.clone()
        };
        assert_not_pushed(&local, &[&origin, &fork], &forced).await;
    }
    let (writer, oplog) = local.writer();
    let _ = writer
        .push(
            None,
            None,
            None,
            Some(&ForcedPush {
                remote: TOKEN.into(),
                ..forced
            }),
            ignore(),
            &CancelToken::new(),
        )
        .await;
    assert_nowhere(TOKEN, &oplog, &writer, PUSH_CHANGED);
}

/// A forced push to a destination that is not the upstream (the dialog's `fork/main`): the
/// lease is on `fork`'s `main`, `origin` is untouched, the upstream settings are unchanged.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_to_a_destination_that_is_not_the_upstream() {
    let (origin, fork, local) = two_remotes();
    local.git(&["commit", "-q", "--amend", "-m", "rewritten"]);
    let to = PushTo {
        remote: "fork".into(),
        name: "main".into(),
        set_upstream: false,
    };
    let (writer, oplog) = local.writer();
    let target = writer
        .push_target(None, Some(&to), &CancelToken::new())
        .await
        .unwrap();
    let forced = confirmed(&target);
    let seen = rev(&local, "refs/remotes/fork/main");
    assert_eq!(forced.lease, seen);
    let settings = main_settings(&local);
    let origin_main = rev(&origin, "refs/heads/main");
    writer
        .push(
            None,
            None,
            Some(&to),
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(rev(&fork, "refs/heads/main"), rev(&local, "HEAD"));
    assert_eq!(rev(&origin, "refs/heads/main"), origin_main);
    assert!(
        last_command(&oplog, " push ").ends_with(&format!(
            " push --progress --porcelain --no-follow-tags \
             --force-with-lease=refs/heads/main:{seen} -- fork {}:refs/heads/main",
            rev(&local, "HEAD")
        )),
        "{}",
        logged(&oplog)
    );
    assert_eq!(main_settings(&local), settings);
}

// ---- a forced push sends only what was confirmed ----

/// The review's reproduction: confirmed for local `main` to `origin/main`, then HEAD
/// switched from outside to `other`, which also tracks `origin/main`. The destination is
/// the same; what would be sent is not.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_is_refused_once_the_current_branch_changed() {
    let (origin, fork, local, forced) = rewritten(|_| {}).await;
    assert_eq!(
        (
            forced.source.as_str(),
            forced.remote.as_str(),
            forced.branch.as_str()
        ),
        ("main", "origin", "main")
    );
    local.git(&["switch", "-q", "-c", "other", "--track", "origin/main"]);
    local.write("o.txt", b"other\n");
    local.commit("other");
    let (writer, _) = local.writer();
    let now = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (
            now.source.as_str(),
            now.remote.as_str(),
            now.branch.as_str()
        ),
        ("other", "origin", "main")
    );
    assert_eq!(now.tracking_oid.as_deref(), Some(forced.lease.as_str()));
    assert_not_pushed(&local, &[&origin, &fork], &forced).await;
}

/// The same when the branch confirmed moved: a commit made from outside in between would
/// change what lands.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_is_refused_once_the_branch_confirmed_moved() {
    let (origin, fork, local, forced) = rewritten(|_| {}).await;
    local.write("m.txt", b"moved\n");
    local.commit("moved");
    assert_ne!(rev(&local, "HEAD"), forced.source_oid);
    assert_not_pushed(&local, &[&origin, &fork], &forced).await;
}

/// The confirmed source is only compared: a value that is not what the push sends reaches
/// no command, log line, step or error.
#[tokio::test(flavor = "current_thread")]
async fn a_confirmed_source_is_only_compared() {
    const TOKEN: &str = "ghp_SECRETTOKEN123";
    let (origin, fork, local, forced) = rewritten(|_| {}).await;
    for source in ["-x", "main\nx", TOKEN, "refs/heads/main", "other"] {
        let forced = ForcedPush {
            source: source.into(),
            ..forced.clone()
        };
        assert_not_pushed(&local, &[&origin, &fork], &forced).await;
        let (writer, oplog) = local.writer();
        let err = writer
            .push(
                None,
                None,
                None,
                Some(&forced),
                ignore(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        let shown = format!("{}\n{:?}", err.message, err.detail);
        let all = format!("{shown}\n{}\n{:?}", logged(&oplog), writer.steps());
        assert!(!all.contains(source), "{source:?} in {all}");
    }
    let (writer, oplog) = local.writer();
    let _ = writer
        .push(
            None,
            None,
            None,
            Some(&ForcedPush {
                source: TOKEN.into(),
                ..forced
            }),
            ignore(),
            &CancelToken::new(),
        )
        .await;
    assert_nowhere(TOKEN, &oplog, &writer, PUSH_CHANGED);
}

/// A confirmed source commit that is not an object id is refused before Git runs, as a
/// lease is; one that is an object id but not the branch's commit is only compared.
#[tokio::test(flavor = "current_thread")]
async fn a_confirmed_source_commit_is_validated_then_only_compared() {
    let (origin, fork, local, forced) = rewritten(|_| {}).await;
    for oid in ["", "HEAD", "--force", "abc123", "main"] {
        let (writer, oplog) = local.writer();
        let err = writer
            .push(
                None,
                None,
                None,
                Some(&ForcedPush {
                    source_oid: oid.into(),
                    ..forced.clone()
                }),
                ignore(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_refused(
            &err,
            "Cannot force push: the expected commit id is not valid.",
        );
        assert!(oplog.list().is_empty(), "{oid:?}: {}", logged(&oplog));
    }
    let other = "0123456789abcdef0123456789abcdef01234567";
    let forced = ForcedPush {
        source_oid: other.into(),
        ..forced
    };
    assert_not_pushed(&local, &[&origin, &fork], &forced).await;
    let (writer, oplog) = local.writer();
    let _ = writer
        .push(
            None,
            None,
            None,
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await;
    assert_nowhere(other, &oplog, &writer, PUSH_CHANGED);
}

/// A forced push with the source confirmed still goes, the confirmed commit with the
/// lease; a push without one is the same command as before.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_with_the_source_confirmed_still_goes() {
    let (origin, _fork, local, forced) = rewritten(|_| {}).await;
    let seen = forced.lease.clone();
    let (writer, oplog) = local.writer();
    writer
        .push(
            None,
            None,
            None,
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(rev(&origin, "refs/heads/main"), forced.source_oid);
    assert!(
        last_command(&oplog, " push ").ends_with(&format!(
            " push --progress --porcelain --no-follow-tags \
             --force-with-lease=refs/heads/main:{seen} -- origin {}:refs/heads/main",
            forced.source_oid
        )),
        "{}",
        logged(&oplog)
    );
    local.write("n.txt", b"next\n");
    local.commit("next");
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(
        last_command(&oplog, " push ").ends_with(
            " push --progress --porcelain --no-follow-tags \
             -- origin refs/heads/main:refs/heads/main"
        ),
        "{}",
        logged(&oplog)
    );
}

//! The sync model (design `2026-12-24-remotes-and-github`, Part 1): push and pull follow
//! each branch's validated upstream, fetch means every remote, an upstream can be set and
//! removed (steps that can be undone), and a remote branch can be deleted (a step that
//! cannot). Against local bare repositories over `file://` only.

use crate::common::{TestRepo, newest, undo_newest};
use perseus_core::oplog::OpLog;
use perseus_core::read::refs;
use perseus_core::read::upstream::Upstream;
use perseus_core::steps::{CannotUndo, StepKind, UndoState};
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops::{ForcedPush, PullMode, PushTo};
use perseus_core::write::{CancelToken, OpOutcome};
use perseus_core::{CoreError, ErrorKind};

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

/// A bare remote whose `main` has one commit (`a.txt`).
fn remote_with_commit() -> TestRepo {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    remote
}

/// A second clone of `remote` that commits `file` with `content` on `branch` and pushes it.
fn push_from_elsewhere(remote: &TestRepo, branch: &str, file: &str, content: &[u8]) -> String {
    let other = TestRepo::clone_from(remote);
    if branch != "main" {
        if other.try_git(&[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("origin/{branch}"),
        ]) {
            other.git(&["switch", "-q", branch]);
        } else {
            other.git(&["switch", "-q", "-c", branch]);
        }
    }
    other.write(file, content);
    let tip = other.commit(&format!("{file} elsewhere"));
    other.git(&["push", "-q", "origin", branch]);
    tip
}

/// Adds the bare repository `remote` as remote `name` of `repo`.
fn add_remote(repo: &TestRepo, name: &str, remote: &TestRepo) {
    repo.git(&["remote", "add", name, &remote.url()]);
}

fn tip(repo: &TestRepo, rev: &str) -> String {
    repo.git(&["rev-parse", rev])
}

fn has_ref(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&["rev-parse", "--verify", "--quiet", name])
}

fn config(repo: &TestRepo, key: &str) -> Option<String> {
    repo.try_git(&["config", "--get", key])
        .then(|| repo.git(&["config", "--get", key]))
}

fn commands(oplog: &OpLog) -> Vec<String> {
    oplog.list().into_iter().map(|e| e.command).collect()
}

fn ran(oplog: &OpLog, needle: &str) -> bool {
    commands(oplog).iter().any(|c| c.contains(needle))
}

fn assert_refusal_has(err: &CoreError, needle: &str) {
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        err.message.contains(needle),
        "{needle:?} in {:?}",
        err.message
    );
}

fn to(remote: &str, name: &str, set_upstream: bool) -> PushTo {
    PushTo {
        remote: remote.into(),
        name: name.into(),
        set_upstream,
    }
}

// ---- push ----

/// `main` tracks `fork/trunk`; origin is the active remote: the push goes to the upstream.
#[tokio::test(flavor = "current_thread")]
async fn push_follows_an_upstream_on_a_remote_that_is_not_active_under_another_name() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    local.git(&["fetch", "-q", "fork"]);
    local.git(&["push", "-q", "fork", "origin/main:refs/heads/trunk"]);
    local.git(&["fetch", "-q", "fork"]);
    local.git(&["branch", "--set-upstream-to=fork/trunk", "main"]);
    let origin_main = tip(&origin, "main");
    local.write("b.txt", b"b\n");
    let made = local.commit("b");

    let (writer, oplog) = local.writer();
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(tip(&fork, "trunk"), made);
    assert_eq!(tip(&origin, "main"), origin_main, "origin untouched");
    assert!(
        commands(&oplog).iter().any(|c| c.ends_with(
            "push --progress --porcelain --no-follow-tags -- fork refs/heads/main:refs/heads/trunk"
        )),
        "{:?}",
        commands(&oplog)
    );
    assert_eq!(
        config(&local, "branch.main.remote").as_deref(),
        Some("fork")
    );
}

/// With `to`, the branch goes to the remote and name given, and the upstream is set only
/// when asked.
#[tokio::test(flavor = "current_thread")]
async fn push_with_to_goes_there_and_sets_the_upstream_only_when_asked() {
    let origin = remote_with_commit();
    let fork = TestRepo::new_bare();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    local.git(&["switch", "-q", "-c", "feat"]);
    local.write("f.txt", b"f\n");
    let made = local.commit("f");

    let (writer, oplog) = local.writer();
    writer
        .push(
            None,
            Some("feat"),
            Some(&to("fork", "feature", false)),
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(tip(&fork, "feature"), made);
    assert_eq!(
        config(&local, "branch.feat.remote"),
        None,
        "no upstream set"
    );

    writer
        .push(
            None,
            Some("feat"),
            Some(&to("fork", "feature", true)),
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("fork")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/feature")
    );
    assert!(
        commands(&oplog).iter().any(|c| c.ends_with(
            "push --progress --porcelain --no-follow-tags --set-upstream -- fork \
             refs/heads/feat:refs/heads/feature"
        )),
        "{:?}",
        commands(&oplog)
    );
    assert_eq!(newest(&writer).title, "Push feat");
}

/// Without an upstream and without `to`, or with a local upstream, nothing is pushed.
#[tokio::test(flavor = "current_thread")]
async fn push_without_an_upstream_or_with_a_local_one_needs_to() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["switch", "-q", "-c", "feat"]);
    local.commit("f");
    let (writer, oplog) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refusal_has(&err, "feat has no upstream");
    local.git(&["branch", "--set-upstream-to=main", "feat"]);
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refusal_has(&err, "feat has no upstream");
    assert!(!ran(&oplog, " push "));
}

/// A `to` whose remote is not listed byte for byte, or whose name is not a valid branch
/// name, is refused before Git pushes.
#[tokio::test(flavor = "current_thread")]
async fn push_to_an_unlisted_remote_or_an_invalid_name_is_refused() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    let (writer, oplog) = local.writer();
    for (remote, name) in [
        ("upstream", "main"),
        ("Origin", "main"),
        ("origin", "-x"),
        ("origin", "a..b"),
        ("origin", "HEAD"),
        ("origin", "@{-1}"),
    ] {
        let err = writer
            .push(
                None,
                None,
                Some(&to(remote, name, true)),
                None,
                ignore(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{remote} {name}: {err:?}");
    }
    assert!(!ran(&oplog, " push "));
}

/// A push to a `to` target that is refused as behind can be forced with a lease on that
/// target; the push target names it.
#[tokio::test(flavor = "current_thread")]
async fn force_with_lease_works_against_a_chosen_target() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    push_from_elsewhere(&origin, "other", "o.txt", b"o\n");
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["switch", "-q", "-c", "mine"]);
    local.write("m.txt", b"m\n");
    let made = local.commit("m");
    let target = to("origin", "other", false);
    let (writer, _) = local.writer();
    let err = writer
        .push(
            None,
            Some("mine"),
            Some(&target),
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");

    let planned = writer
        .push_target(Some("mine"), Some(&target), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        (planned.remote.as_str(), planned.branch.as_str()),
        ("origin", "other")
    );
    assert!(!planned.sets_upstream);
    let forced = ForcedPush {
        lease: planned.tracking_oid.clone().unwrap(),
        remote: planned.remote.clone(),
        branch: planned.branch.clone(),
        source: planned.source.clone(),
        source_oid: planned.source_oid.clone(),
    };
    writer
        .push(
            None,
            Some("mine"),
            Some(&target),
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(tip(&origin, "other"), made);
}

/// A commit made from outside after the forced push's checks and before `git push` runs
/// is not force-pushed: the push sends the commit the person confirmed. A forced push that
/// sets the upstream still sets it.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_sends_the_confirmed_commit_not_one_made_since() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    push_from_elsewhere(&origin, "other", "o.txt", b"o\n");
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["switch", "-q", "-c", "mine"]);
    local.write("m.txt", b"m\n");
    let made = local.commit("m");
    // Just before Git pushes: a commit on `mine` from outside.
    let sneak = r#"case " $* " in *" push "*)
        tree=$(/usr/bin/env -i PATH="$PATH" HOME="$ISOHOME" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$ISOGLOBAL" "$REALGIT" rev-parse 'refs/heads/mine^{tree}')
        new=$(echo sneaked | /usr/bin/env -i PATH="$PATH" HOME="$ISOHOME" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$ISOGLOBAL" GIT_AUTHOR_NAME=x GIT_AUTHOR_EMAIL=x@x GIT_COMMITTER_NAME=x GIT_COMMITTER_EMAIL=x@x "$REALGIT" commit-tree "$tree" -p refs/heads/mine)
        /usr/bin/env -i PATH="$PATH" HOME="$ISOHOME" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL="$ISOGLOBAL" "$REALGIT" update-ref refs/heads/mine "$new";;
    esac"#;
    let real = perseus_core::platform::locate_git().unwrap();
    // The commit from outside runs Git with nothing of the push's environment but the
    // test's isolation: an empty HOME, no system config, the test's own global config.
    let env = local.clean_env();
    let script = format!(
        "REALGIT='{}'\nISOHOME='{}'\nISOGLOBAL='{}'\n{sneak}",
        real.path.display(),
        env["HOME"],
        env["GIT_CONFIG_GLOBAL"]
    );
    let (writer, oplog, _dir) = writer_with_git(&local, &script);
    for set_upstream in [false, true] {
        let target = to("origin", "other", set_upstream);
        let planned = writer
            .push_target(Some("mine"), Some(&target), &CancelToken::new())
            .await
            .unwrap();
        let forced = ForcedPush {
            lease: planned.tracking_oid.clone().unwrap(),
            remote: planned.remote.clone(),
            branch: planned.branch.clone(),
            source: planned.source.clone(),
            source_oid: planned.source_oid.clone(),
        };
        writer
            .push(
                None,
                Some("mine"),
                Some(&target),
                Some(&forced),
                ignore(),
                &CancelToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(tip(&origin, "other"), planned.source_oid, "{set_upstream}");
        assert_ne!(
            tip(&local, "mine"),
            planned.source_oid,
            "the commit was made"
        );
        if !set_upstream {
            assert_eq!(planned.source_oid, made);
        }
    }
    assert_eq!(
        config(&local, "branch.mine.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.mine.merge").as_deref(),
        Some("refs/heads/other")
    );
    assert!(
        commands(&oplog)
            .iter()
            .any(|c| c.contains(&format!(" -- origin {made}:refs/heads/other"))),
        "{:?}",
        commands(&oplog)
    );
}

// ---- pull ----

/// `main` is behind, ahead and behind, or in conflict with `origin/main`, for each mode.
enum Shape {
    Behind,
    Diverged,
    Conflicting,
}

/// A clone of a remote, shaped as `shape` against it (not yet fetched).
fn shaped(shape: Shape) -> (TestRepo, TestRepo) {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    match shape {
        Shape::Behind => {
            push_from_elsewhere(&origin, "main", "r.txt", b"remote\n");
        }
        Shape::Diverged => {
            push_from_elsewhere(&origin, "main", "r.txt", b"remote\n");
            local.write("l.txt", b"local\n");
            local.commit("local");
        }
        Shape::Conflicting => {
            push_from_elsewhere(&origin, "main", "a.txt", b"remote\n");
            local.write("a.txt", b"local\n");
            local.commit("local");
        }
    }
    (origin, local)
}

type Pulled = (
    Result<OpOutcome, CoreError>,
    std::sync::Arc<OpLog>,
    perseus_core::write::RepoWriter,
);

async fn pull(local: &TestRepo, mode: PullMode) -> Pulled {
    let (writer, oplog) = local.writer();
    let result = writer.pull(None, mode, ignore(), &CancelToken::new()).await;
    (result, oplog, writer)
}

#[tokio::test(flavor = "current_thread")]
async fn every_mode_fast_forwards_a_branch_that_is_behind() {
    for mode in [PullMode::FfIfPossible, PullMode::FfOnly, PullMode::Rebase] {
        let (origin, local) = shaped(Shape::Behind);
        let (result, oplog, writer) = pull(&local, mode).await;
        assert_eq!(result.unwrap(), OpOutcome::Done, "{mode:?}");
        assert_eq!(tip(&local, "main"), tip(&origin, "main"), "{mode:?}");
        // Fetch of the upstream's remote first, then the local merge or rebase.
        let all = commands(&oplog);
        let fetch = all
            .iter()
            .position(|c| c.ends_with("fetch --prune --progress -- origin"))
            .unwrap_or_else(|| panic!("{mode:?}: {all:?}"));
        let local_run = all
            .iter()
            .position(|c| c.contains(" merge ") || c.contains(" rebase "))
            .unwrap();
        assert!(fetch < local_run, "{all:?}");
        assert!(!all.iter().any(|c| c.contains(" pull ")), "{all:?}");
        let step = newest(&writer);
        assert_eq!(
            (step.kind, step.title.as_str()),
            (StepKind::Pull, "Pull main")
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_diverged_branch_merges_rebases_or_is_refused_by_fast_forward_only() {
    let (origin, local) = shaped(Shape::Diverged);
    let (result, oplog, _) = pull(&local, PullMode::FfIfPossible).await;
    assert_eq!(result.unwrap(), OpOutcome::Done);
    assert_eq!(
        local
            .git(&["rev-list", "--parents", "-n", "1", "HEAD"])
            .split(' ')
            .count(),
        3
    );
    assert!(ran(&oplog, "merge --ff --no-edit --end-of-options"));

    let (origin2, local2) = shaped(Shape::Diverged);
    let before = tip(&local2, "main");
    let (result, oplog, _) = pull(&local2, PullMode::FfOnly).await;
    let err = result.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        format!("{} {:?}", err.message, err.detail).contains("Not possible to fast-forward"),
        "{err:?}"
    );
    assert!(ran(&oplog, "merge --ff-only --no-edit --end-of-options"));
    assert_eq!(tip(&local2, "main"), before, "nothing moved");
    drop((origin, origin2));
}

#[tokio::test(flavor = "current_thread")]
async fn rebase_replays_a_diverged_branch_on_its_upstream() {
    let (origin, local) = shaped(Shape::Diverged);
    let (result, oplog, _) = pull(&local, PullMode::Rebase).await;
    assert_eq!(result.unwrap(), OpOutcome::Done);
    assert_eq!(tip(&local, "main~1"), tip(&origin, "main"));
    assert!(ran(&oplog, " rebase --end-of-options"));
}

#[tokio::test(flavor = "current_thread")]
async fn merge_and_rebase_enter_the_conflict_state_and_fast_forward_only_refuses() {
    let (_o1, local) = shaped(Shape::Conflicting);
    let (result, _, writer) = pull(&local, PullMode::FfIfPossible).await;
    assert_eq!(result.unwrap(), OpOutcome::Conflicts);
    assert!(local.path().join(".git/MERGE_HEAD").exists());
    assert!(matches!(newest(&writer).undo, UndoState::InProgress(_)));

    let (_o2, local) = shaped(Shape::Conflicting);
    let (result, _, _) = pull(&local, PullMode::Rebase).await;
    assert_eq!(result.unwrap(), OpOutcome::Conflicts);
    assert!(
        local.path().join(".git/rebase-merge").exists()
            || local.path().join(".git/rebase-apply").exists()
    );

    let (_o3, local) = shaped(Shape::Conflicting);
    let (result, _, _) = pull(&local, PullMode::FfOnly).await;
    assert_eq!(result.unwrap_err().kind, ErrorKind::GitFailed);
    assert!(!local.path().join(".git/MERGE_HEAD").exists());
}

/// The pull is one step: undo takes the branch back to where it was before the pull; what
/// was fetched stays.
#[tokio::test(flavor = "current_thread")]
async fn a_pull_is_one_step_and_undo_takes_the_branch_back() {
    let (origin, local) = shaped(Shape::Behind);
    let before = tip(&local, "main");
    let (result, _, writer) = pull(&local, PullMode::FfIfPossible).await;
    result.unwrap();
    assert_eq!(writer.steps().steps.len(), 1);
    undo_newest(&writer).await.unwrap();
    assert_eq!(tip(&local, "main"), before);
    assert_eq!(tip(&local, "origin/main"), tip(&origin, "main"));
}

/// When the pull's fetch fails nothing else runs: no merge or rebase, the branch and the
/// working tree where they were, though the copy of the upstream from an earlier fetch is
/// ahead; the step is recorded as failed.
#[tokio::test(flavor = "current_thread")]
async fn a_pull_whose_fetch_fails_runs_nothing_else() {
    for mode in [PullMode::FfIfPossible, PullMode::FfOnly, PullMode::Rebase] {
        let (origin, local) = shaped(Shape::Behind);
        // An earlier fetch left `origin/main` ahead: a merge would move `main`.
        local.git(&["fetch", "-q", "origin"]);
        assert_ne!(tip(&local, "origin/main"), tip(&local, "main"));
        // The remote is now a local folder that is gone.
        let gone = local.path().parent().unwrap().join("gone.git");
        let url = format!("file://{}", gone.display());
        local.git(&["remote", "set-url", "origin", &url]);
        local.write("a.txt", b"edited\n");
        local.write("new.txt", b"untracked\n");
        let before = (tip(&local, "main"), local.git(&["status", "--porcelain"]));

        let (result, oplog, writer) = pull(&local, mode).await;
        let err = result.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{mode:?}: {err:?}");
        assert!(
            ran(&oplog, " fetch --prune --progress -- origin"),
            "{mode:?}"
        );
        assert!(
            !ran(&oplog, " merge ") && !ran(&oplog, " rebase "),
            "{mode:?}: {:?}",
            commands(&oplog)
        );
        assert_eq!(
            (tip(&local, "main"), local.git(&["status", "--porcelain"])),
            before,
            "{mode:?}"
        );
        let step = newest(&writer);
        assert_eq!(step.kind, StepKind::Pull, "{mode:?}");
        assert!(!step.ok, "{mode:?}");
        assert_eq!(writer.steps().steps.len(), 1, "{mode:?}");
        drop(origin);
    }
}

/// A local upstream (`branch.<b>.remote` is `.`): nothing is fetched.
#[tokio::test(flavor = "current_thread")]
async fn a_pull_from_a_local_upstream_fetches_nothing() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["switch", "-q", "-c", "base"]);
    local.write("b.txt", b"b\n");
    let made = local.commit("b");
    local.git(&["switch", "-q", "-c", "feat", "main"]);
    local.git(&["branch", "--set-upstream-to=base", "feat"]);
    let (writer, oplog) = local.writer();
    let done = writer
        .pull(None, PullMode::FfOnly, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(done, OpOutcome::Done);
    assert_eq!(tip(&local, "feat"), made);
    assert!(!ran(&oplog, " fetch"), "{:?}", commands(&oplog));
}

/// The upstream's remote is fetched even when it is not the active remote.
#[tokio::test(flavor = "current_thread")]
async fn a_pull_fetches_the_upstreams_remote_not_the_active_one() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    local.git(&["fetch", "-q", "fork"]);
    local.git(&["switch", "-q", "-c", "fk", "fork/main"]);
    let moved = push_from_elsewhere(&fork, "main", "x.txt", b"x\n");
    let (writer, oplog) = local.writer();
    writer
        .pull(None, PullMode::FfOnly, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(tip(&local, "fk"), moved);
    assert!(ran(&oplog, "fetch --prune --progress -- fork"));
    assert!(!ran(&oplog, "-- origin"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_pull_with_no_upstream_is_refused() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["switch", "-q", "-c", "feat"]);
    let (writer, oplog) = local.writer();
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert_eq!(err.message, "feat has no upstream. Set one from its menu.");
    assert!(!ran(&oplog, " fetch"));
}

/// A branch that is not checked out pulls from its upstream, wherever that is.
#[tokio::test(flavor = "current_thread")]
async fn a_branch_not_checked_out_pulls_from_its_upstream_by_fast_forward() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    local.git(&["fetch", "-q", "fork"]);
    local.git(&["branch", "fk", "fork/main"]);
    local.git(&["branch", "--set-upstream-to=fork/main", "fk"]);
    let moved = push_from_elsewhere(&fork, "main", "x.txt", b"x\n");
    let (writer, oplog) = local.writer();
    writer
        .pull_branch(
            None,
            "fk",
            PullMode::FfIfPossible,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(tip(&local, "fk"), moved);
    assert!(ran(&oplog, "-- fork refs/heads/main"));
    // With no upstream: refused.
    local.git(&["branch", "loose", "main"]);
    let err = writer
        .pull_branch(
            None,
            "loose",
            PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.message, "loose has no upstream. Set one from its menu.");
}

// ---- fetch ----

/// Fetch all: one run per remote; a remote whose folder is gone fails and is named, the
/// other is still fetched.
#[tokio::test(flavor = "current_thread")]
async fn fetch_all_fetches_every_remote_and_names_the_one_that_failed() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "aaa-gone", &fork);
    add_remote(&local, "fork", &fork);
    local.git(&[
        "remote",
        "set-url",
        "aaa-gone",
        "file:///nonexistent/perseus/gone.git",
    ]);
    let moved = push_from_elsewhere(&origin, "main", "x.txt", b"x\n");
    let (writer, oplog) = local.writer();
    let err = writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert!(err.message.contains("aaa-gone"), "{err:?}");
    assert!(
        !err.message.contains("origin") && !err.message.contains("fork"),
        "{err:?}"
    );
    assert_eq!(tip(&local, "origin/main"), moved);
    assert!(has_ref(&local, "refs/remotes/fork/main"));
    let fetches: Vec<String> = commands(&oplog)
        .into_iter()
        .filter(|c| c.contains(" fetch "))
        .collect();
    assert_eq!(fetches.len(), 3, "{fetches:?}");
    assert!(
        fetches
            .iter()
            .all(|c| c.contains("fetch --prune --progress -- "))
    );
    assert!(!fetches.iter().any(|c| c.contains("--all")));
    // Each remote's run is noted, once, for the app to tell which failed.
    let runs: Vec<(String, bool, bool)> = writer
        .take_remote_runs(None)
        .into_iter()
        .map(|r| (r.remote, r.push, r.ok))
        .collect();
    assert_eq!(
        runs,
        [
            ("aaa-gone".to_string(), false, false),
            ("fork".to_string(), false, true),
            ("origin".to_string(), false, true),
        ]
    );
    assert!(writer.take_remote_runs(None).is_empty());
    let step = newest(&writer);
    assert_eq!(
        (step.kind, step.title.as_str()),
        (StepKind::Fetch, "Fetch all remotes")
    );
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::NothingToUndo));
}

#[tokio::test(flavor = "current_thread")]
async fn fetch_one_remote() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    let (writer, oplog) = local.writer();
    writer
        .fetch_remote(None, "fork", ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(has_ref(&local, "refs/remotes/fork/main"));
    assert!(!ran(&oplog, "-- origin"));
    let step = newest(&writer);
    assert_eq!(
        (step.kind, step.title.as_str()),
        (StepKind::Fetch, "Fetch fork")
    );
    for name in ["nope", "Fork", "-x"] {
        let err = writer
            .fetch_remote(None, name, ignore(), &CancelToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{name}");
    }
}

/// Auto fetch fetches every remote.
#[tokio::test(flavor = "current_thread")]
async fn the_background_fetch_fetches_every_remote() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    let (writer, _) = local.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(
        matches!(
            outcome,
            perseus_core::write::background_fetch::BackgroundFetch::Changed { .. }
        ),
        "{outcome:?}"
    );
    assert!(has_ref(&local, "refs/remotes/fork/main"));
}

// ---- upstream ----

#[tokio::test(flavor = "current_thread")]
async fn set_change_and_unset_an_upstream_with_undo() {
    let origin = remote_with_commit();
    let fork = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    add_remote(&local, "fork", &fork);
    local.git(&["fetch", "-q", "fork"]);
    local.git(&["branch", "feat", "main"]);
    let (writer, oplog) = local.writer();

    writer.set_upstream("feat", "origin", "main").await.unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/main")
    );
    assert!(ran(&oplog, "branch --set-upstream-to=origin/main -- feat"));
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::SetUpstream);
    assert_eq!(step.title, "Set upstream of feat to origin/main");
    assert_eq!(step.undo, UndoState::CanBeUndone);

    writer.set_upstream("feat", "fork", "main").await.unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("fork")
    );
    let info = refs::list(&local.repo()).unwrap();
    let feat = info.locals.iter().find(|b| b.name == "feat").unwrap();
    assert_eq!(
        feat.upstream_kind,
        Some(Upstream::Remote {
            remote: "fork".into(),
            branch: "main".into()
        })
    );

    undo_newest(&writer).await.unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/main")
    );

    writer.unset_upstream("feat").await.unwrap();
    assert_eq!(config(&local, "branch.feat.remote"), None);
    assert_eq!(config(&local, "branch.feat.merge"), None);
    assert!(ran(&oplog, "branch --unset-upstream -- feat"));
    let step = newest(&writer);
    assert_eq!(
        (step.kind, step.title.as_str()),
        (StepKind::UnsetUpstream, "Remove upstream of feat")
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/main")
    );

    // Back to none: the first set undone.
    writer.unset_upstream("feat").await.unwrap();
    writer.set_upstream("feat", "origin", "main").await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(config(&local, "branch.feat.remote"), None);
    assert_eq!(config(&local, "branch.feat.merge"), None);
}

/// A writer of `repo` whose log calls `on_entry` with each command as it is logged (once
/// it has ended), and that log.
fn writer_watching(
    repo: &TestRepo,
    on_entry: impl Fn(&str) + Send + Sync + 'static,
) -> (perseus_core::write::RepoWriter, std::sync::Arc<OpLog>) {
    let oplog = std::sync::Arc::new(OpLog::new(move |e| on_entry(&e.command)));
    let runner = perseus_core::write::GitRunner::new(
        perseus_core::platform::locate_git().expect("locate git"),
        perseus_core::write::EnvSource::fixed(repo.clean_env()),
        oplog.clone(),
        None,
        None,
    );
    let writer = perseus_core::write::RepoWriter::new(repo.repo(), std::sync::Arc::new(runner), 1);
    (writer, oplog)
}

/// Sets the upstream of `feat` (no upstream yet) to `origin/later`, a branch not fetched
/// here, so by the two `git config` writes, inside a cancellable write whose token is
/// cancelled once a logged command contains `cancel_after`. The write's result and the
/// commands it logged.
async fn set_by_config_cancelled_after(
    local: &TestRepo,
    cancel_after: &'static str,
) -> (Result<(), CoreError>, Vec<String>) {
    let token = CancelToken::new();
    let fire = token.clone();
    let (writer, oplog) = writer_watching(local, move |command| {
        if command.contains(cancel_after) {
            fire.cancel();
        }
    });
    let result = perseus_core::write::cancellable(
        token.clone(),
        writer.set_upstream("feat", "origin", "later"),
    )
    .await;
    assert!(token.is_cancelled(), "the cancel fired");
    (result, commands(&oplog))
}

/// A cancel that lands after the first of the two `git config` writes of the config route
/// does not split them: both settings are written.
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_between_the_two_config_writes_leaves_both_written() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let (result, _) = set_by_config_cancelled_after(&local, "-- branch.feat.remote origin").await;
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/later"),
        "never the new remote without its merge value"
    );
    // Too late to stop: the write ended as it would have.
    result.unwrap();
}

/// A cancel that lands before the first `git config` write of the config route (after
/// the name check, the last command that may be stopped) writes nothing and answers
/// `Cancelled`: no `git config` write is started. The writes run with a token that never
/// fires, so only the check before them stops them.
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_before_the_config_writes_writes_nothing() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let (err, logged) = set_by_config_cancelled_after(&local, "check-ref-format").await;
    let err = err.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled, "{err:?}");
    assert!(
        !logged.iter().any(|c| c.contains("config --local")),
        "{logged:?}"
    );
    assert_eq!(config(&local, "branch.feat.remote"), None);
    assert_eq!(config(&local, "branch.feat.merge"), None);
}

/// A writer for `repo` whose Git children read their global configuration from a FIFO, fed
/// by a thread: once a logged command contains `arm_after` (from the start when `None`), the
/// next Git child that opens the FIFO is held there, unable to write anything, while
/// `token` is cancelled; after [`HOLD`] it gets the global file's content and goes on
/// unless it was ended. So the cancel lands while that child is running, before it writes.
/// The thread stops when the returned flag is set.
#[cfg(unix)]
fn writer_holding_a_child(
    repo: &TestRepo,
    arm_after: Option<&'static str>,
    token: CancelToken,
) -> (
    perseus_core::write::RepoWriter,
    std::sync::Arc<OpLog>,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let global = repo
        .isolation_env()
        .into_iter()
        .find(|(k, _)| k == "GIT_CONFIG_GLOBAL")
        .map(|(_, v)| std::path::PathBuf::from(v))
        .unwrap();
    let content = std::fs::read(&global).unwrap_or_default();
    let fifo = global.with_file_name("gitconfig.fifo");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let armed = Arc::new(AtomicBool::new(arm_after.is_none()));
    let stop = Arc::new(AtomicBool::new(false));
    {
        let (armed, stop, fifo) = (armed.clone(), stop.clone(), fifo.clone());
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                // Opens only while a Git child is waiting to read it.
                let Ok(mut file) = std::fs::OpenOptions::new()
                    .write(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&fifo)
                else {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    continue;
                };
                if armed.swap(false, Ordering::SeqCst) {
                    token.cancel();
                    std::thread::sleep(HOLD);
                }
                let _ = std::io::Write::write_all(&mut file, &content);
            }
        });
    }
    let on_log = armed.clone();
    let oplog = Arc::new(OpLog::new(move |e| {
        if arm_after.is_some_and(|needle| e.command.contains(needle)) {
            on_log.store(true, Ordering::SeqCst);
        }
    }));
    let fifo = fifo.to_string_lossy().into_owned();
    let runner = perseus_core::write::GitRunner::new(
        perseus_core::platform::locate_git().expect("locate git"),
        perseus_core::write::EnvSource::fixed(
            repo.clean_env_with(&[("GIT_CONFIG_GLOBAL", fifo.as_str())]),
        ),
        oplog.clone(),
        None,
        None,
    );
    let writer = perseus_core::write::RepoWriter::new(repo.repo(), Arc::new(runner), 1);
    (writer, oplog, stop)
}

/// How long [`writer_holding_a_child`] holds the Git child after the cancel: long enough
/// for a cancel that could stop it to end it first.
#[cfg(unix)]
const HOLD: std::time::Duration = std::time::Duration::from_millis(500);

/// A cancel that lands while `git branch --set-upstream-to` runs (the one-command route,
/// `origin/main` fetched here) does not stop it: both settings are written and the write
/// answers as finished.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_during_set_upstream_to_leaves_both_written() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let token = CancelToken::new();
    let (writer, oplog, stop) =
        writer_holding_a_child(&local, Some("check-ref-format"), token.clone());
    let result = perseus_core::write::cancellable(
        token.clone(),
        writer.set_upstream("feat", "origin", "main"),
    )
    .await;
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(token.is_cancelled(), "the cancel fired");
    result.unwrap();
    assert!(ran(&oplog, "branch --set-upstream-to=origin/main -- feat"));
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/main")
    );
}

/// A cancel that lands while `git branch --unset-upstream` runs does not stop it: both
/// settings are removed and the write answers as finished.
#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_during_unset_upstream_leaves_both_removed() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "--set-upstream-to=origin/main", "main"]);
    let token = CancelToken::new();
    let (writer, oplog, stop) = writer_holding_a_child(&local, None, token.clone());
    let result =
        perseus_core::write::cancellable(token.clone(), writer.unset_upstream("main")).await;
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(token.is_cancelled(), "the cancel fired");
    result.unwrap();
    assert!(ran(&oplog, "branch --unset-upstream -- main"));
    assert_eq!(config(&local, "branch.main.remote"), None);
    assert_eq!(config(&local, "branch.main.merge"), None);
}

/// A cancel that lands before `git branch --set-upstream-to` (after the name check, the
/// last command that may be stopped) writes nothing: the write is not started.
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_before_set_upstream_to_writes_nothing() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let token = CancelToken::new();
    let fire = token.clone();
    let (writer, oplog) = writer_watching(&local, move |command| {
        if command.contains("check-ref-format") {
            fire.cancel();
        }
    });
    let err = perseus_core::write::cancellable(
        token.clone(),
        writer.set_upstream("feat", "origin", "main"),
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled, "{err:?}");
    assert!(!ran(&oplog, "--set-upstream-to"), "{:?}", commands(&oplog));
    assert_eq!(config(&local, "branch.feat.remote"), None);
}

/// A cancel that lands before `git branch --unset-upstream`, while the write waits for its
/// turn, removes nothing.
#[tokio::test(flavor = "current_thread")]
async fn a_cancel_before_unset_upstream_removes_nothing() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "--set-upstream-to=origin/main", "main"]);
    let (writer, oplog) = writer_watching(&local, |_| {});
    let token = CancelToken::new();
    token.cancel();
    let err = perseus_core::write::cancellable(token, writer.unset_upstream("main"))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled, "{err:?}");
    assert!(commands(&oplog).is_empty(), "{:?}", commands(&oplog));
    assert_eq!(
        config(&local, "branch.main.remote").as_deref(),
        Some("origin")
    );
}

/// The undo of an upstream set by the config route (a branch the remote does not have
/// yet): the earlier settings come back through `git config --local --add`, after `--`.
#[tokio::test(flavor = "current_thread")]
async fn undo_of_an_upstream_set_by_the_config_route() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let (writer, oplog) = local.writer();
    writer.set_upstream("feat", "origin", "main").await.unwrap();
    writer
        .set_upstream("feat", "origin", "later")
        .await
        .unwrap();
    assert!(ran(
        &oplog,
        "config --local --replace-all -- branch.feat.merge refs/heads/later"
    ));
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    let lines: Vec<String> = plan.lines.into_iter().map(|l| l.text).collect();
    assert_eq!(lines, ["Makes origin/main the upstream of feat again."]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/main")
    );
    assert!(ran(
        &oplog,
        "config --local --add -- branch.feat.merge refs/heads/main"
    ));
}

/// An earlier upstream whose values fail the shape rule (a remote outside the name rule,
/// a merge value that is not `refs/heads/NAME`) is not kept: Set upstream and Remove
/// upstream cannot be undone, and the value reaches no command, record or sentence.
#[tokio::test(flavor = "current_thread")]
async fn an_earlier_upstream_outside_the_rule_makes_the_upstream_steps_final() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let (writer, oplog) = local.writer();
    for (remote, merge) in [
        ("ghp_made_up\u{202e}", "refs/heads/main"),
        ("origin", "main\u{202e}x"),
        ("origin", "refs/heads/-x"),
        ("origin", "refs/heads/a..b"),
    ] {
        local.git(&["config", "branch.feat.remote", remote]);
        local.git(&["config", "branch.feat.merge", merge]);
        writer.set_upstream("feat", "origin", "main").await.unwrap();
        let step = newest(&writer);
        assert_eq!(step.kind, StepKind::SetUpstream, "{remote} {merge}");
        assert_eq!(
            step.undo,
            UndoState::Cannot(CannotUndo::UpstreamNotKept),
            "{remote} {merge}"
        );

        local.git(&["config", "branch.feat.remote", remote]);
        local.git(&["config", "branch.feat.merge", merge]);
        writer.unset_upstream("feat").await.unwrap();
        let step = newest(&writer);
        assert_eq!(step.kind, StepKind::UnsetUpstream, "{remote} {merge}");
        assert_eq!(
            step.undo,
            UndoState::Cannot(CannotUndo::UpstreamNotKept),
            "{remote} {merge}"
        );
        for command in commands(&oplog) {
            assert!(!command.contains('\u{202e}'), "{command}");
            assert!(!command.contains("ghp_made_up"), "{command}");
        }
    }
    // A local upstream (`.`) is kept, and its undo puts it back.
    local.git(&["config", "branch.feat.remote", "."]);
    local.git(&["config", "branch.feat.merge", "refs/heads/main"]);
    writer.unset_upstream("feat").await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    undo_newest(&writer).await.unwrap();
    assert_eq!(config(&local, "branch.feat.remote").as_deref(), Some("."));
}

/// A writer on `repo` whose `git` is a wrapper script: `script` (shell, `$*` is the whole
/// command line) runs first and may end the run; otherwise the real Git runs.
fn writer_with_git(
    repo: &TestRepo,
    script: &str,
) -> (
    perseus_core::write::RepoWriter,
    std::sync::Arc<OpLog>,
    tempfile::TempDir,
) {
    let dir = tempfile::tempdir().unwrap();
    let real = perseus_core::platform::locate_git().unwrap();
    let wrapper = dir.path().join("git");
    crate::common::write_executable(
        &wrapper,
        &format!(
            "#!/bin/sh\n{script}\nexec '{}' \"$@\"\n",
            real.path.display()
        ),
    );
    let env = repo.clean_env();
    let git = perseus_core::platform::GitLocation {
        path: wrapper,
        version: real.version,
    };
    let oplog = std::sync::Arc::new(OpLog::new(|_| {}));
    let runner = perseus_core::write::GitRunner::new(
        git,
        perseus_core::write::EnvSource::fixed(env),
        oplog.clone(),
        None,
        None,
    );
    (
        perseus_core::write::RepoWriter::new(repo.repo(), std::sync::Arc::new(runner), 1),
        oplog,
        dir,
    )
}

/// A forced push that sets the upstream went through even when the upstream cannot be
/// written after it: the push's step is filed as the push that happened (it left this
/// machine), and the answer is a notice that says the push went through.
#[tokio::test(flavor = "current_thread")]
async fn a_forced_push_whose_upstream_write_fails_is_still_the_push_that_happened() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    push_from_elsewhere(&origin, "other", "o.txt", b"o\n");
    local.git(&["fetch", "-q", "origin"]);
    local.git(&["switch", "-q", "-c", "mine"]);
    local.write("m.txt", b"m\n");
    let made = local.commit("m");
    let fail_upstream = r#"case "$*" in *"--set-upstream-to"*|*"-- branch.mine."*) echo "error: could not lock config file" >&2; exit 255;; esac"#;
    let (writer, _oplog, _dir) = writer_with_git(&local, fail_upstream);
    let target = to("origin", "other", true);
    let planned = writer
        .push_target(Some("mine"), Some(&target), &CancelToken::new())
        .await
        .unwrap();
    let forced = ForcedPush {
        lease: planned.tracking_oid.clone().unwrap(),
        remote: planned.remote.clone(),
        branch: planned.branch.clone(),
        source: planned.source.clone(),
        source_oid: planned.source_oid.clone(),
    };
    let notice = writer
        .push(
            None,
            Some("mine"),
            Some(&target),
            Some(&forced),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap()
        .expect("a notice");
    assert_eq!(
        notice.message,
        "Pushed mine to origin, but could not make it the upstream."
    );
    assert!(
        notice
            .detail
            .as_deref()
            .unwrap_or_default()
            .contains("could not lock"),
        "{notice:?}"
    );
    assert_eq!(tip(&origin, "other"), made);
    assert_eq!(config(&local, "branch.mine.remote"), None);
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Push);
    assert!(step.ok, "{step:?}");
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::LeftThisMachine));
}

/// The config route writes two settings. When the second write fails, the first is put
/// back as it was: the branch never keeps a new remote with its old merge value. The values
/// put back reach the log as `<value>` only.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_second_write_of_the_config_route_puts_the_first_back() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["remote", "add", "fork", "/nowhere"]);
    local.git(&["branch", "feat", "main"]);
    let fail_merge = r#"case "$*" in *"-- branch.feat.merge "*) echo "error: could not lock config file" >&2; exit 255;; esac"#;
    let (writer, oplog, _dir) = writer_with_git(&local, fail_merge);

    // No upstream before: none after.
    let err = writer
        .set_upstream("feat", "origin", "later")
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(config(&local, "branch.feat.remote"), None);
    assert_eq!(config(&local, "branch.feat.merge"), None);
    assert!(ran(
        &oplog,
        "config --local --unset-all -- branch.feat.remote"
    ));

    // An upstream before (two values of remote written by hand): both come back, in order.
    local.git(&["config", "branch.feat.remote", "fork"]);
    local.git(&["config", "--add", "branch.feat.remote", "fork"]);
    local.git(&["config", "branch.feat.merge", "refs/heads/main"]);
    writer
        .set_upstream("feat", "origin", "later")
        .await
        .unwrap_err();
    assert_eq!(
        local.git(&["config", "--get-all", "branch.feat.remote"]),
        "fork\nfork"
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/main")
    );
    assert!(ran(
        &oplog,
        "config --local --replace-all -- branch.feat.remote <value>"
    ));
    assert!(ran(
        &oplog,
        "config --local --add -- branch.feat.remote <value>"
    ));
    assert!(
        !ran(&oplog, "branch.feat.remote fork"),
        "{:?}",
        commands(&oplog)
    );
}

/// An earlier `branch.<b>.remote` the config route cannot carry (an address with a
/// password, a setting with no value, one that is not text) is never written back: it
/// already meant "no upstream", so the setting is unset, and the value reaches no command
/// line, no log line and no step's record.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_config_route_never_writes_back_an_earlier_remote_outside_the_rule() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let record = tempfile::tempdir().unwrap();
    let args = record.path().join("args");
    let script = format!(
        r#"printf '%s\n' "$*" >> '{}'
case "$*" in *"-- branch.feat.merge "*) echo "error: could not lock config file" >&2; exit 255;; esac"#,
        args.display()
    );
    let (writer, oplog, _dir) = writer_with_git(&local, &script);
    let config_file = local.path().join(".git/config");
    let append = |text: &[u8]| {
        use std::io::Write;
        std::fs::OpenOptions::new()
            .append(true)
            .open(&config_file)
            .unwrap()
            .write_all(text)
            .unwrap();
    };
    let cases: [(&str, &[u8]); 2] = [
        (
            "an address with a password",
            b"[branch \"feat\"]\n\tremote = https://u:s3cret@host/r\n\tmerge = refs/heads/main\n",
        ),
        (
            "not text",
            b"[branch \"feat\"]\n\tremote = or\xffigin\n\tmerge = refs/heads/main\n",
        ),
    ];
    for (case, setting) in cases {
        let _ = local.try_git(&["config", "--remove-section", "branch.feat"]);
        append(setting);
        let err = writer
            .set_upstream("feat", "origin", "later")
            .await
            .unwrap_err();
        assert!(err.message.contains("could not lock"), "{case}: {err:?}");
        assert_eq!(config(&local, "branch.feat.remote"), None, "{case}");
        assert_eq!(
            config(&local, "branch.feat.merge").as_deref(),
            Some("refs/heads/main"),
            "{case}"
        );
    }
    // A setting with no value: Git refuses the configuration before anything is written.
    let _ = local.try_git(&["config", "--remove-section", "branch.feat"]);
    append(b"[branch \"feat\"]\n\tremote\n\tmerge = refs/heads/main\n");
    let err = writer
        .set_upstream("feat", "origin", "later")
        .await
        .unwrap_err();
    assert!(err.message.contains("missing value"), "{err:?}");
    let ran_args = std::fs::read_to_string(&args).unwrap();
    assert!(
        ran_args.contains("--unset-all -- branch.feat.remote"),
        "{ran_args}"
    );
    assert!(!ran_args.contains("--add"), "{ran_args}");
    let shown = format!("{ran_args}\n{:?}\n{:?}", oplog.list(), writer.steps());
    assert!(!shown.contains("s3cret"), "{shown}");
}

/// An upstream to a branch the remote does not have yet: the two settings are written,
/// and the next push goes there.
#[tokio::test(flavor = "current_thread")]
async fn an_upstream_to_a_branch_not_yet_on_the_remote() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    local.git(&["switch", "-q", "-c", "feat"]);
    local.write("f.txt", b"f\n");
    let made = local.commit("f");
    let (writer, oplog) = local.writer();
    writer
        .set_upstream("feat", "origin", "later")
        .await
        .unwrap();
    assert_eq!(
        config(&local, "branch.feat.remote").as_deref(),
        Some("origin")
    );
    assert_eq!(
        config(&local, "branch.feat.merge").as_deref(),
        Some("refs/heads/later")
    );
    assert!(!ran(&oplog, "--set-upstream-to"));
    assert!(ran(
        &oplog,
        "config --local --replace-all -- branch.feat.merge refs/heads/later"
    ));
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(tip(&origin, "later"), made);
    // The push published the branch: the step that set the upstream waits below it.
    assert!(matches!(
        writer.steps().target,
        perseus_core::steps::UndoTarget::Blocked { .. }
    ));
}

#[tokio::test(flavor = "current_thread")]
async fn set_upstream_refuses_what_is_not_listed_or_valid() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    let (writer, oplog) = local.writer();
    for (branch, remote, name) in [
        ("nope", "origin", "main"),
        ("main", "nope", "main"),
        ("main", "Origin", "main"),
        ("main", "origin", "-x"),
        ("main", "origin", "a..b"),
    ] {
        let err = writer.set_upstream(branch, remote, name).await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{branch} {remote} {name}");
    }
    assert!(!ran(&oplog, "--set-upstream-to"));
    assert!(!ran(&oplog, "git config"));
}

// ---- delete a remote branch ----

#[tokio::test(flavor = "current_thread")]
async fn delete_a_remote_branch_with_a_lease() {
    let origin = remote_with_commit();
    push_from_elsewhere(&origin, "gone", "g.txt", b"g\n");
    let local = TestRepo::clone_from(&origin);
    let seen = tip(&local, "refs/remotes/origin/gone");
    let (writer, oplog) = local.writer();
    writer
        .delete_remote_branch(None, "origin", "gone", &seen, |_| {}, &CancelToken::new())
        .await
        .unwrap();
    assert!(!has_ref(&origin, "refs/heads/gone"));
    assert!(!has_ref(&local, "refs/remotes/origin/gone"));
    assert!(
        commands(&oplog).iter().any(|c| c.ends_with(&format!(
            "push --progress --porcelain --force-with-lease=refs/heads/gone:{seen} -- origin :refs/heads/gone"
        ))),
        "{:?}",
        commands(&oplog)
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::DeleteRemoteBranch);
    assert_eq!(step.title, "Delete origin/gone");
    assert_eq!(step.undo, UndoState::Cannot(CannotUndo::LeftThisMachine));
}

/// The delete is an operation like every other push: its token stops a push that hangs
/// (here in a `pre-push` hook), the remote branch stays, and the turn is free again.
#[tokio::test(flavor = "current_thread")]
async fn a_hanging_delete_of_a_remote_branch_can_be_cancelled() {
    let origin = remote_with_commit();
    push_from_elsewhere(&origin, "gone", "g.txt", b"g\n");
    let local = TestRepo::clone_from(&origin);
    let seen = tip(&local, "refs/remotes/origin/gone");
    let marker = local.path().join("hook-started");
    local.hook(
        "pre-push",
        &format!("#!/bin/sh\ntouch '{}'\nexec sleep 30\n", marker.display()),
    );
    let (writer, _) = local.writer();
    let cancel = CancelToken::new();
    let started = std::time::Instant::now();
    let watcher = {
        let cancel = cancel.clone();
        async move {
            for _ in 0..400 {
                if marker.exists() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
            }
            cancel.cancel();
        }
    };
    let (result, ()) = tokio::join!(
        writer.delete_remote_branch(Some("op-1"), "origin", "gone", &seen, ignore(), &cancel),
        watcher,
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
    assert!(has_ref(&origin, "refs/heads/gone"));
    // The write turn is free: the next write runs.
    writer.set_upstream("main", "origin", "main").await.unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn a_moved_remote_branch_is_not_deleted() {
    let origin = remote_with_commit();
    push_from_elsewhere(&origin, "x", "g.txt", b"g\n");
    let local = TestRepo::clone_from(&origin);
    let seen = tip(&local, "refs/remotes/origin/x");
    let (writer, oplog) = local.writer();
    // What the person saw is not what the core reads now.
    let err = writer
        .delete_remote_branch(
            None,
            "origin",
            "x",
            &tip(&local, "main"),
            |_| {},
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed);
    assert!(!ran(&oplog, " push "));
    // The server's branch moved since the last fetch: the lease refuses.
    let moved = push_from_elsewhere(&origin, "x", "h.txt", b"h\n");
    let err = writer
        .delete_remote_branch(None, "origin", "x", &seen, |_| {}, &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(tip(&origin, "x"), moved);
}

#[tokio::test(flavor = "current_thread")]
async fn head_and_names_not_listed_are_never_deleted() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    let main = tip(&local, "origin/main");
    let (writer, oplog) = local.writer();
    for (remote, name) in [
        ("origin", "HEAD"),
        ("origin", "nope"),
        ("nope", "main"),
        ("Origin", "main"),
        ("origin", "-main"),
    ] {
        let err = writer
            .delete_remote_branch(None, remote, name, &main, |_| {}, &CancelToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{remote} {name}");
    }
    assert!(!ran(&oplog, " push "));
    assert!(has_ref(&origin, "refs/heads/main"));
}

/// A listed remote whose name could hold a secret (Git allows `@`): the delete's refusals
/// name the branch only, never the remote, and the step keeps no remote name.
#[tokio::test(flavor = "current_thread")]
async fn a_delete_refusal_never_quotes_a_remote_name_that_could_hold_a_secret() {
    let origin = remote_with_commit();
    push_from_elsewhere(&origin, "x", "g.txt", b"g\n");
    let local = TestRepo::clone_from(&origin);
    local.git(&["remote", "add", "tok@en", &origin.url()]);
    local.git(&["fetch", "-q", "tok@en"]);
    let main = tip(&local, "refs/remotes/tok@en/main");
    let (writer, _) = local.writer();
    let never = CancelToken::new();
    for name in ["HEAD", "gone", "x"] {
        let err = writer
            .delete_remote_branch(None, "tok@en", name, &main, ignore(), &never)
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{name}");
        assert!(!err.message.contains("tok@en"), "{name}: {}", err.message);
        assert_eq!(newest(&writer).title, "Delete a remote branch", "{name}");
    }
}

/// A name the interface sent that is not a branch name is never quoted back, nor kept in
/// the step's title.
#[tokio::test(flavor = "current_thread")]
async fn a_delete_refusal_never_quotes_a_name_that_is_not_a_branch_name() {
    let origin = remote_with_commit();
    let local = TestRepo::clone_from(&origin);
    let main = tip(&local, "origin/main");
    let (writer, oplog) = local.writer();
    for name in ["-main", "a..b", "ghp_SECRET:x", "x\ny", ""] {
        let err = writer
            .delete_remote_branch(None, "origin", name, &main, |_| {}, &CancelToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{name:?}");
        assert_eq!(
            err.message,
            "There is no such branch on origin now: it may have been deleted already. Fetch \
             to see the remote's branches.",
            "{name:?}"
        );
        assert!(!format!("{err:?}").contains("ghp_"), "{err:?}");
        assert_eq!(newest(&writer).title, "Delete a remote branch", "{name:?}");
    }
    assert!(!ran(&oplog, " push "));
}

// ---- the pull request context ----

/// The pull request's repository is the remote the current branch's upstream is on;
/// with no upstream, the active remote. Nothing here contacts a server.
#[test]
fn the_pull_request_context_follows_the_upstreams_remote() {
    let local = TestRepo::new();
    local.write("a.txt", b"a\n");
    local.commit("a");
    local.git(&["remote", "add", "origin", "https://github.com/octo/app.git"]);
    local.git(&["remote", "add", "fork", "https://github.com/me/app.git"]);
    let head = || {
        perseus_core::read::pull_request::pr_head(&local.repo())
            .unwrap()
            .unwrap()
    };
    assert_eq!(head().repo.owner, "octo");
    local.git(&["config", "branch.main.remote", "fork"]);
    local.git(&["config", "branch.main.merge", "refs/heads/trunk"]);
    let now = head();
    assert_eq!(now.repo.owner, "me");
    assert_eq!(now.remote, "fork");
    assert_eq!(now.remote_branch, "trunk");
}

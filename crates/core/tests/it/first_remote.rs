//! The first remote's branches matched by name (`match_upstreams`): each local branch with
//! no upstream setting at all gets the same-named branch of the repository's only remote as
//! its upstream, in one step that can be undone. Remotes are local bare repositories over
//! `file://`.

use crate::common::{TestRepo, newest, undo_newest};
use memegit_core::ErrorKind;
use memegit_core::steps::{StepKind, UndoState};
use memegit_core::write::RepoWriter;

/// A bare remote with branches `main`, `feat`, `-x` and `elsewhere`, and a clone of it
/// whose `origin` is removed and added again by hand (as an add would leave it: no
/// upstreams), then fetched. Local branches: `main`, `feat`, `-x`, `only-local`, `tracked`
/// (upstream on itself, `.`) and `broken` (only `branch.broken.merge`).
fn first_remote() -> (TestRepo, TestRepo) {
    let origin = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&origin);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    for b in ["main", "feat", "elsewhere", "tracked", "broken"] {
        seed.git(&["push", "-q", "origin", &format!("HEAD:refs/heads/{b}")]);
    }
    // A branch name Git would read as an option, on the server and here.
    seed.git(&["push", "-q", "origin", "HEAD:refs/heads/-x"]);
    let local = TestRepo::clone_from(&origin);
    local.git(&["remote", "remove", "origin"]);
    local.git(&["remote", "add", "origin", &origin.url()]);
    local.git(&["fetch", "-q", "origin"]);
    for b in ["feat", "only-local", "tracked", "broken"] {
        local.git(&["branch", "-q", "--no-track", b]);
    }
    local.git(&["update-ref", "refs/heads/-x", "HEAD"]);
    local.git(&["config", "branch.tracked.remote", "."]);
    local.git(&["config", "branch.tracked.merge", "refs/heads/main"]);
    local.git(&["config", "branch.broken.merge", "refs/heads/broken"]);
    (origin, local)
}

/// `branch.<b>.remote` and `.merge`, as `git config` reads them; `None` when unset.
fn upstream(repo: &TestRepo, b: &str) -> (Option<String>, Option<String>) {
    let get = |var: &str| {
        let key = format!("branch.{b}.{var}");
        repo.try_git(&["config", "--get", &key])
            .then(|| repo.git(&["config", "--get", &key]))
    };
    (get("remote"), get("merge"))
}

fn set(remote: &str, b: &str) -> (Option<String>, Option<String>) {
    (Some(remote.into()), Some(format!("refs/heads/{b}")))
}

fn steps(writer: &RepoWriter) -> usize {
    writer.steps().steps.len()
}

#[tokio::test(flavor = "current_thread")]
async fn each_branch_without_an_upstream_gets_the_same_named_branch_of_the_only_remote() {
    let (_origin, local) = first_remote();
    let (writer, oplog) = local.writer();
    assert_eq!(writer.match_upstreams("origin").await.unwrap(), 2);
    assert_eq!(upstream(&local, "main"), set("origin", "main"));
    assert_eq!(upstream(&local, "feat"), set("origin", "feat"));
    // No remote branch of that name: left alone.
    assert_eq!(upstream(&local, "only-local"), (None, None));
    // Any upstream setting, even a broken one: left alone.
    assert_eq!(upstream(&local, "tracked"), set(".", "main"));
    assert_eq!(
        upstream(&local, "broken"),
        (None, Some("refs/heads/broken".into()))
    );
    // A name that would not pass the rules is skipped, not an error, and never reaches Git.
    assert_eq!(upstream(&local, "-x"), (None, None));
    assert!(
        oplog.list().iter().all(|e| !e.command.contains("-x")),
        "{:?}",
        oplog.list()
    );

    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::MatchUpstreams);
    assert_eq!(step.title, "Match branches with origin by name");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_eq!(steps(&writer), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_is_matched_and_no_step_is_filed_unless_it_is_the_only_remote() {
    let (_origin, local) = first_remote();
    let other = TestRepo::new_bare();
    local.git(&["remote", "add", "other", &other.url()]);
    let (writer, oplog) = local.writer();
    for name in ["origin", "other"] {
        assert_eq!(writer.match_upstreams(name).await.unwrap(), 0);
    }
    assert_eq!(upstream(&local, "main"), (None, None));
    assert_eq!(steps(&writer), 0);
    assert!(oplog.list().is_empty(), "{:?}", oplog.list());

    // The only remote, but not the name sent: nothing either.
    local.git(&["remote", "remove", "other"]);
    assert_eq!(writer.match_upstreams("other").await.unwrap(), 0);
    assert_eq!(writer.match_upstreams("origin\n").await.unwrap(), 0);
    assert_eq!(steps(&writer), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_to_match_files_no_step() {
    let (_origin, local) = first_remote();
    local.git(&["branch", "-q", "--set-upstream-to=origin/main", "main"]);
    local.git(&["branch", "-q", "--set-upstream-to=origin/feat", "feat"]);
    let (writer, oplog) = local.writer();
    assert_eq!(writer.match_upstreams("origin").await.unwrap(), 0);
    assert_eq!(steps(&writer), 0);
    assert!(oplog.list().is_empty(), "{:?}", oplog.list());
}

#[tokio::test(flavor = "current_thread")]
async fn undo_removes_exactly_the_upstreams_it_set_that_are_still_as_it_set_them() {
    let (_origin, local) = first_remote();
    let (writer, _) = local.writer();
    assert_eq!(writer.match_upstreams("origin").await.unwrap(), 2);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        ["Removes the upstreams set by matching names: feat, main."]
    );

    // `feat`'s upstream changed by hand since: kept as it is now.
    local.git(&["config", "branch.feat.merge", "refs/heads/elsewhere"]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        [
            "Removes the upstream of main set by matching names.",
            "feat was changed since and stays as it is.",
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(upstream(&local, "main"), (None, None));
    assert_eq!(
        upstream(&local, "feat"),
        (Some("origin".into()), Some("refs/heads/elsewhere".into()))
    );
    // The others never moved.
    assert_eq!(upstream(&local, "tracked"), set(".", "main"));
    assert_eq!(
        upstream(&local, "broken"),
        (None, Some("refs/heads/broken".into()))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_is_refused_when_every_upstream_it_set_changed() {
    let (_origin, local) = first_remote();
    let (writer, _) = local.writer();
    assert_eq!(writer.match_upstreams("origin").await.unwrap(), 2);
    local.git(&["branch", "-q", "--unset-upstream", "main"]);
    local.git(&["config", "branch.feat.merge", "refs/heads/elsewhere"]);
    let sentence = "The upstreams this step set were all changed since; there is nothing left to \
                    undo.";
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    let err = undo_newest(&writer).await.unwrap_err();
    assert_eq!(err.message, sentence);
    assert_eq!(upstream(&local, "main"), (None, None));
}

#[tokio::test(flavor = "current_thread")]
async fn a_remote_name_that_may_not_reach_git_is_refused() {
    let origin = TestRepo::new_bare();
    let local = TestRepo::new();
    local.write("a.txt", b"base\n");
    local.commit("base");
    local.git(&["config", "remote.-o.url", &origin.url()]);
    local.git(&["update-ref", "refs/remotes/-o/main", "HEAD"]);
    let (writer, oplog) = local.writer();
    let err = writer.match_upstreams("-o").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(upstream(&local, "main"), (None, None));
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.command.contains("set-upstream")),
        "{:?}",
        oplog.list()
    );
}

/// A writer on `repo` whose `git` is a wrapper script: `script` (shell, `$*` is the whole
/// command line, `REALGIT` the real Git's path) runs first and may end the run; otherwise the
/// real Git runs.
fn writer_with_git(repo: &TestRepo, script: &str) -> (RepoWriter, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let real = memegit_core::platform::locate_git().unwrap();
    let wrapper = dir.path().join("git");
    crate::common::write_executable(
        &wrapper,
        &format!(
            "#!/bin/sh\n{}\nexec '{}' \"$@\"\n",
            script.replace("REALGIT", &format!("'{}'", real.path.display())),
            real.path.display()
        ),
    );
    let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
    env.extend(repo.isolation_env());
    let git = memegit_core::platform::GitLocation {
        path: wrapper,
        version: real.version,
    };
    let runner = memegit_core::write::GitRunner::new(
        git,
        memegit_core::write::EnvSource::fixed(env),
        std::sync::Arc::new(memegit_core::oplog::OpLog::new(|_| {})),
        None,
        None,
    );
    (
        RepoWriter::new(repo.repo(), std::sync::Arc::new(runner), 1),
        dir,
    )
}

/// The second branch's write fails (Git exits with an error): the match stops and says so;
/// the upstream already set stays, is recorded, and the part-done step can be undone.
#[tokio::test(flavor = "current_thread")]
async fn a_write_that_fails_stops_the_match_and_keeps_what_was_set_undoable() {
    let (_origin, local) = first_remote();
    let (writer, _dir) = writer_with_git(
        &local,
        r#"case "$*" in *"--set-upstream-to=origin/main"*) echo "fatal: disk full" >&2; exit 7;; esac"#,
    );
    let err = writer.match_upstreams("origin").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(upstream(&local, "feat"), set("origin", "feat"));
    assert_eq!(upstream(&local, "main"), (None, None));
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::MatchUpstreams);
    assert_eq!(step.undo, UndoState::CanBeUndone);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        ["Removes the upstream of feat set by matching names."]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(upstream(&local, "feat"), (None, None));
}

/// A check that fails for a reason other than a refusal (Git cannot be run): the match
/// stops and reports it; nothing is set and no step is filed.
#[tokio::test(flavor = "current_thread")]
async fn a_check_that_cannot_run_stops_the_match_and_is_reported() {
    let (_origin, local) = first_remote();
    // Once `git remote` has run, the wrapper can no longer be run at all.
    let (writer, _dir) = writer_with_git(
        &local,
        r#"case "$*" in remote|*" remote") REALGIT "$@"; s=$?; chmod -x "$0"; exit $s;; esac"#,
    );
    let err = writer.match_upstreams("origin").await.unwrap_err();
    assert_eq!(err.kind, ErrorKind::Io, "{err:?}");
    assert_eq!(upstream(&local, "main"), (None, None));
    assert_eq!(upstream(&local, "feat"), (None, None));
    assert_eq!(steps(&writer), 0);
}

/// Git ending by a signal, or with an exit code that is not an answer about the name, while
/// it checks a branch name: not a refusal. The match stops and says so; nothing is set and
/// no step is filed.
#[tokio::test(flavor = "current_thread")]
async fn a_name_check_that_crashes_stops_the_match_and_is_not_a_refusal() {
    let (_origin, local) = first_remote();
    for script in [
        r#"case "$*" in *"check-ref-format --branch feat") kill -9 $$;; esac"#,
        r#"case "$*" in *"check-ref-format --branch feat") exit 3;; esac"#,
    ] {
        let (writer, _dir) = writer_with_git(&local, script);
        let err = writer.match_upstreams("origin").await.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{script}: {err:?}");
        assert_ne!(
            err.message, r#""feat" is not a valid branch name."#,
            "{script}"
        );
        assert!(err.log_entry.is_some(), "{script}: {err:?}");
        assert_eq!(upstream(&local, "main"), (None, None), "{script}");
        assert_eq!(upstream(&local, "feat"), (None, None), "{script}");
        assert_eq!(steps(&writer), 0, "{script}");
    }
}

/// Every branch refused by the checks (here Git refuses every name), or Git listing other
/// remotes than the look in-process saw: nothing matched, no step filed.
#[tokio::test(flavor = "current_thread")]
async fn nothing_matched_inside_the_turn_files_no_step() {
    let (_origin, local) = first_remote();
    let (writer, _dir) =
        writer_with_git(&local, r#"case "$*" in *check-ref-format*) exit 1;; esac"#);
    assert_eq!(writer.match_upstreams("origin").await.unwrap(), 0);
    assert_eq!(steps(&writer), 0);
    assert_eq!(upstream(&local, "main"), (None, None));

    let (writer, _dir) = writer_with_git(
        &local,
        r#"case "$*" in remote|*" remote") echo origin; echo other; exit 0;; esac"#,
    );
    assert_eq!(writer.match_upstreams("origin").await.unwrap(), 0);
    assert_eq!(steps(&writer), 0);
    assert_eq!(upstream(&local, "main"), (None, None));
}

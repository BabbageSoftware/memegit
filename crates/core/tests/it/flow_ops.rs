//! Setting up git flow: the `gitflow.*` keys written to the repository's own
//! configuration as one step that cannot be undone, and the names and prefixes refused
//! before any Git command runs.

use std::process::Command;

use crate::common::{TestRepo, newest, undo_newest};
use memegit_core::ErrorKind;
use memegit_core::read::flow::{self, FlowState};
use memegit_core::read::refs;
use memegit_core::read::status::GitStatus;
use memegit_core::steps::{CannotUndo, StepKind, UndoState};
use memegit_core::write::flow_ops::{self, FlowSettings};
use memegit_core::write::{EnvSource, OpOutcome};

/// The six keys set up writes from the settings, in the order it writes them.
const KEYS: [&str; 6] = [
    "gitflow.branch.master",
    "gitflow.branch.develop",
    "gitflow.prefix.feature",
    "gitflow.prefix.release",
    "gitflow.prefix.hotfix",
    "gitflow.prefix.versiontag",
];

/// git flow's defaults on `main` and `develop`.
fn defaults() -> FlowSettings {
    FlowSettings {
        production: "main".into(),
        development: "develop".into(),
        feature: "feature/".into(),
        release: "release/".into(),
        hotfix: "hotfix/".into(),
        version_tag: String::new(),
    }
}

/// A repository on `main` with one commit and a branch `develop` at it.
fn main_and_develop() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    repo.git(&["branch", "develop"]);
    repo
}

/// The value of `key` in the repository's own configuration.
fn local(repo: &TestRepo, key: &str) -> String {
    repo.git(&["config", "--local", "--get", key])
}

/// Every value of `key` in the repository's own configuration (an empty value is one).
fn all_local(repo: &TestRepo, key: &str) -> Vec<String> {
    repo.git(&["config", "--local", "--get-all", key])
        .split('\n')
        .map(str::to_string)
        .collect()
}

/// Whether no `gitflow.*` key is set in any scope Git reads.
fn no_flow_keys(repo: &TestRepo) -> bool {
    !repo.try_git(&["config", "--get-regexp", "^gitflow"])
}

/// Set in the isolated child of [`in_isolated_child`].
const ISOLATED: &str = "MEMEGIT_TEST_FLOW_OPS_ISOLATED";

/// Runs the ignored test `child` in a child of this test binary whose environment is
/// [`crate::common::git_env`] only: no system configuration and, as its global
/// configuration, a file holding `global`; its repository reads that environment
/// ([`TestRepo::reading_process_config`]). Set up reads
/// whether the bugfix and support keys are set in this process, from every scope, so
/// these tests must not see the machine's own configuration; setting the variables here
/// would change every other test running beside this one. Panics if the child's check
/// fails.
fn in_isolated_child(child: &str, global: &str) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("gitconfig");
    std::fs::write(&file, global).unwrap();
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args([
        crate::common::test_name(module_path!(), child).as_str(),
        "--exact",
        "--ignored",
    ])
    .env_clear()
    .envs(crate::common::git_env(&dir.path().join("home"), &file))
    .env(ISOLATED, "1");
    // The child makes its repository in the temporary folder: on Windows that is `TEMP`'s,
    // else the Windows folder, which it may not write.
    #[cfg(windows)]
    {
        cmd.env("TEMP", std::env::temp_dir());
    }
    let out = cmd.output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    // A name that matches no test also exits 0: the child must have run the check.
    assert!(stdout.contains("1 passed"), "{stdout}");
}

/// Whether this process is the isolated child. Outside one, an ignored test run by hand
/// runs its parent instead, so it never passes having checked nothing.
fn isolated() -> bool {
    std::env::var_os(ISOLATED).is_some()
}

#[test]
fn set_up_writes_the_keys_and_is_one_step() {
    in_isolated_child("writes_the_keys_in_isolation", "");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "run by set_up_writes_the_keys_and_is_one_step in an isolated child"]
async fn writes_the_keys_in_isolation() {
    if !isolated() {
        return set_up_writes_the_keys_and_is_one_step();
    }
    let repo = main_and_develop().reading_process_config();
    let (writer, oplog) = repo.writer();
    writer.flow_setup(&defaults()).await.unwrap();

    let values = ["main", "develop", "feature/", "release/", "hotfix/", ""];
    for (key, value) in KEYS.iter().zip(values) {
        assert_eq!(local(&repo, key), value, "{key}");
    }
    assert_eq!(local(&repo, "gitflow.prefix.bugfix"), "bugfix/");
    assert_eq!(local(&repo, "gitflow.prefix.support"), "support/");
    // One `git config` per key, in this order, and no other Git command.
    let set = "git config --local --replace-all --";
    let commands: Vec<String> = oplog.list().into_iter().map(|e| e.command).collect();
    assert_eq!(
        commands,
        [
            format!("{set} gitflow.branch.master main"),
            format!("{set} gitflow.branch.develop develop"),
            format!("{set} gitflow.prefix.feature feature/"),
            format!("{set} gitflow.prefix.release release/"),
            format!("{set} gitflow.prefix.hotfix hotfix/"),
            format!("{set} gitflow.prefix.versiontag ''"),
            format!("{set} gitflow.prefix.bugfix bugfix/"),
            format!("{set} gitflow.prefix.support support/"),
        ]
    );

    let steps = writer.steps().steps;
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].kind, StepKind::FlowSetup);
    assert_eq!(steps[0].title, "Set up git flow");
    assert!(steps[0].ok);
    let main = steps[0].main_command.as_deref().unwrap();
    assert_eq!(main, commands[0]);

    let flow = refs::list(&repo.repo()).unwrap().flow.unwrap();
    assert_eq!(flow.state, FlowState::Ready);
}

#[test]
fn set_up_leaves_a_bugfix_prefix_that_is_set() {
    in_isolated_child("leaves_a_bugfix_prefix_in_isolation", "");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "run by set_up_leaves_a_bugfix_prefix_that_is_set in an isolated child"]
async fn leaves_a_bugfix_prefix_in_isolation() {
    if !isolated() {
        return set_up_leaves_a_bugfix_prefix_that_is_set();
    }
    let repo = main_and_develop().reading_process_config();
    repo.git(&["config", "gitflow.prefix.bugfix", "bf/"]);
    let (writer, _) = repo.writer();
    writer.flow_setup(&defaults()).await.unwrap();
    assert_eq!(all_local(&repo, "gitflow.prefix.bugfix"), ["bf/"]);
    assert_eq!(local(&repo, "gitflow.prefix.support"), "support/");
}

/// A bugfix prefix set only in the global configuration counts as set: set up does not
/// write one into the repository's own.
#[test]
fn set_up_leaves_a_bugfix_prefix_set_globally() {
    in_isolated_child(
        "leaves_a_global_bugfix_prefix_in_isolation",
        "[gitflow \"prefix\"]\n\tbugfix = bf/\n",
    );
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "run by set_up_leaves_a_bugfix_prefix_set_globally in an isolated child"]
async fn leaves_a_global_bugfix_prefix_in_isolation() {
    if !isolated() {
        return set_up_leaves_a_bugfix_prefix_set_globally();
    }
    let repo = main_and_develop().reading_process_config();
    let (writer, _) = repo.writer();
    writer.flow_setup(&defaults()).await.unwrap();
    assert!(!repo.try_git(&["config", "--local", "--get", "gitflow.prefix.bugfix"]));
    assert_eq!(local(&repo, "gitflow.prefix.support"), "support/");
}

#[test]
fn set_up_again_replaces_the_values() {
    in_isolated_child("replaces_the_values_in_isolation", "");
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "run by set_up_again_replaces_the_values in an isolated child"]
async fn replaces_the_values_in_isolation() {
    if !isolated() {
        return set_up_again_replaces_the_values();
    }
    let repo = main_and_develop().reading_process_config();
    let (writer, _) = repo.writer();
    writer.flow_setup(&defaults()).await.unwrap();
    let again = FlowSettings {
        release: "rel/".into(),
        ..defaults()
    };
    writer.flow_setup(&again).await.unwrap();

    let values = ["main", "develop", "feature/", "rel/", "hotfix/", ""];
    for (key, value) in KEYS.iter().zip(values) {
        assert_eq!(all_local(&repo, key), [value], "{key}");
    }
    assert_eq!(all_local(&repo, "gitflow.prefix.bugfix"), ["bugfix/"]);
    assert_eq!(all_local(&repo, "gitflow.prefix.support"), ["support/"]);
    assert_eq!(writer.steps().steps.len(), 2);
}

/// Settings set up refuses in [`main_and_develop`] with the defaults otherwise, each with
/// its refusal, except a development branch that does not exist (see
/// [`refused_settings`]).
fn refused_whatever_exists() -> Vec<(FlowSettings, &'static str)> {
    vec![
        (
            FlowSettings {
                production: "-x".into(),
                ..defaults()
            },
            "There is no branch named “-x”.",
        ),
        (
            FlowSettings {
                production: "nope".into(),
                ..defaults()
            },
            "There is no branch named “nope”.",
        ),
        (
            FlowSettings {
                development: "-x".into(),
                ..defaults()
            },
            "There is no branch named “-x”.",
        ),
        (
            FlowSettings {
                feature: String::new(),
                ..defaults()
            },
            "“” cannot be the prefix of feature branches.",
        ),
        (
            FlowSettings {
                feature: "--x/".into(),
                ..defaults()
            },
            "“--x/” cannot be the prefix of feature branches.",
        ),
        (
            FlowSettings {
                release: "feature/".into(),
                ..defaults()
            },
            "The feature and release prefixes overlap: one begins with the other.",
        ),
        (
            FlowSettings {
                hotfix: "feature/h/".into(),
                ..defaults()
            },
            "The feature and hotfix prefixes overlap: one begins with the other.",
        ),
        (
            FlowSettings {
                version_tag: "-v".into(),
                ..defaults()
            },
            "“-v” cannot begin a tag name.",
        ),
        (
            FlowSettings {
                development: "main".into(),
                ..defaults()
            },
            "The production and development branches must be two different branches.",
        ),
        (
            FlowSettings {
                production: "release/prod".into(),
                ..defaults()
            },
            "The production branch cannot begin with the release prefix.",
        ),
        (
            FlowSettings {
                production: "feature/main".into(),
                development: "hotfix/dev".into(),
                ..defaults()
            },
            "The production branch cannot begin with the feature prefix.",
        ),
        (
            FlowSettings {
                development: "hotfix/dev".into(),
                ..defaults()
            },
            "The development branch cannot begin with the hotfix prefix.",
        ),
    ]
}

/// [`refused_whatever_exists`] and a development branch that does not exist.
fn refused_settings() -> Vec<(FlowSettings, &'static str)> {
    let mut cases = refused_whatever_exists();
    cases.push((
        FlowSettings {
            development: "nope".into(),
            ..defaults()
        },
        "There is no branch named “nope”.",
    ));
    cases
}

/// [`main_and_develop`] with the branches the refused settings name under a prefix, so
/// only the prefix can refuse them.
fn with_branches_under_prefixes() -> TestRepo {
    let repo = main_and_develop();
    for branch in ["release/prod", "feature/main", "hotfix/dev"] {
        repo.git(&["branch", branch]);
    }
    repo
}

#[tokio::test(flavor = "current_thread")]
async fn set_up_refuses_names_and_prefixes_that_are_not_reference_names() {
    let repo = with_branches_under_prefixes();
    let (writer, oplog) = repo.writer();
    for (settings, message) in refused_settings() {
        let e = writer.flow_setup(&settings).await.unwrap_err();
        assert_eq!(e.message, message, "{settings:?}");
        assert_eq!(e.kind, ErrorKind::GitFailed, "{settings:?}");
        assert_eq!(e.log_entry, None, "{settings:?}");
        assert!(no_flow_keys(&repo), "{settings:?}");
        // Filed as a failed step that changed nothing, as every refused write is.
        let step = newest(&writer);
        assert_eq!(step.kind, StepKind::FlowSetup);
        assert!(!step.ok, "{settings:?}");
        assert_eq!(
            step.undo,
            UndoState::Cannot(CannotUndo::NothingToUndo),
            "{settings:?}"
        );
    }
    assert!(oplog.list().is_empty(), "no Git command ran");

    let unborn = TestRepo::new();
    let (writer, oplog) = unborn.writer();
    let e = writer.flow_setup(&defaults()).await.unwrap_err();
    assert_eq!(e.message, "Make a first commit before setting up git flow.");
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert!(no_flow_keys(&unborn));
    assert!(oplog.list().is_empty(), "no Git command ran");
}

#[tokio::test(flavor = "current_thread")]
async fn set_up_cannot_be_undone_and_blocks_nothing() {
    let repo = main_and_develop();
    let (writer, _) = repo.writer();
    repo.write("b.txt", b"b\n");
    writer.stage(&["b.txt".to_string()]).await.unwrap();
    writer.commit("second", false).await.unwrap();
    let committed = repo.git(&["rev-parse", "HEAD"]);
    writer.flow_setup(&defaults()).await.unwrap();

    let setup = newest(&writer);
    assert_eq!(setup.kind, StepKind::FlowSetup);
    assert_eq!(setup.undo, UndoState::Cannot(CannotUndo::ChangedInSettings));
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None);

    let done = undo_newest(&writer).await.unwrap();
    assert_eq!(done.title, "Commit: second");
    assert_ne!(repo.git(&["rev-parse", "HEAD"]), committed);
    assert_eq!(local(&repo, "gitflow.branch.master"), "main");
}

/// git flow's defaults on `main` and `develop`, written to the repository's own
/// configuration, which Git reads last: no global value of the machine's can change what
/// the delete sees.
fn configure(repo: &TestRepo) {
    for (key, value) in KEYS
        .iter()
        .zip(["main", "develop", "feature/", "release/", "hotfix/", ""])
    {
        repo.git(&["config", "--local", key, value]);
    }
}

/// [`main_and_develop`] with the default settings and `branch` made from `main` with a
/// commit of its own, checked out.
fn with_flow_branch(branch: &str) -> TestRepo {
    let repo = main_and_develop();
    configure(&repo);
    repo.git(&["switch", "-q", "-c", branch]);
    repo.write("b.txt", b"b\n");
    repo.commit("work");
    repo
}

/// Whether local branch `name` exists.
fn has_branch(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        &format!("refs/heads/{name}"),
    ])
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_delete_removes_a_merged_branch_git_would_call_unmerged() {
    let remote = TestRepo::new_bare();
    let repo = with_flow_branch("feature/login");
    repo.git(&["remote", "add", "origin", &remote.url()]);
    repo.git(&["push", "-q", "-u", "origin", "feature/login"]);
    // A commit its upstream does not have: Git's own check would refuse `-d`.
    repo.write("c.txt", b"c\n");
    let tip = repo.commit("more");
    repo.git(&["switch", "-q", "develop"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/login"]);
    assert!(!repo.try_git(&["branch", "-d", "feature/login"]));

    let (writer, _) = repo.writer();
    writer.flow_delete("feature/login").await.unwrap();
    assert!(!has_branch(&repo, "feature/login"));
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::BranchDelete);
    assert_eq!(step.title, "Delete branch feature/login");
    assert!(step.ok);

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "refs/heads/feature/login"]), tip);
    // Its upstream comes back with it.
    assert_eq!(local(&repo, "branch.feature/login.remote"), "origin");
    assert_eq!(
        local(&repo, "branch.feature/login.merge"),
        "refs/heads/feature/login"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_delete_refuses_a_branch_that_is_not_merged_where_it_must_be() {
    // A release merged into main only.
    let repo = with_flow_branch("release/1.4.0");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "release/1.4.0"]);
    let (writer, oplog) = repo.writer();
    let e = writer.flow_delete("release/1.4.0").await.unwrap_err();
    assert_eq!(e.message, "release/1.4.0 is not merged into develop yet.");
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert!(has_branch(&repo, "release/1.4.0"));
    assert!(oplog.list().is_empty(), "no Git command ran");

    // A feature that got a commit after its merge.
    repo.git(&["switch", "-q", "-c", "feature/login", "develop"]);
    repo.write("c.txt", b"c\n");
    repo.commit("login");
    repo.git(&["switch", "-q", "develop"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/login"]);
    repo.git(&["switch", "-q", "feature/login"]);
    repo.write("d.txt", b"d\n");
    repo.commit("after the merge");
    repo.git(&["switch", "-q", "develop"]);
    let e = writer.flow_delete("feature/login").await.unwrap_err();
    assert_eq!(e.message, "feature/login is not merged into develop yet.");
    assert!(has_branch(&repo, "feature/login"));
    assert!(oplog.list().is_empty(), "no Git command ran");
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_delete_refuses_a_branch_that_is_no_flow_branch() {
    let repo = with_flow_branch("feature/login");
    let (writer, oplog) = repo.writer();
    let e = writer.flow_delete("develop").await.unwrap_err();
    assert_eq!(
        e.message,
        "develop is not a feature, release or hotfix branch."
    );
    assert!(has_branch(&repo, "develop"));
    assert!(oplog.list().is_empty(), "no Git command ran");
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_delete_refuses_on_the_first_target_it_is_not_merged_into() {
    // A release merged into develop but not into main.
    let repo = with_flow_branch("release/1.4.0");
    repo.git(&["switch", "-q", "develop"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "release/1.4.0"]);
    let (writer, oplog) = repo.writer();
    let e = writer.flow_delete("release/1.4.0").await.unwrap_err();
    assert_eq!(e.message, "release/1.4.0 is not merged into main yet.");
    assert!(has_branch(&repo, "release/1.4.0"));
    assert!(oplog.list().is_empty(), "no Git command ran");
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_delete_deletes_a_branch_with_no_commits_of_its_own_on_an_ancestor() {
    let repo = main_and_develop();
    configure(&repo);
    repo.git(&["switch", "-q", "develop"]);
    repo.commit("develop's own");
    repo.git(&["branch", "feature/empty", "main"]);
    let (writer, _) = repo.writer();
    writer.flow_delete("feature/empty").await.unwrap();
    assert!(!has_branch(&repo, "feature/empty"));
}

#[test]
fn the_set_up_check_lets_a_missing_development_branch_through() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    flow_ops::flow_setup_check(&repo.repo(), &defaults()).unwrap();
    assert!(no_flow_keys(&repo));
}

#[test]
fn the_set_up_check_refuses_whatever_set_up_refuses_but_a_missing_development_branch() {
    let repo = with_branches_under_prefixes();
    for (settings, message) in refused_whatever_exists() {
        let e = flow_ops::flow_setup_check(&repo.repo(), &settings).unwrap_err();
        assert_eq!(e.message, message, "{settings:?}");
        assert_eq!(e.kind, ErrorKind::GitFailed, "{settings:?}");
        assert_eq!(e.log_entry, None, "{settings:?}");
    }
    // The development branch's name is still checked when it does not exist.
    let e = flow_ops::flow_setup_check(
        &repo.repo(),
        &FlowSettings {
            development: "release/next".into(),
            ..defaults()
        },
    )
    .unwrap_err();
    assert_eq!(
        e.message,
        "The development branch cannot begin with the release prefix."
    );
    assert!(no_flow_keys(&repo));

    let unborn = TestRepo::new();
    let e = flow_ops::flow_setup_check(&unborn.repo(), &defaults()).unwrap_err();
    assert_eq!(e.message, "Make a first commit before setting up git flow.");
}

/// Keys written by hand that name the production branch under the release prefix: no
/// write and no plan treats it as a release.
#[tokio::test(flavor = "current_thread")]
async fn a_production_branch_under_a_prefix_is_no_flow_branch() {
    let repo = main_and_develop();
    configure(&repo);
    repo.git(&["branch", "release/prod"]);
    repo.git(&["config", "--local", "gitflow.branch.master", "release/prod"]);
    let (writer, oplog) = repo.writer();
    let e = writer.flow_delete("release/prod").await.unwrap_err();
    assert_eq!(
        e.message,
        "release/prod is not a feature, release or hotfix branch."
    );
    assert!(has_branch(&repo, "release/prod"));
    assert!(oplog.list().is_empty(), "no Git command ran");

    let env = repo.clean_env();
    let git = GitStatus {
        git: memegit_core::platform::locate_git().unwrap(),
        env: EnvSource::fixed(env),
    };
    let e = flow::finish_plan(&repo.repo(), &git, "release/prod").unwrap_err();
    assert_eq!(
        e.message,
        "release/prod is not a feature, release or hotfix branch."
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_merge_refuses_unless_head_is_on_the_branch_it_merges_into() {
    let repo = with_flow_branch("release/1.4.0");
    let main = repo.git(&["rev-parse", "refs/heads/main"]);
    let (writer, oplog) = repo.writer();
    // HEAD is on the release branch, not on main.
    let e = writer
        .flow_merge("refs/heads/release/1.4.0", "main")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "main is not the current branch any more. Finish again: it carries on from where \
         things are."
    );
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert_eq!(repo.git(&["rev-parse", "refs/heads/main"]), main);
    assert!(oplog.list().is_empty(), "no Git command ran");
}

#[tokio::test(flavor = "current_thread")]
async fn the_flow_merge_makes_a_merge_commit_where_it_could_fast_forward() {
    let repo = with_flow_branch("release/1.4.0");
    repo.git(&["switch", "-q", "main"]);
    let main = repo.git(&["rev-parse", "refs/heads/main"]);
    let tip = repo.git(&["rev-parse", "refs/heads/release/1.4.0"]);
    let (writer, _) = repo.writer();
    let outcome = writer
        .flow_merge("refs/heads/release/1.4.0", "main")
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    let parents = repo.git(&["rev-list", "--parents", "-n", "1", "refs/heads/main"]);
    let words: Vec<&str> = parents.split(' ').collect();
    assert_eq!(words.len(), 3, "a merge commit: {parents}");
    assert_eq!(&words[1..], [main.as_str(), tip.as_str()]);
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::Merge);
    assert!(step.ok);
}

/// Every reference with what it points at, HEAD as written, and the release branch's
/// upstream setting: what a finish and its undo are compared by.
fn snapshot(repo: &TestRepo) -> (String, String, Vec<String>) {
    let refs = repo.git(&["for-each-ref", "--format=%(refname) %(objectname)"]);
    let head = std::fs::read_to_string(repo.path().join(".git/HEAD")).unwrap();
    let upstream = ["remote", "merge"]
        .iter()
        .map(|key| {
            let key = format!("branch.release/1.4.0.{key}");
            if repo.try_git(&["config", "--local", "--get", &key]) {
                local(repo, &key)
            } else {
                String::new()
            }
        })
        .collect();
    (refs, head, upstream)
}

/// A release's whole finish through the real writers, in a repository where the release
/// branch tracks a remote branch; then six undos, each bringing back what was there before
/// its step, the last everything as it was before the finish.
#[tokio::test(flavor = "current_thread")]
async fn a_release_finish_runs_through_the_writers_and_undoes_step_by_step() {
    let remote = TestRepo::new_bare();
    let repo = with_flow_branch("release/1.4.0");
    repo.git(&["config", "tag.gpgSign", "false"]);
    repo.git(&["remote", "add", "origin", &remote.url()]);
    repo.git(&["push", "-q", "-u", "origin", "release/1.4.0"]);
    repo.git(&["switch", "-q", "develop"]);
    repo.write("d.txt", b"d\n");
    repo.commit("develop's own");
    let (writer, _) = repo.writer();

    let mut before = vec![snapshot(&repo)];
    writer.branch_switch("main").await.unwrap();
    before.push(snapshot(&repo));
    writer
        .flow_merge("refs/heads/release/1.4.0", "main")
        .await
        .unwrap();
    before.push(snapshot(&repo));
    writer
        .tag_create("1.4.0", "refs/heads/main", "Release 1.4.0")
        .await
        .unwrap();
    before.push(snapshot(&repo));
    writer.branch_switch("develop").await.unwrap();
    before.push(snapshot(&repo));
    assert_eq!(
        writer
            .flow_merge("refs/heads/release/1.4.0", "develop")
            .await
            .unwrap(),
        OpOutcome::Done
    );
    before.push(snapshot(&repo));
    writer.flow_delete("release/1.4.0").await.unwrap();
    assert!(!has_branch(&repo, "release/1.4.0"));
    assert!(repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/tags/1.4.0"]));

    let titles: Vec<String> = writer
        .steps()
        .steps
        .iter()
        .map(|s| s.title.clone())
        .collect();
    assert_eq!(titles.len(), 6, "{titles:?}");
    for (undone, expected) in before.iter().rev().enumerate() {
        undo_newest(&writer)
            .await
            .unwrap_or_else(|e| panic!("undo {}: {}", undone + 1, e.message));
        assert_eq!(&snapshot(&repo), expected, "after undo {}", undone + 1);
    }
    assert_eq!(before[0].2, ["origin", "refs/heads/release/1.4.0"]);
}

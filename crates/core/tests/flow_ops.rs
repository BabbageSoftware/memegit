//! Setting up git flow: the `gitflow.*` keys written to the repository's own
//! configuration as one step that cannot be undone, and the names and prefixes refused
//! before any Git command runs.

mod common;

use common::{TestRepo, newest, undo_newest};
use memegit_core::ErrorKind;
use memegit_core::read::flow::FlowState;
use memegit_core::read::refs;
use memegit_core::steps::{CannotUndo, StepKind, UndoState};
use memegit_core::write::flow_ops::FlowSettings;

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

#[tokio::test(flavor = "current_thread")]
async fn set_up_writes_the_keys_and_is_one_step() {
    let repo = main_and_develop();
    let (writer, _) = repo.writer();
    writer.flow_setup(&defaults()).await.unwrap();

    let values = ["main", "develop", "feature/", "release/", "hotfix/", ""];
    for (key, value) in KEYS.iter().zip(values) {
        assert_eq!(local(&repo, key), value, "{key}");
    }
    assert_eq!(local(&repo, "gitflow.prefix.bugfix"), "bugfix/");
    assert_eq!(local(&repo, "gitflow.prefix.support"), "support/");

    let steps = writer.steps().steps;
    assert_eq!(steps.len(), 1);
    assert_eq!(steps[0].kind, StepKind::FlowSetup);
    assert_eq!(steps[0].title, "Set up git flow");
    assert!(steps[0].ok);
    let main = steps[0].main_command.as_deref().unwrap();
    assert_eq!(
        main,
        "git config --local --replace-all -- gitflow.branch.master main"
    );

    let flow = refs::list(&repo.repo()).unwrap().flow.unwrap();
    assert_eq!(flow.state, FlowState::Ready);
}

#[tokio::test(flavor = "current_thread")]
async fn set_up_leaves_a_bugfix_prefix_that_is_set() {
    let repo = main_and_develop();
    repo.git(&["config", "gitflow.prefix.bugfix", "bf/"]);
    let (writer, _) = repo.writer();
    writer.flow_setup(&defaults()).await.unwrap();
    assert_eq!(all_local(&repo, "gitflow.prefix.bugfix"), ["bf/"]);
    assert_eq!(local(&repo, "gitflow.prefix.support"), "support/");
}

#[tokio::test(flavor = "current_thread")]
async fn set_up_again_replaces_the_values() {
    let repo = main_and_develop();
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

#[tokio::test(flavor = "current_thread")]
async fn set_up_refuses_names_and_prefixes_that_are_not_reference_names() {
    let repo = main_and_develop();
    let (writer, oplog) = repo.writer();
    let cases: Vec<(FlowSettings, &str)> = vec![
        (
            FlowSettings {
                production: "-x".into(),
                ..defaults()
            },
            "There is no branch named “-x”.",
        ),
        (
            FlowSettings {
                development: "nope".into(),
                ..defaults()
            },
            "There is no branch named “nope”.",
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
    ];
    for (settings, message) in cases {
        let e = writer.flow_setup(&settings).await.unwrap_err();
        assert_eq!(e.message, message, "{settings:?}");
        assert_eq!(e.kind, ErrorKind::GitFailed, "{settings:?}");
        assert_eq!(e.log_entry, None, "{settings:?}");
        assert!(no_flow_keys(&repo), "{settings:?}");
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

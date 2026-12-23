//! The plan for finishing a git flow branch: what is left to do, in order, what is
//! already done, why nothing can run now and what to say, read from the settings, the
//! references and which commit contains which.
//!
//! Every test sets each `gitflow.*` key the plan reads in the repository's own
//! configuration, which Git reads last, so no global value of the machine's can change
//! what it sees.

mod common;

use common::TestRepo;
use memegit_core::read::flow::{self, FinishPlan, FinishStep, FlowKind};
use memegit_core::read::refs;
use memegit_core::read::status::GitStatus;
use memegit_core::write::EnvSource;

/// git flow's defaults on `main` and `develop`, with `version_tag` as the version tag
/// prefix, written to the repository's own configuration.
fn configure(repo: &TestRepo, version_tag: &str) {
    for (key, value) in [
        ("gitflow.branch.master", "main"),
        ("gitflow.branch.develop", "develop"),
        ("gitflow.prefix.feature", "feature/"),
        ("gitflow.prefix.release", "release/"),
        ("gitflow.prefix.hotfix", "hotfix/"),
        ("gitflow.prefix.versiontag", version_tag),
    ] {
        repo.git(&["config", "--local", key, value]);
    }
}

/// A repository with `main` and `develop` at one commit, the default settings with
/// `version_tag`, and `branch` made from `main` with a commit of its own, checked out.
fn flow_repo_with(branch: &str, version_tag: &str) -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    repo.git(&["branch", "develop"]);
    configure(&repo, version_tag);
    repo.git(&["switch", "-q", "-c", branch]);
    repo.write("b.txt", b"b\n");
    repo.commit("work");
    repo
}

/// [`flow_repo_with`] and no version tag prefix.
fn flow_repo(branch: &str) -> TestRepo {
    flow_repo_with(branch, "")
}

/// The plan for finishing `branch`, read as the interface asks for it.
fn plan(repo: &TestRepo, branch: &str) -> memegit_core::Result<FinishPlan> {
    let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
    env.extend(repo.isolation_env());
    let git = GitStatus {
        git: memegit_core::platform::locate_git().expect("locate git"),
        env: EnvSource::fixed(env),
    };
    flow::finish_plan(&repo.repo(), &git, branch)
}

fn switch(branch: &str) -> FinishStep {
    FinishStep::Switch {
        branch: branch.into(),
    }
}

fn merge(branch: &str, into: &str) -> FinishStep {
    FinishStep::Merge {
        rev: format!("refs/heads/{branch}"),
        into: into.into(),
    }
}

fn tag(name: &str) -> FinishStep {
    FinishStep::Tag {
        name: name.into(),
        branch: "main".into(),
        target: "refs/heads/main".into(),
    }
}

fn delete(branch: &str) -> FinishStep {
    FinishStep::Delete {
        branch: branch.into(),
    }
}

/// The six steps of finishing a release or hotfix nothing of which is done yet.
fn six_steps(branch: &str, tag_name: &str) -> Vec<FinishStep> {
    vec![
        switch("main"),
        merge(branch, "main"),
        tag(tag_name),
        switch("develop"),
        merge(branch, "develop"),
        delete(branch),
    ]
}

#[test]
fn a_release_from_its_own_branch_lists_six_steps() {
    let repo = flow_repo("release/1.4.0");
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(plan.kind, FlowKind::Release);
    assert_eq!(plan.name, "1.4.0");
    assert_eq!(plan.branch, "release/1.4.0");
    assert_eq!(plan.production, "main");
    assert_eq!(plan.development, "develop");
    assert_eq!(plan.tag.as_deref(), Some("1.4.0"));
    assert_eq!(plan.steps, six_steps("release/1.4.0", "1.4.0"));
    assert!(plan.done.is_empty(), "{:?}", plan.done);
    assert_eq!(plan.refusal, None);
    assert!(plan.notes.is_empty(), "{:?}", plan.notes);
}

#[test]
fn a_feature_lists_switch_merge_delete() {
    let repo = flow_repo("feature/login");
    let plan = plan(&repo, "feature/login").unwrap();
    assert_eq!(plan.kind, FlowKind::Feature);
    assert_eq!(plan.name, "login");
    assert_eq!(plan.tag, None);
    assert_eq!(
        plan.steps,
        [
            switch("develop"),
            merge("feature/login", "develop"),
            delete("feature/login"),
        ]
    );
    assert!(plan.done.is_empty(), "{:?}", plan.done);
    assert_eq!(plan.refusal, None);
}

#[test]
fn a_hotfix_is_planned_as_a_release() {
    let repo = flow_repo("hotfix/1.4.1");
    let plan = plan(&repo, "hotfix/1.4.1").unwrap();
    assert_eq!(plan.kind, FlowKind::Hotfix);
    assert_eq!(plan.name, "1.4.1");
    assert_eq!(plan.tag.as_deref(), Some("1.4.1"));
    assert_eq!(plan.steps, six_steps("hotfix/1.4.1", "1.4.1"));
    assert_eq!(plan.refusal, None);
}

#[test]
fn the_version_tag_prefix_begins_the_tag() {
    let repo = flow_repo_with("release/1.4.0", "v");
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(plan.tag.as_deref(), Some("v1.4.0"));
    assert_eq!(plan.steps, six_steps("release/1.4.0", "v1.4.0"));
}

#[test]
fn a_plan_leaves_out_what_is_already_done() {
    // A finish that stopped after its first merge and its tag, carried on from main.
    let repo = flow_repo("release/1.4.0");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "release/1.4.0"]);
    repo.git(&["tag", "-a", "1.4.0", "-m", "Release 1.4.0"]);
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        plan.steps,
        [
            switch("develop"),
            merge("release/1.4.0", "develop"),
            delete("release/1.4.0"),
        ]
    );
    assert_eq!(plan.done, ["merged into main", "tag 1.4.0 exists"]);
    assert_eq!(plan.tag.as_deref(), Some("1.4.0"));
    assert_eq!(plan.refusal, None);
}

#[test]
fn a_feature_develop_already_contains_is_switch_then_delete() {
    let repo = flow_repo("feature/login");
    repo.git(&["switch", "-q", "develop"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "feature/login"]);
    repo.git(&["switch", "-q", "feature/login"]);
    let plan = plan(&repo, "feature/login").unwrap();
    assert_eq!(plan.steps, [switch("develop"), delete("feature/login")]);
    assert_eq!(plan.done, ["merged into develop"]);
}

#[test]
fn on_develop_with_everything_merged_only_the_delete_is_left() {
    let repo = flow_repo("release/1.4.0");
    repo.git(&["switch", "-q", "main"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "release/1.4.0"]);
    repo.git(&["tag", "-a", "1.4.0", "-m", "Release 1.4.0"]);
    repo.git(&["switch", "-q", "develop"]);
    repo.git(&["merge", "-q", "--no-ff", "--no-edit", "release/1.4.0"]);
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(plan.steps, [delete("release/1.4.0")]);
    assert_eq!(
        plan.done,
        [
            "merged into main",
            "tag 1.4.0 exists",
            "merged into develop"
        ]
    );
}

#[test]
fn the_switch_to_develop_stays_when_a_switch_to_main_comes_first() {
    let repo = flow_repo("release/1.4.0");
    repo.git(&["switch", "-q", "develop"]);
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(plan.steps, six_steps("release/1.4.0", "1.4.0"));
}

#[test]
fn a_plan_refuses_in_this_order() {
    let repo = flow_repo("release/1.4.0");
    // A merge that stops in a conflict, on the release branch.
    repo.git(&["switch", "-q", "-c", "other", "main"]);
    repo.write("b.txt", b"other\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "release/1.4.0"]);
    assert!(!repo.try_git(&["merge", "-q", "--no-edit", "other"]));
    // The settings name a development branch that does not exist.
    repo.git(&["config", "--local", "gitflow.branch.develop", "dev"]);
    let missing = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        missing.refusal.as_deref(),
        Some("Git flow names a branch that does not exist: dev")
    );

    repo.git(&["config", "--local", "gitflow.branch.develop", "develop"]);
    let merging = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        merging.refusal.as_deref(),
        Some("A merge is in progress. Continue or abort it first.")
    );

    repo.git(&["merge", "--abort"]);
    repo.write("a.txt", b"changed\n");
    let modified = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        modified.refusal.as_deref(),
        Some("Commit or stash your changes first.")
    );

    repo.git(&["add", "a.txt"]);
    let staged = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        staged.refusal.as_deref(),
        Some("Commit or stash your changes first.")
    );

    repo.git(&["reset", "-q", "--hard"]);
    repo.write("new.txt", b"untracked\n");
    let untracked = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(untracked.refusal, None);

    // Nor does an ignored file.
    repo.write(".git/info/exclude", b"ignored.txt\n");
    repo.write("ignored.txt", b"ignored\n");
    let ignored = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(ignored.refusal, None);
}

#[test]
fn a_plan_refuses_when_a_worktree_holds_a_branch_it_needs() {
    let repo = flow_repo("release/1.4.0");
    let base = repo.path().parent().unwrap().to_path_buf();
    let main_at = base.join("wt-main");
    repo.git(&["worktree", "add", "-q", main_at.to_str().unwrap(), "main"]);
    let plan_one = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        plan_one.refusal,
        Some(format!(
            "main is checked out in the worktree at {}.",
            main_at.display()
        ))
    );
    repo.git(&["worktree", "remove", main_at.to_str().unwrap()]);

    repo.git(&["switch", "-q", "develop"]);
    let release_at = base.join("wt-release");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        release_at.to_str().unwrap(),
        "release/1.4.0",
    ]);
    let plan_two = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        plan_two.refusal,
        Some(format!(
            "release/1.4.0 is checked out in the worktree at {}.",
            release_at.display()
        ))
    );
}

#[test]
fn a_branch_behind_its_upstream_is_noted_not_refused() {
    let remote = TestRepo::new_bare();
    let repo = flow_repo("release/1.4.0");
    repo.git(&["remote", "add", "origin", &remote.url()]);
    repo.git(&["push", "-q", "-u", "origin", "main", "develop"]);
    // origin/main two commits ahead of main, origin/develop one ahead of develop.
    for (branch, ahead) in [("main", 2), ("develop", 1)] {
        repo.git(&["switch", "-q", branch]);
        for i in 0..ahead {
            repo.commit(&format!("{branch} {i}"));
        }
        repo.git(&["push", "-q"]);
        repo.git(&["reset", "-q", "--hard", &format!("HEAD~{ahead}")]);
    }
    repo.git(&["switch", "-q", "release/1.4.0"]);
    let release = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(release.refusal, None);
    assert_eq!(
        release.notes,
        [
            "main is 2 commits behind origin/main. Pull it first, or the release is merged into an old main.",
            "develop is 1 commit behind origin/develop. Pull it first, or the release is merged into an old develop.",
        ]
    );
    assert_eq!(release.steps, six_steps("release/1.4.0", "1.4.0"));

    // A feature says its own kind, and only for the branch it is merged into.
    repo.git(&["switch", "-q", "-c", "feature/login", "develop"]);
    repo.commit("login");
    let feature = plan(&repo, "feature/login").unwrap();
    assert_eq!(
        feature.notes,
        [
            "develop is 1 commit behind origin/develop. Pull it first, or the feature is merged into an old develop."
        ]
    );
}

#[test]
fn a_branch_that_is_not_a_flow_branch_has_no_plan() {
    let repo = flow_repo("release/1.4.0");
    for branch in ["main", "feature/", "other/x"] {
        let e = plan(&repo, branch).unwrap_err();
        assert_eq!(
            e.message,
            format!("{branch} is not a feature, release or hotfix branch.")
        );
    }
    // Settings that are not complete give no plan either.
    repo.git(&["config", "--local", "gitflow.prefix.feature", ""]);
    let e = plan(&repo, "release/1.4.0").unwrap_err();
    assert_eq!(
        e.message,
        "release/1.4.0 is not a feature, release or hotfix branch."
    );
}

#[test]
fn the_plan_reads_only_what_the_finish_touches() {
    let repo = flow_repo("release/1.4.0");
    // A stash reflog that cannot be read fails the whole references read; the plan does
    // not make that read, so it is not stopped by it.
    let head = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["update-ref", "refs/stash", &head]);
    repo.write(".git/logs/refs/stash", b"not a reflog line\n");
    assert!(refs::list(&repo.repo()).is_err());
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(plan.steps, six_steps("release/1.4.0", "1.4.0"));
    assert_eq!(plan.refusal, None);
}

#[test]
fn a_branch_with_no_commits_of_its_own_on_an_ancestor_is_merged() {
    let repo = flow_repo("feature/login");
    // A feature made at main, before develop's own commit, with nothing of its own.
    repo.git(&["switch", "-q", "develop"]);
    repo.commit("develop's own");
    repo.git(&["branch", "feature/empty", "main"]);
    let plan = plan(&repo, "feature/empty").unwrap();
    assert_eq!(plan.steps, [delete("feature/empty")]);
    assert_eq!(plan.done, ["merged into develop"]);
}

#[test]
fn changes_refuse_before_a_worktree_does() {
    let repo = flow_repo("release/1.4.0");
    let main_at = repo.path().parent().unwrap().join("wt-main");
    repo.git(&["worktree", "add", "-q", main_at.to_str().unwrap(), "main"]);
    repo.write("a.txt", b"changed\n");
    let plan = plan(&repo, "release/1.4.0").unwrap();
    assert_eq!(
        plan.refusal.as_deref(),
        Some("Commit or stash your changes first.")
    );
}

#[test]
fn a_hotfix_says_hotfix_in_its_note() {
    let remote = TestRepo::new_bare();
    let repo = flow_repo("hotfix/1.4.1");
    repo.git(&["remote", "add", "origin", &remote.url()]);
    repo.git(&["push", "-q", "-u", "origin", "main"]);
    repo.git(&["switch", "-q", "main"]);
    repo.commit("main 0");
    repo.git(&["push", "-q"]);
    repo.git(&["reset", "-q", "--hard", "HEAD~1"]);
    repo.git(&["switch", "-q", "hotfix/1.4.1"]);
    let plan = plan(&repo, "hotfix/1.4.1").unwrap();
    assert_eq!(
        plan.notes,
        [
            "main is 1 commit behind origin/main. Pull it first, or the hotfix is merged into an old main."
        ]
    );
}

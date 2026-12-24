//! A local branch's validated upstream (`upstream_of`) and the remote its pull requests and
//! first push default to (`home_remote`). Configuration only: no Git command here talks to
//! a server, and every remote is a local folder.

mod common;

use common::TestRepo;
use memegit_core::read::upstream::{Upstream, home_remote, upstream_of};

/// A clone of a bare remote with one commit on `main`: `main` tracks `origin/main`.
fn cloned() -> (TestRepo, TestRepo) {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    let local = TestRepo::clone_from(&remote);
    (remote, local)
}

/// A repository with one commit on `main` and no remote.
fn alone() -> TestRepo {
    let repo = TestRepo::new();
    repo.commit("base");
    repo
}

fn remote(remote: &str, branch: &str) -> Option<Upstream> {
    Some(Upstream::Remote {
        remote: remote.into(),
        branch: branch.into(),
    })
}

#[test]
fn a_remote_upstream_is_its_remote_and_branch() {
    let (_remote, local) = cloned();
    assert_eq!(
        upstream_of(&local.repo(), "main").unwrap(),
        remote("origin", "main")
    );
}

#[test]
fn an_upstream_under_another_name_keeps_the_remote_branch_name() {
    let (_remote, local) = cloned();
    local.git(&["branch", "feature", "main"]);
    local.git(&["config", "branch.feature.remote", "origin"]);
    local.git(&["config", "branch.feature.merge", "refs/heads/trunk"]);
    assert_eq!(
        upstream_of(&local.repo(), "feature").unwrap(),
        remote("origin", "trunk")
    );
}

#[test]
fn a_dot_remote_is_a_local_upstream() {
    let repo = alone();
    repo.git(&["branch", "feature", "main"]);
    repo.git(&["config", "branch.feature.remote", "."]);
    repo.git(&["config", "branch.feature.merge", "refs/heads/main"]);
    assert_eq!(
        upstream_of(&repo.repo(), "feature").unwrap(),
        Some(Upstream::Local {
            branch: "main".into()
        })
    );
}

#[test]
fn a_remote_that_is_not_listed_is_no_upstream() {
    let (_remote, local) = cloned();
    local.git(&["config", "branch.main.remote", "gone"]);
    assert_eq!(upstream_of(&local.repo(), "main").unwrap(), None);
    // Nor an address in the remote's place.
    local.git(&["config", "branch.main.remote", "/tmp/elsewhere.git"]);
    assert_eq!(upstream_of(&local.repo(), "main").unwrap(), None);
}

#[test]
fn a_remote_starting_with_a_dash_is_no_upstream_even_when_listed() {
    let (remote, local) = cloned();
    local.git(&["config", "remote.-x.url", &remote.url()]);
    local.git(&["config", "branch.main.remote", "-x"]);
    assert_eq!(upstream_of(&local.repo(), "main").unwrap(), None);
}

#[test]
fn a_merge_value_that_is_not_a_branch_reference_is_no_upstream() {
    let (_remote, local) = cloned();
    for merge in [
        "refs/tags/x",
        "main",
        "",
        "refs/heads/",
        "refs/heads/-x",
        "refs/heads/a..b",
    ] {
        local.git(&["config", "branch.main.merge", merge]);
        assert_eq!(
            upstream_of(&local.repo(), "main").unwrap(),
            None,
            "merge = {merge:?}"
        );
    }
}

#[test]
fn a_merge_value_set_twice_is_no_upstream() {
    let (_remote, local) = cloned();
    local.git(&["config", "--add", "branch.main.merge", "refs/heads/other"]);
    assert_eq!(upstream_of(&local.repo(), "main").unwrap(), None);
}

#[test]
fn a_local_upstream_with_an_invalid_merge_value_is_no_upstream() {
    let repo = alone();
    repo.git(&["config", "branch.main.remote", "."]);
    repo.git(&["config", "branch.main.merge", "refs/tags/v1"]);
    assert_eq!(upstream_of(&repo.repo(), "main").unwrap(), None);
}

#[test]
fn an_unset_upstream_is_none() {
    let (_remote, local) = cloned();
    local.git(&["branch", "--no-track", "feature", "main"]);
    assert_eq!(upstream_of(&local.repo(), "feature").unwrap(), None);
    // Only the merge value, or only the remote: none either.
    local.git(&["config", "branch.feature.merge", "refs/heads/main"]);
    assert_eq!(upstream_of(&local.repo(), "feature").unwrap(), None);
    local.git(&["config", "--unset", "branch.feature.merge"]);
    local.git(&["config", "branch.feature.remote", "origin"]);
    assert_eq!(upstream_of(&local.repo(), "feature").unwrap(), None);
    // A branch that does not exist has none.
    assert_eq!(upstream_of(&local.repo(), "nowhere").unwrap(), None);
}

#[test]
fn home_remote_is_the_upstreams_remote_over_the_active_one() {
    let (remote, local) = cloned();
    local.git(&["remote", "add", "fork", &remote.url()]);
    local.git(&["config", "branch.main.remote", "fork"]);
    // `origin` stays the active remote.
    assert_eq!(
        home_remote(&local.repo(), Some("main")).unwrap(),
        Some("fork".into())
    );
}

#[test]
fn home_remote_without_an_upstream_is_the_active_remote() {
    let (remote, local) = cloned();
    local.git(&["remote", "add", "fork", &remote.url()]);
    local.git(&["config", "memegit.activeRemote", "fork"]);
    local.git(&["branch", "--no-track", "feature", "main"]);
    let repo = local.repo();
    assert_eq!(
        home_remote(&repo, Some("feature")).unwrap(),
        Some("fork".into())
    );
    assert_eq!(home_remote(&repo, None).unwrap(), Some("fork".into()));
    // An invalid upstream counts as none.
    local.git(&["config", "branch.feature.remote", "gone"]);
    local.git(&["config", "branch.feature.merge", "refs/heads/main"]);
    assert_eq!(
        home_remote(&local.repo(), Some("feature")).unwrap(),
        Some("fork".into())
    );
}

#[test]
fn home_remote_of_a_local_upstream_is_the_active_remote() {
    let (_remote, local) = cloned();
    local.git(&["branch", "feature", "main"]);
    local.git(&["config", "branch.feature.remote", "."]);
    local.git(&["config", "branch.feature.merge", "refs/heads/main"]);
    assert_eq!(
        home_remote(&local.repo(), Some("feature")).unwrap(),
        Some("origin".into())
    );
}

#[test]
fn home_remote_with_no_remote_at_all_is_none() {
    let repo = alone();
    assert_eq!(home_remote(&repo.repo(), Some("main")).unwrap(), None);
    assert_eq!(home_remote(&repo.repo(), None).unwrap(), None);
}

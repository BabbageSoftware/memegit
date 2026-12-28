//! The command line of every run that talks to a server, pinned byte for byte as the
//! operation log records it: building these runs through `net_plan(…).apply(cmd)` (a plain
//! plan: these runners have no prompt hub, and the remotes are local folders) changes none
//! of them. Against local bare repositories over `file://` only. A run the GitHub sign-in
//! answers carries its settings too; `tests/it/sign_in_plan.rs` pins them.

use std::path::Path;

use crate::common::TestRepo;
use perseus_core::oplog::OpLog;
use perseus_core::write::CancelToken;
use perseus_core::write::background_fetch::BackgroundFetch;
use perseus_core::write::net::{NetPlan, NetRun, NetTarget, net_plan};
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops;

/// What every run here places before its subcommand.
const SAFE: &str = "git -c protocol.ext.allow=never -c protocol.fd.allow=never";

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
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

/// The commands the log holds whose text has `needle`, oldest first.
fn logged(oplog: &OpLog, needle: &str) -> Vec<String> {
    oplog
        .list()
        .into_iter()
        .map(|e| e.command)
        .filter(|c| c.contains(needle))
        .collect()
}

#[tokio::test(flavor = "current_thread")]
async fn fetch_one_remote() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (writer, oplog) = local.writer();
    writer
        .fetch_remote(None, "origin", ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " fetch "),
        [format!("{SAFE} fetch --prune --progress -- origin")]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn fetch_all() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["remote", "add", "second", &remote.url()]);
    let (writer, oplog) = local.writer();
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    // One run per remote, each with one remote: never `--all`.
    assert_eq!(
        logged(&oplog, " fetch "),
        [
            format!("{SAFE} fetch --prune --progress -- origin"),
            format!("{SAFE} fetch --prune --progress -- second"),
        ]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn push_with_an_upstream() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.write("b.txt", b"b\n");
    local.commit("more");
    let (writer, oplog) = local.writer();
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " push "),
        [format!(
            "{SAFE} push --progress --porcelain --no-follow-tags -- origin \
             refs/heads/main:refs/heads/main"
        )]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn push_setting_the_upstream() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["switch", "-q", "-c", "feature"]);
    local.commit("feature");
    let (writer, oplog) = local.writer();
    let to = remote_ops::PushTo {
        remote: "origin".into(),
        name: "feature".into(),
        set_upstream: true,
    };
    writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " push "),
        [format!(
            "{SAFE} push --progress --porcelain --no-follow-tags --set-upstream -- origin \
             refs/heads/feature:refs/heads/feature"
        )]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn pull_fetches_the_upstreams_remote() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (writer, oplog) = local.writer();
    writer
        .pull(
            None,
            remote_ops::PullMode::FfIfPossible,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " fetch "),
        [format!("{SAFE} fetch --prune --progress -- origin")]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn delete_a_remote_branch() {
    let remote = remote_with_commit();
    remote.git(&["branch", "old", "main"]);
    let local = TestRepo::clone_from(&remote);
    let seen = local.git(&["rev-parse", "refs/remotes/origin/old"]);
    let (writer, oplog) = local.writer();
    writer
        .delete_remote_branch(None, "origin", "old", &seen, |_| {}, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " push "),
        [format!(
            "{SAFE} push --progress --porcelain --force-with-lease=refs/heads/old:{seen} -- origin \
             :refs/heads/old"
        )]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn clone() {
    let remote = remote_with_commit();
    let parent = tempfile::tempdir().unwrap();
    let dest = perseus_core::platform::canonical(parent.path())
        .unwrap()
        .join("copy");
    let (runner, oplog) = remote.runner();
    remote_ops::clone(&runner, &remote.url(), &dest, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " clone "),
        [format!(
            "{SAFE} clone --progress -- {} {}",
            remote.url(),
            dest.display()
        )]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn background_fetch() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    remote.git(&["branch", "new", "main"]);
    let (writer, oplog) = local.writer();
    let outcome = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(
        matches!(outcome, BackgroundFetch::Changed { .. }),
        "{outcome:?}"
    );
    assert_eq!(
        logged(&oplog, " fetch "),
        [format!("{SAFE} fetch --prune --progress -- origin")]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn pull_of_a_branch_not_checked_out_fetches_it() {
    let remote = remote_with_commit();
    remote.git(&["branch", "other", "main"]);
    let local = TestRepo::clone_from(&remote);
    local.git(&["branch", "--track", "other", "origin/other"]);
    let (writer, oplog) = local.writer();
    writer
        .pull_branch(
            None,
            "other",
            remote_ops::PullMode::FfOnly,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        logged(&oplog, " fetch "),
        [format!(
            "{SAFE} fetch --progress --write-fetch-head -- origin refs/heads/other"
        )]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn every_plan_is_plain_without_a_prompt_hub() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (runner, _) = local.runner();
    let dir: Option<&Path> = Some(local.path());
    let url = remote.url();
    for (repo_dir, run, target) in [
        (dir, NetRun::Fetch, NetTarget::Remote("origin")),
        (dir, NetRun::Push, NetTarget::Remote("origin")),
        (None, NetRun::Clone, NetTarget::Address(&url)),
    ] {
        assert_eq!(
            net_plan(&runner, repo_dir, run, target).await,
            NetPlan::default(),
            "{run:?}"
        );
    }
}

/// The guard every test runs under ([`crate::common::ONLY_FILES`]): through the app's runner with
/// the default test environment, a fetch from an `https` address is refused by Git before
/// any connection is tried. The address is on the reserved `.invalid` name, so even a
/// guard that failed could reach no host.
#[tokio::test(flavor = "current_thread")]
async fn the_test_environment_refuses_https_before_connecting() {
    let local = TestRepo::new();
    local.commit("base");
    let dir = tempfile::tempdir().unwrap();
    let trace = perseus_core::platform::canonical(dir.path())
        .unwrap()
        .join("trace.log");
    let trace_text = trace.to_string_lossy().into_owned();
    let (writer, _) = local.writer();
    let mut fetch = perseus_core::write::GitCmd::new(["fetch", "--", "https://perseus.invalid/x"]);
    // Set for this run, as the app sets a variable: the runner removes an inherited trace.
    fetch.extra_env = vec![("GIT_TRACE".into(), trace_text.clone())];
    let err = writer.run(fetch).await.unwrap_err();
    let said = err.detail.unwrap_or_default();
    assert!(said.contains("transport 'https' not allowed"), "{said}");
    // Git never started its HTTPS helper, the only program that would connect.
    let traced = std::fs::read_to_string(&trace).unwrap();
    assert!(traced.contains("fetch"), "{traced}");
    assert!(!traced.contains("remote-https"), "{traced}");
    assert!(!traced.contains("remote-curl"), "{traced}");
}

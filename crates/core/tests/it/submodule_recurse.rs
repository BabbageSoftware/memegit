//! What each action does to the work inside a submodule when the person's configuration
//! says `submodule.recurse=true`. memegit's questions never name a file inside a submodule
//! and its undo keeps no copy of one, so no action may change the files there: every
//! probe below gives a submodule, in turn, (a) a modified tracked file, (b) an untracked
//! file and (c) a staged change, runs the action as the app runs it, and checks that the
//! work is still there and the submodule's checked-out commit did not move. Where it
//! matters the commit the superproject records for the submodule differs between the two
//! sides, so a recursing Git would check the submodule out.
//!
//! Each probe prints one `PROBE` line per kind of work (run with `--nocapture`): the
//! action, the work, what the action answered, and whether the work was kept.

use std::cell::RefCell;

use crate::common::TestRepo;
use memegit_core::write::progress::Progress;
use memegit_core::write::remote_ops::PullMode;
use memegit_core::write::{CancelToken, FastForward, RepoWriter, SUBMODULE_NOT_DISCARDED};

/// The kinds of work a submodule's working tree can hold.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Work {
    /// `sm/s.txt` edited, not staged.
    Modified,
    /// `sm/u.txt`, new and untracked.
    Untracked,
    /// `sm/k.txt` edited and staged in the submodule's own index.
    Staged,
}

const WORK: [Work; 3] = [Work::Modified, Work::Untracked, Work::Staged];

/// How the superproject's branches stand to each other.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// `main` is behind `other`: `other` adds `b.txt` and moves `sm` from S1 to S2.
    Behind,
    /// As [`Shape::Behind`], and `main` has a commit of its own (`d.txt`).
    Diverged,
    /// As [`Shape::Behind`], and both branches change `c.txt`, so merging conflicts.
    Conflict,
}

/// A superproject `repo` with the submodule `sm` (from `sub`, commits `s1` and `s2`),
/// on `main` (`sm` checked out at S1); branch `other` (tip `b`) records S2.
struct Fx {
    repo: TestRepo,
    sub: TestRepo,
    s1: String,
    s2: String,
    b: String,
}

/// `git -C sm args` in `repo`, with an identity.
fn in_sm(repo: &TestRepo, args: &[&str]) -> String {
    let mut all = vec![
        "-C",
        "sm",
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@example.com",
        "-c",
        "commit.gpgsign=false",
    ];
    all.extend_from_slice(args);
    repo.git(&all)
}

/// The submodule's source: S1 holds `s.txt` and `k.txt`; S2 adds `t.txt`.
fn source() -> (TestRepo, String, String) {
    let sub = TestRepo::new();
    sub.write("s.txt", b"s\n");
    sub.write("k.txt", b"k\n");
    let s1 = sub.commit("S1");
    sub.write("t.txt", b"t\n");
    let s2 = sub.commit("S2");
    (sub, s1, s2)
}

/// The superproject of [`Fx`], built with recursion not yet configured.
fn fixture(shape: Shape) -> Fx {
    let (sub, s1, s2) = source();
    let repo = TestRepo::new();
    repo.git(&["config", "protocol.file.allow", "always"]);
    repo.write("a.txt", b"a\n");
    repo.write("c.txt", b"c\n");
    repo.commit("first");
    let url = sub.path().to_str().unwrap().to_owned();
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "-q",
        &url,
        "sm",
    ]);
    in_sm(&repo, &["checkout", "-q", &s1]);
    repo.commit("sm at S1");
    repo.git(&["switch", "-q", "-c", "other"]);
    in_sm(&repo, &["checkout", "-q", &s2]);
    repo.write("b.txt", b"b\n");
    if shape == Shape::Conflict {
        repo.write("c.txt", b"theirs\n");
    }
    let b = repo.commit("sm at S2");
    repo.git(&["switch", "-q", "main"]);
    in_sm(&repo, &["checkout", "-q", &s1]);
    match shape {
        Shape::Behind => {}
        Shape::Diverged => {
            repo.write("d.txt", b"d\n");
            repo.commit("main's own");
        }
        Shape::Conflict => {
            repo.write("c.txt", b"ours\n");
            repo.commit("main's own");
        }
    }
    Fx {
        repo,
        sub,
        s1,
        s2,
        b,
    }
}

/// Puts `work` into the submodule.
fn add_work(repo: &TestRepo, work: Work) {
    match work {
        Work::Modified => repo.write("sm/s.txt", b"edited\n"),
        Work::Untracked => repo.write("sm/u.txt", b"untracked\n"),
        Work::Staged => {
            repo.write("sm/k.txt", b"staged\n");
            in_sm(repo, &["add", "k.txt"]);
        }
    }
}

/// Whether `work` is still in the submodule as [`add_work`] left it.
fn kept(repo: &TestRepo, work: Work) -> bool {
    let read = |rel: &str| std::fs::read(repo.path().join(rel)).ok();
    match work {
        Work::Modified => read("sm/s.txt").as_deref() == Some(b"edited\n"),
        Work::Untracked => read("sm/u.txt").as_deref() == Some(b"untracked\n"),
        Work::Staged => {
            read("sm/k.txt").as_deref() == Some(b"staged\n")
                && repo.path().join("sm/.git").exists()
                && in_sm(repo, &["diff", "--cached", "--name-only"]) == "k.txt"
        }
    }
}

/// The commit checked out in the submodule, or `None` when it cannot be read.
fn sm_head(repo: &TestRepo) -> Option<String> {
    let out = crate::common::git_output(&repo.path().join("sm"), &["rev-parse", "HEAD"]);
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// What an action answered: `ok`, or its error's message.
fn said<T>(result: memegit_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(e) => format!("error: {}", e.message.lines().next().unwrap_or("")),
    }
}

/// Builds the superproject with `build`, turns recursion on, and for each kind of work
/// adds it, runs `act` through a writer, and checks the work was kept and the
/// submodule's commit did not move. Prints one `PROBE` line per kind; fails naming every
/// kind that was lost.
async fn probe(
    action: &str,
    build: impl Fn() -> Fx,
    act: impl AsyncFn(&Fx, &RepoWriter) -> String,
) {
    let mut lost = Vec::new();
    for work in WORK {
        let fx = build();
        fx.repo.git(&["config", "submodule.recurse", "true"]);
        add_work(&fx.repo, work);
        let head = sm_head(&fx.repo);
        let (writer, _) = fx.repo.writer();
        let answer = act(&fx, &writer).await;
        let (kept, moved) = (kept(&fx.repo, work), sm_head(&fx.repo) != head);
        let verdict = match (kept, answer == "ok") {
            (true, _) if moved => "kept, submodule checked out elsewhere",
            (true, true) => "kept",
            (true, false) => "kept (refused)",
            (false, _) => "WIPED",
        };
        println!("PROBE | {action} | {work:?} | {answer} | {verdict}");
        if !kept || moved {
            lost.push(format!("{work:?}: {verdict} ({answer})"));
        }
    }
    assert!(lost.is_empty(), "{action}: {lost:?}");
}

fn behind() -> Fx {
    fixture(Shape::Behind)
}

fn diverged() -> Fx {
    fixture(Shape::Diverged)
}

/// [`Shape::Conflict`] stopped in `git <args>` (run without recursion): the merge,
/// rebase or cherry-pick of `other` is waiting on `c.txt`.
fn stopped(args: &[&str]) -> Fx {
    let fx = fixture(Shape::Conflict);
    let mut all = vec!["-c", "submodule.recurse=false"];
    all.extend_from_slice(args);
    assert!(!fx.repo.try_git(&all), "{args:?} should stop");
    fx
}

fn no_progress() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

#[tokio::test]
async fn switching_to_a_branch_leaves_asubmodule_alone() {
    probe("switch to a branch", behind, async |_, w| {
        said(w.branch_switch("other").await)
    })
    .await;
}

#[tokio::test]
async fn checking_out_a_commit_leaves_asubmodule_alone() {
    probe("check out a commit", behind, async |fx, w| {
        said(w.checkout_detached(&fx.b).await)
    })
    .await;
}

#[tokio::test]
async fn switching_to_a_remote_branch_leaves_asubmodule_alone() {
    let build = || {
        let fx = behind();
        fx.repo.git(&["remote", "add", "origin", "/nowhere"]);
        fx.repo
            .git(&["update-ref", "refs/remotes/origin/topic", &fx.b]);
        fx
    };
    probe("switch to a remote branch", build, async |_, w| {
        said(w.remote_branch_switch("origin/topic").await)
    })
    .await;
}

#[tokio::test]
async fn a_new_branch_checked_out_leaves_asubmodule_alone() {
    probe("new branch, checked out", behind, async |fx, w| {
        said(w.branch_create("new", &fx.b, true).await)
    })
    .await;
}

#[tokio::test]
async fn a_fast_forward_merge_leaves_asubmodule_alone() {
    probe("merge (fast-forward)", behind, async |_, w| {
        said(w.merge("other", FastForward::WhenPossible).await)
    })
    .await;
}

#[tokio::test]
async fn a_merge_commit_leaves_asubmodule_alone() {
    probe("merge (--no-ff)", behind, async |_, w| {
        said(w.merge("other", FastForward::Never).await)
    })
    .await;
}

#[tokio::test]
async fn a_rebase_leaves_asubmodule_alone() {
    probe("rebase", diverged, async |_, w| {
        said(w.rebase("other").await)
    })
    .await;
}

#[tokio::test]
async fn a_cherry_pick_leaves_asubmodule_alone() {
    probe("cherry-pick", diverged, async |fx, w| {
        said(w.cherry_pick(&fx.b).await)
    })
    .await;
}

#[tokio::test]
async fn a_revert_leaves_asubmodule_alone() {
    // On `other`, with `sm` at S2: reverting its tip moves `sm` back to S1.
    let build = || {
        let fx = behind();
        fx.repo.git(&["switch", "-q", "other"]);
        in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
        fx
    };
    probe("revert", build, async |fx, w| said(w.revert(&fx.b).await)).await;
}

#[tokio::test]
async fn a_stash_save_leaves_asubmodule_alone() {
    let build = || {
        let fx = behind();
        fx.repo.write("a.txt", b"changed\n");
        fx
    };
    probe("stash save", build, async |_, w| {
        said(w.stash_save(None).await)
    })
    .await;
}

/// A stash that moves `sm` from S1 to S2 (and changes `a.txt`), made with `sm` checked
/// out at S2 and then put back at S1; its id.
fn with_stash_moving_sm() -> Fx {
    let fx = behind();
    in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
    fx.repo.write("a.txt", b"changed\n");
    fx.repo.git(&["add", "sm", "a.txt"]);
    fx.repo
        .git(&["-c", "submodule.recurse=false", "stash", "push", "-q"]);
    in_sm(&fx.repo, &["checkout", "-q", &fx.s1]);
    fx
}

#[tokio::test]
async fn a_stash_apply_leaves_asubmodule_alone() {
    probe("stash apply", with_stash_moving_sm, async |fx, w| {
        let oid = fx.repo.git(&["rev-parse", "stash@{0}"]);
        said(w.stash_apply(0, &oid).await)
    })
    .await;
}

#[tokio::test]
async fn a_stash_pop_leaves_asubmodule_alone() {
    probe("stash pop", with_stash_moving_sm, async |fx, w| {
        let oid = fx.repo.git(&["rev-parse", "stash@{0}"]);
        said(w.stash_pop(0, &oid).await)
    })
    .await;
}

#[tokio::test]
async fn adding_a_worktree_leaves_the_main_worktreessubmodule_alone() {
    probe("worktree add", behind, async |fx, w| {
        let folder = fx.repo.path().parent().unwrap().join("wt");
        said(
            w.worktree_add(folder.to_str().unwrap(), "other", None)
                .await,
        )
    })
    .await;
}

#[tokio::test]
async fn aborting_a_merge_leaves_asubmodule_alone() {
    let build = || stopped(&["merge", "other"]);
    probe("merge --abort", build, async |_, w| {
        said(w.op_abort().await)
    })
    .await;
}

#[tokio::test]
async fn aborting_a_rebase_leaves_asubmodule_alone() {
    let build = || stopped(&["rebase", "other"]);
    probe("rebase --abort", build, async |_, w| {
        said(w.op_abort().await)
    })
    .await;
}

#[tokio::test]
async fn aborting_a_cherry_pick_leaves_asubmodule_alone() {
    let build = || {
        let fx = fixture(Shape::Conflict);
        let b = fx.b.clone();
        assert!(
            !fx.repo
                .try_git(&["-c", "submodule.recurse=false", "cherry-pick", &b])
        );
        fx
    };
    probe("cherry-pick --abort", build, async |_, w| {
        said(w.op_abort().await)
    })
    .await;
}

/// [`stopped`], with `c.txt` resolved and staged.
fn resolved(args: &[&str]) -> Fx {
    let fx = stopped(args);
    fx.repo.write("c.txt", b"resolved\n");
    fx.repo.git(&["add", "c.txt"]);
    fx
}

#[tokio::test]
async fn continuing_a_merge_leaves_asubmodule_alone() {
    let build = || resolved(&["merge", "other"]);
    probe("merge --continue", build, async |_, w| {
        said(w.op_continue(false).await)
    })
    .await;
}

#[tokio::test]
async fn continuing_a_rebase_leaves_asubmodule_alone() {
    let build = || resolved(&["rebase", "other"]);
    probe("rebase --continue", build, async |_, w| {
        said(w.op_continue(false).await)
    })
    .await;
}

/// A clone of a [`Shape::Behind`] superproject whose `main` then moved to `other`'s tip
/// upstream, with its submodule checked out at S1: pulling moves `sm` to S2.
fn behind_upstream() -> (Fx, TestRepo) {
    let origin = behind();
    origin.repo.git(&[
        "-c",
        "submodule.recurse=false",
        "merge",
        "-q",
        "--ff-only",
        "other",
    ]);
    let clone = TestRepo::clone_from(&origin.repo);
    clone.git(&["config", "protocol.file.allow", "always"]);
    clone.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "-q",
        "--init",
    ]);
    in_sm(&clone, &["checkout", "-q", &origin.s1]);
    clone.git(&["reset", "-q", "--hard", "--no-recurse-submodules", "HEAD~1"]);
    let Fx {
        repo,
        sub,
        s1,
        s2,
        b,
    } = origin;
    (
        Fx {
            repo: clone,
            sub,
            s1,
            s2,
            b,
        },
        repo,
    )
}

async fn pull_probe(action: &str, mode: PullMode) {
    // The origin is kept alive beside each fixture.
    let origins = std::sync::Mutex::new(Vec::new());
    let build = || {
        let (fx, origin) = behind_upstream();
        origins.lock().unwrap().push(origin);
        fx
    };
    probe(action, build, async |fx, w| {
        let answer = said(w.pull(None, mode, no_progress(), &CancelToken::new()).await);
        // The pull did move the branch to the commit that records S2.
        assert_eq!(fx.repo.git(&["rev-parse", "HEAD"]), fx.b, "{action}");
        answer
    })
    .await;
}

#[tokio::test]
async fn a_pull_that_fast_forwards_leaves_asubmodule_alone() {
    pull_probe("pull (ff-only)", PullMode::FfOnly).await;
}

#[tokio::test]
async fn a_pull_that_merges_leaves_asubmodule_alone() {
    pull_probe("pull (merge)", PullMode::FfIfPossible).await;
}

#[tokio::test]
async fn a_pull_that_rebases_leaves_asubmodule_alone() {
    pull_probe("pull (rebase)", PullMode::Rebase).await;
}

/// A pull's fetch keeps the person's setting: with `submodule.recurse=true` a submodule
/// commit the pulled commits record is fetched into the submodule's repository, as Git
/// fetches it for the person; the submodule's working tree is not updated.
#[tokio::test]
async fn a_pulls_fetch_still_fetches_into_the_submodule() {
    let (fx, origin) = behind_upstream();
    // A newer commit of the submodule, made after the clone, recorded upstream.
    fx.sub.write("n.txt", b"n\n");
    let s3 = fx.sub.commit("S3");
    in_sm(&origin, &["fetch", "-q"]);
    in_sm(&origin, &["checkout", "-q", &s3]);
    origin.commit("sm at S3");
    let has_s3 = || {
        crate::common::git_output(&fx.repo.path().join("sm"), &["cat-file", "-e", &s3])
            .status
            .success()
    };
    assert!(!has_s3());
    fx.repo.git(&["config", "submodule.recurse", "true"]);
    let (writer, _) = fx.repo.writer();
    writer
        .pull(None, PullMode::FfOnly, no_progress(), &CancelToken::new())
        .await
        .expect("pull");
    assert!(has_s3());
    assert_eq!(sm_head(&fx.repo).as_deref(), Some(fx.s1.as_str()));
}

#[tokio::test]
async fn a_hard_reset_leaves_asubmodule_alone() {
    probe("reset --hard", behind, async |fx, w| {
        said(w.reset(&fx.b, memegit_core::write::ResetMode::Hard).await)
    })
    .await;
}

/// The submodule entry itself, changed (`sm` checked out at S2 while S1 is recorded):
/// staging it stages the commit and changes nothing inside it.
#[tokio::test]
async fn staging_asubmodule_entry_leaves_its_files_alone() {
    let build = || {
        let fx = behind();
        in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
        fx
    };
    probe("stage the submodule entry", build, async |_, w| {
        said(w.stage(&["sm".to_string()]).await)
    })
    .await;
}

/// Discarding the submodule entry itself (changed: `sm` checked out at S2 while S1 is
/// recorded) changes nothing inside it and says so, in place of reporting a discard that
/// did not happen.
#[tokio::test]
async fn discarding_asubmodule_entry_leaves_its_files_alone_and_says_so() {
    let build = || {
        let fx = behind();
        in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
        fx.repo.write("a.txt", b"changed\n");
        fx
    };
    let answers = RefCell::new(Vec::new());
    probe("discard the submodule entry", build, async |fx, w| {
        let answer = said(w.discard(&["sm".to_string(), "a.txt".to_string()]).await);
        // Nothing was discarded: not `a.txt` either.
        answers
            .borrow_mut()
            .push((answer.clone(), fx.repo.read("a.txt")));
        answer
    })
    .await;
    for (answer, a) in answers.into_inner() {
        assert_eq!(answer, format!("error: {SUBMODULE_NOT_DISCARDED}"));
        assert_eq!(a, b"changed\n");
    }
}

/// The same with only work inside the submodule (its commit is the recorded one).
#[tokio::test]
async fn discarding_asubmodule_with_only_work_inside_says_so() {
    let answers = RefCell::new(Vec::new());
    probe(
        "discard the submodule entry (same commit)",
        behind,
        async |_, w| {
            let answer = said(w.discard(&["sm".to_string()]).await);
            answers.borrow_mut().push(answer.clone());
            answer
        },
    )
    .await;
    for answer in answers.into_inner() {
        assert_eq!(answer, format!("error: {SUBMODULE_NOT_DISCARDED}"));
    }
}

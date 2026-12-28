//! What each action does to the work inside a submodule when the person's configuration
//! says `submodule.recurse=true`. GitPerseus's questions never name a file inside a submodule
//! and its undo keeps no copy of one, so no action may change the files there: every
//! probe below gives a submodule, in turn, (a) a modified tracked file, (b) an untracked
//! file and (c) a staged change, runs the action as the app runs it, and checks that the
//! work is still there and the submodule's checked-out commit did not move. Where it
//! matters the commit the superproject records for the submodule differs between the two
//! sides, so a recursing Git would check the submodule out.
//!
//! Each probe prints one `PROBE` line per kind of work (run with `--nocapture`): the
//! action, the work, what the action answered, and whether the work was kept.

use crate::common::TestRepo;
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops::PullMode;
use perseus_core::write::{CancelToken, FastForward, RepoWriter, SUBMODULE_NOT_DISCARDED};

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
fn said<T>(result: perseus_core::Result<T>) -> String {
    match result {
        Ok(_) => "ok".into(),
        Err(e) => format!("error: {}", e.message.lines().next().unwrap_or("")),
    }
}

/// What a probe's action must answer: [`OK`], or `error: ` and the refusal's fixed text.
const OK: &str = "ok";

/// Builds the superproject with `build`, turns recursion on, and for each kind of work
/// adds it, runs `act` through a writer, and checks that it answered `expect` (so a probe
/// cannot pass because the action failed for another reason), that the work was kept and
/// that the submodule's commit did not move. Prints one `PROBE` line per kind; fails
/// naming every kind that was lost or answered otherwise.
async fn probe(
    action: &str,
    expect: &str,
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
        if !kept || moved || answer != expect {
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
async fn switching_to_a_branch_leaves_a_submodule_alone() {
    probe("switch to a branch", OK, behind, async |fx, w| {
        let answer = said(w.branch_switch("other").await);
        assert_eq!(fx.repo.git(&["symbolic-ref", "--short", "HEAD"]), "other");
        answer
    })
    .await;
}

#[tokio::test]
async fn checking_out_a_commit_leaves_a_submodule_alone() {
    probe("check out a commit", OK, behind, async |fx, w| {
        said(w.checkout_detached(&fx.b).await)
    })
    .await;
}

#[tokio::test]
async fn switching_to_a_remote_branch_leaves_a_submodule_alone() {
    let build = || {
        let fx = behind();
        fx.repo.git(&["remote", "add", "origin", "/nowhere"]);
        fx.repo
            .git(&["update-ref", "refs/remotes/origin/topic", &fx.b]);
        fx
    };
    probe("switch to a remote branch", OK, build, async |_, w| {
        said(w.remote_branch_switch("origin/topic").await)
    })
    .await;
}

#[tokio::test]
async fn a_new_branch_checked_out_leaves_a_submodule_alone() {
    probe("new branch, checked out", OK, behind, async |fx, w| {
        said(w.branch_create("new", &fx.b, true).await)
    })
    .await;
}

#[tokio::test]
async fn a_fast_forward_merge_leaves_a_submodule_alone() {
    probe("merge (fast-forward)", OK, behind, async |_, w| {
        said(w.merge("other", FastForward::WhenPossible).await)
    })
    .await;
}

#[tokio::test]
async fn a_merge_commit_leaves_a_submodule_alone() {
    probe("merge (--no-ff)", OK, behind, async |_, w| {
        said(w.merge("other", FastForward::Never).await)
    })
    .await;
}

#[tokio::test]
async fn a_rebase_leaves_a_submodule_alone() {
    probe("rebase", OK, diverged, async |_, w| {
        said(w.rebase("other").await)
    })
    .await;
}

#[tokio::test]
async fn a_cherry_pick_leaves_a_submodule_alone() {
    probe("cherry-pick", OK, diverged, async |fx, w| {
        said(w.cherry_pick(&fx.b).await)
    })
    .await;
}

#[tokio::test]
async fn a_revert_leaves_a_submodule_alone() {
    // On `other`, with `sm` at S2: reverting its tip moves `sm` back to S1.
    let build = || {
        let fx = behind();
        fx.repo.git(&["switch", "-q", "other"]);
        in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
        fx
    };
    probe("revert", OK, build, async |fx, w| {
        said(w.revert(&fx.b).await)
    })
    .await;
}

#[tokio::test]
async fn a_stash_save_leaves_a_submodule_alone() {
    let build = || {
        let fx = behind();
        fx.repo.write("a.txt", b"changed\n");
        fx
    };
    probe("stash save", OK, build, async |_, w| {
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
async fn a_stash_apply_leaves_a_submodule_alone() {
    probe("stash apply", OK, with_stash_moving_sm, async |fx, w| {
        let oid = fx.repo.git(&["rev-parse", "stash@{0}"]);
        said(w.stash_apply(0, &oid).await)
    })
    .await;
}

#[tokio::test]
async fn a_stash_pop_leaves_a_submodule_alone() {
    probe("stash pop", OK, with_stash_moving_sm, async |fx, w| {
        let oid = fx.repo.git(&["rev-parse", "stash@{0}"]);
        said(w.stash_pop(0, &oid).await)
    })
    .await;
}

#[tokio::test]
async fn adding_a_worktree_leaves_the_main_worktree_s_submodule_alone() {
    probe("worktree add", OK, behind, async |fx, w| {
        let folder = fx.repo.path().parent().unwrap().join("wt");
        said(
            w.worktree_add(folder.to_str().unwrap(), "other", None)
                .await,
        )
    })
    .await;
}

#[tokio::test]
async fn aborting_a_merge_leaves_a_submodule_alone() {
    let build = || stopped(&["merge", "other"]);
    probe("merge --abort", OK, build, async |_, w| {
        said(w.op_abort().await)
    })
    .await;
}

#[tokio::test]
async fn aborting_a_rebase_leaves_a_submodule_alone() {
    let build = || stopped(&["rebase", "other"]);
    probe("rebase --abort", OK, build, async |_, w| {
        said(w.op_abort().await)
    })
    .await;
}

#[tokio::test]
async fn aborting_a_cherry_pick_leaves_a_submodule_alone() {
    let build = || {
        let fx = fixture(Shape::Conflict);
        let b = fx.b.clone();
        assert!(
            !fx.repo
                .try_git(&["-c", "submodule.recurse=false", "cherry-pick", &b])
        );
        fx
    };
    probe("cherry-pick --abort", OK, build, async |_, w| {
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
async fn continuing_a_merge_leaves_a_submodule_alone() {
    let build = || resolved(&["merge", "other"]);
    probe("merge --continue", OK, build, async |_, w| {
        said(w.op_continue(false).await)
    })
    .await;
}

#[tokio::test]
async fn continuing_a_rebase_leaves_a_submodule_alone() {
    let build = || resolved(&["rebase", "other"]);
    probe("rebase --continue", OK, build, async |_, w| {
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
    probe(action, OK, build, async |fx, w| {
        let answer = said(w.pull(None, mode, no_progress(), &CancelToken::new()).await);
        // The pull did move the branch to the commit that records S2.
        assert_eq!(fx.repo.git(&["rev-parse", "HEAD"]), fx.b, "{action}");
        answer
    })
    .await;
}

#[tokio::test]
async fn a_pull_that_fast_forwards_leaves_a_submodule_alone() {
    pull_probe("pull (ff-only)", PullMode::FfOnly).await;
}

#[tokio::test]
async fn a_pull_that_merges_leaves_a_submodule_alone() {
    pull_probe("pull (merge)", PullMode::FfIfPossible).await;
}

#[tokio::test]
async fn a_pull_that_rebases_leaves_a_submodule_alone() {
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
async fn a_hard_reset_leaves_a_submodule_alone() {
    probe("reset --hard", OK, behind, async |fx, w| {
        said(w.reset(&fx.b, perseus_core::write::ResetMode::Hard).await)
    })
    .await;
}

/// The submodule entry itself, changed (`sm` checked out at S2 while S1 is recorded):
/// staging it stages the commit and changes nothing inside it.
#[tokio::test]
async fn staging_a_submodule_entry_leaves_its_files_alone() {
    let build = || {
        let fx = behind();
        in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
        fx
    };
    probe("stage the submodule entry", OK, build, async |_, w| {
        said(w.stage(&["sm".to_string()]).await)
    })
    .await;
}

/// Discarding the submodule entry itself (changed: `sm` checked out at S2 while S1 is
/// recorded) changes nothing inside it and says so, in place of reporting a discard that
/// did not happen.
#[tokio::test]
async fn discarding_a_submodule_entry_leaves_its_files_alone_and_says_so() {
    let build = || {
        let fx = behind();
        in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
        fx.repo.write("a.txt", b"changed\n");
        fx
    };
    let refused = format!("error: {SUBMODULE_NOT_DISCARDED}");
    probe(
        "discard the submodule entry",
        &refused,
        build,
        async |fx, w| {
            let answer = said(w.discard(&["sm".to_string(), "a.txt".to_string()]).await);
            // Nothing was discarded: not `a.txt` either.
            assert_eq!(fx.repo.read("a.txt"), b"changed\n");
            answer
        },
    )
    .await;
}

/// The same with only work inside the submodule (its commit is the recorded one).
#[tokio::test]
async fn discarding_a_submodule_with_only_work_inside_says_so() {
    let refused = format!("error: {SUBMODULE_NOT_DISCARDED}");
    let action = "discard the submodule entry (same commit)";
    probe(action, &refused, behind, async |_, w| {
        said(w.discard(&["sm".to_string()]).await)
    })
    .await;
}

/// A path inside a submodule (a call the interface never makes: it lists the submodule's
/// entry only) is refused with the same sentence, and nothing inside is touched.
#[tokio::test]
async fn discarding_a_path_inside_a_submodule_says_so() {
    let refused = format!("error: {SUBMODULE_NOT_DISCARDED}");
    for path in ["sm/s.txt", "sm/u.txt", "sm/k.txt", "sm/d/"] {
        probe(
            &format!("discard {path}"),
            &refused,
            behind,
            async |fx, w| {
                fx.repo.write("sm/d/x.txt", b"x\n");
                let answer = said(w.discard(&[path.to_string()]).await);
                assert_eq!(fx.repo.read("sm/d/x.txt"), b"x\n");
                answer
            },
        )
        .await;
    }
}

// ----- the notice: submodules a step left behind -----

/// What the submodule notices of a writer heard, one list of paths per notice.
type Heard = std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>;

/// A writer on `repo` whose notices of submodules left behind are collected.
fn listening(repo: &TestRepo) -> (RepoWriter, Heard) {
    let (writer, _) = repo.writer();
    let heard = Heard::default();
    let into = heard.clone();
    writer.on_submodules_left_behind(move |paths| into.lock().unwrap().push(paths));
    (writer, heard)
}

/// What `heard` holds once every look `writer` started has ended.
async fn heard(writer: &RepoWriter, heard: &Heard) -> Vec<Vec<String>> {
    writer.submodule_looks_done().await;
    heard.lock().unwrap().clone()
}

/// A switch to a branch that records another commit for `sm` leaves it behind: told once,
/// with its path. Undoing the switch, with `sm` still where it was, tells nothing; undoing
/// it after the person updated `sm` to the branch's commit tells again.
#[tokio::test]
async fn a_switch_that_leaves_a_submodule_behind_says_so_once() {
    let fx = behind();
    fx.repo.git(&["config", "submodule.recurse", "true"]);
    let (writer, notices) = listening(&fx.repo);
    writer.branch_switch("other").await.expect("switch");
    assert_eq!(heard(&writer, &notices).await, [vec!["sm".to_string()]]);

    crate::common::undo_newest(&writer).await.expect("undo");
    assert_eq!(fx.repo.git(&["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(
        heard(&writer, &notices).await.len(),
        1,
        "sm is at main's commit again"
    );

    writer.branch_switch("other").await.expect("switch");
    in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
    crate::common::undo_newest(&writer).await.expect("undo");
    assert_eq!(heard(&writer, &notices).await.len(), 3);
    assert_eq!(heard(&writer, &notices).await[2], ["sm"]);
}

/// A pull that moves the branch to a commit recording another commit for `sm` says so.
#[tokio::test]
async fn a_pull_that_leaves_a_submodule_behind_says_so() {
    let (fx, _origin) = behind_upstream();
    let (writer, notices) = listening(&fx.repo);
    writer
        .pull(None, PullMode::FfOnly, no_progress(), &CancelToken::new())
        .await
        .expect("pull");
    assert_eq!(heard(&writer, &notices).await, [vec!["sm".to_string()]]);
}

/// The person moved `sm` themselves, and both branches record the same commit for it: the
/// switch did not leave it behind, so nothing is said. Nor is anything said without a
/// submodule, nor for a step that did not move HEAD.
#[tokio::test]
async fn nothing_is_said_when_the_step_did_not_leave_a_submodule_behind() {
    let fx = behind();
    fx.repo.git(&["branch", "same", "main"]);
    in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
    let (writer, notices) = listening(&fx.repo);
    writer.branch_switch("same").await.expect("switch");
    writer.stage(&["a.txt".to_string()]).await.expect("stage");
    assert_eq!(heard(&writer, &notices).await, Vec::<Vec<String>>::new());

    let plain = TestRepo::new();
    plain.write("a.txt", b"a\n");
    plain.commit("first");
    plain.git(&["switch", "-q", "-c", "other"]);
    plain.write("a.txt", b"b\n");
    plain.commit("second");
    let (writer, notices) = listening(&plain);
    writer.branch_switch("main").await.expect("switch");
    assert_eq!(heard(&writer, &notices).await, Vec::<Vec<String>>::new());
}

/// The person's own move of a submodule, committed, then taken back off the branch with
/// its move still staged (an undo of the commit, a soft reset over it): HEAD now records
/// the old commit, but the index stages the person's, so `git submodule update` would undo
/// their move rather than finish anything. Nothing is said.
#[tokio::test]
async fn a_staged_move_of_the_persons_own_is_not_told() {
    let fx = behind();
    let base = fx.repo.git(&["rev-parse", "HEAD"]);
    in_sm(&fx.repo, &["checkout", "-q", &fx.s2]);
    fx.repo.git(&["add", "sm"]);
    let (writer, notices) = listening(&fx.repo);
    writer.commit("move sm", false).await.expect("commit");
    crate::common::undo_newest(&writer).await.expect("undo");
    assert_eq!(fx.repo.git(&["rev-parse", "HEAD"]), base);
    assert!(
        fx.repo
            .git(&["diff", "--cached", "--name-only"])
            .contains("sm")
    );
    assert_eq!(heard(&writer, &notices).await, Vec::<Vec<String>>::new());

    fx.repo.git(&["commit", "-q", "-m", "move sm"]);
    writer
        .reset(&base, perseus_core::write::ResetMode::Soft)
        .await
        .expect("soft reset");
    assert_eq!(fx.repo.git(&["rev-parse", "HEAD"]), base);
    assert_eq!(heard(&writer, &notices).await, Vec::<Vec<String>>::new());

    // The ordinary switch still says so.
    fx.repo
        .git(&["reset", "-q", "--no-recurse-submodules", "--", "sm"]);
    in_sm(&fx.repo, &["checkout", "-q", &fx.s1]);
    writer.branch_switch("other").await.expect("switch");
    assert_eq!(heard(&writer, &notices).await, [vec!["sm".to_string()]]);
}

/// Several submodules left behind are told in one notice.
#[tokio::test]
async fn several_submodules_left_behind_are_told_together() {
    let (sub, s1, s2) = source();
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    let url = sub.path().to_str().unwrap().to_owned();
    let at = |commit: &str| {
        for path in ["sm", "sm2"] {
            let out =
                crate::common::git_output(&repo.path().join(path), &["checkout", "-q", commit]);
            assert!(out.status.success());
        }
    };
    for path in ["sm", "sm2"] {
        repo.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            &url,
            path,
        ]);
    }
    at(&s1);
    repo.commit("both at S1");
    repo.git(&["switch", "-q", "-c", "other"]);
    at(&s2);
    repo.commit("both at S2");
    repo.git(&["switch", "-q", "main"]);
    at(&s1);
    let (writer, notices) = listening(&repo);
    writer.branch_switch("other").await.expect("switch");
    assert_eq!(
        heard(&writer, &notices).await,
        [vec!["sm".to_string(), "sm2".to_string()]]
    );
}

/// Timing, run by hand (`--ignored --nocapture`): 40 switches between two branches in a
/// repository with no submodule (300 files, 10 differing), through the writer. Prints the
/// mean and the median of one switch.
#[tokio::test]
#[ignore = "timing, run by hand"]
async fn switch_timing_without_submodules() {
    let repo = TestRepo::new();
    for i in 0..300 {
        repo.write(
            &format!("d{}/f{i}.txt", i % 10),
            format!("{i}\n").as_bytes(),
        );
    }
    repo.commit("first");
    repo.git(&["switch", "-q", "-c", "other"]);
    for i in 0..10 {
        repo.write(&format!("d{i}/f{i}.txt"), b"other\n");
    }
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    // As in the app: a listener for submodules left behind is set.
    let (writer, _notices) = listening(&repo);
    let mut times = Vec::new();
    for round in 0..40 {
        let to = if round % 2 == 0 { "other" } else { "main" };
        let clock = std::time::Instant::now();
        writer.branch_switch(to).await.expect("switch");
        times.push(clock.elapsed().as_secs_f64() * 1000.0);
    }
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(f64::total_cmp);
    println!(
        "TIMING | switch, no submodule | mean {mean:.2} ms | median {:.2} ms",
        times[times.len() / 2]
    );
}

/// Copies the folder `from` to `to`, files and folders only.
fn copy_tree(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Timing, run by hand (`--ignored --nocapture`): a switch that leaves 500 submodules
/// behind (`main` records S1 for each, `other` S2; each is checked out at S1). Prints, from
/// the switch's start, when the write turn was freed, when the switch's result returned
/// and when the notice was told; medians of 5.
#[tokio::test]
#[ignore = "timing, run by hand"]
async fn turn_held_by_a_switch_leaving_500_submodules_behind() {
    const N: usize = 500;
    let (sub, s1, s2) = source();
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("first");
    // One clone with its own `.git` folder, copied N times: no Git process per submodule.
    let seed = repo.path().parent().unwrap().join("seed");
    let out = crate::common::git_output(
        repo.path().parent().unwrap(),
        &["clone", "-q", sub.path().to_str().unwrap(), "seed"],
    );
    assert!(out.status.success());
    assert!(
        crate::common::git_output(&seed, &["checkout", "-q", &s1])
            .status
            .success()
    );
    let mut modules = String::new();
    let (mut at_s1, mut at_s2) = (
        vec!["update-index".to_string(), "--add".to_string()],
        Vec::new(),
    );
    at_s2.extend(at_s1.clone());
    for i in 0..N {
        let path = format!("m/sm{i}");
        copy_tree(&seed, &repo.path().join(&path));
        modules.push_str(&format!(
            "[submodule \"{path}\"]\n\tpath = {path}\n\turl = {}\n",
            sub.path().display()
        ));
        at_s1.extend(["--cacheinfo".to_string(), format!("160000,{s1},{path}")]);
        at_s2.extend(["--cacheinfo".to_string(), format!("160000,{s2},{path}")]);
    }
    repo.write(".gitmodules", modules.as_bytes());
    repo.git(&["add", ".gitmodules"]);
    repo.git(&at_s1.iter().map(String::as_str).collect::<Vec<_>>());
    repo.git(&["commit", "-q", "-m", "at S1"]);
    repo.git(&["branch", "other"]);
    repo.git(&["switch", "-q", "other"]);
    repo.git(&at_s2.iter().map(String::as_str).collect::<Vec<_>>());
    repo.git(&["commit", "-q", "-m", "at S2"]);
    repo.git(&["switch", "-q", "--no-recurse-submodules", "main"]);

    let (writer, notices) = listening(&repo);
    let writer = std::sync::Arc::new(writer);
    let (mut held, mut returned, mut told) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..5 {
        let before = heard(&writer, &notices).await.len();
        let start = std::time::Instant::now();
        let watcher = {
            let writer = writer.clone();
            tokio::spawn(async move {
                while !writer.turn_held() {
                    tokio::task::yield_now().await;
                }
                while writer.turn_held() {
                    tokio::time::sleep(std::time::Duration::from_micros(200)).await;
                }
                std::time::Instant::now()
            })
        };
        writer.branch_switch("other").await.expect("switch");
        let back = std::time::Instant::now();
        writer.submodule_looks_done().await;
        let done = std::time::Instant::now();
        let freed = watcher.await.unwrap();
        let now = heard(&writer, &notices).await;
        assert_eq!(now.len(), before + 1);
        assert_eq!(now.last().unwrap().len(), N);
        let ms = |at: std::time::Instant| (at - start).as_secs_f64() * 1000.0;
        held.push(ms(freed));
        returned.push(ms(back));
        told.push(ms(done));
        repo.git(&["switch", "-q", "--no-recurse-submodules", "main"]);
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    println!(
        "TIMING | switch leaving {N} submodules behind, from its start | turn freed {:.1} ms | result returned {:.1} ms | notice told {:.1} ms",
        median(&mut held),
        median(&mut returned),
        median(&mut told)
    );
}

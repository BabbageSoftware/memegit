//! What a merge, rebase, cherry-pick, revert or reset would do, read with `gix` from real
//! repositories made with `git`, and checked against what `git` then does.

mod common;

use std::path::Path;
use std::process::Command;

use common::TestRepo;
use memegit_core::read::forecast::{Forecast, ForecastKind, WALK_LIMIT, forecast};

const KINDS: [ForecastKind; 5] = [
    ForecastKind::Merge,
    ForecastKind::Rebase,
    ForecastKind::CherryPick,
    ForecastKind::Revert,
    ForecastKind::Reset,
];

fn ask(t: &TestRepo, kind: ForecastKind, rev: &str) -> Forecast {
    forecast(&t.repo(), kind, rev).unwrap()
}

fn moves(to: &str, leaves: u32, joins: u32) -> Forecast {
    Forecast::Moves {
        to: to.into(),
        leaves,
        joins,
    }
}

fn adds(parents: &[&str], joins: u32) -> Forecast {
    Forecast::Adds {
        parents: parents.iter().map(|p| p.to_string()).collect(),
        joins,
    }
}

fn copies(onto: &str, commits: u32) -> Forecast {
    Forecast::Copies {
        onto: onto.into(),
        commits,
    }
}

/// Commits `n` changes to files named after `tag`; returns their ids, oldest first.
fn commits(t: &TestRepo, tag: &str, n: usize) -> Vec<String> {
    (0..n)
        .map(|i| {
            t.write(&format!("{tag}{i}.txt"), format!("{tag} {i}\n").as_bytes());
            t.commit(&format!("{tag} {i}"))
        })
        .collect()
}

/// Makes branch `name` at HEAD with `n` commits on it, then checks `main` out again;
/// returns its commits, oldest first.
fn branch_ahead(t: &TestRepo, name: &str, n: usize) -> Vec<String> {
    t.git(&["checkout", "-q", "-b", name]);
    let ids = commits(t, name, n);
    t.git(&["checkout", "-q", "main"]);
    ids
}

fn head(t: &TestRepo) -> String {
    t.git(&["rev-parse", "HEAD"])
}

/// `main` at A, `f` two commits ahead of A. Returns A and `f`'s commit.
fn fast_forward_case(t: &TestRepo) -> (String, String) {
    let a = commits(t, "base", 1).remove(0);
    let f = branch_ahead(t, "f", 2);
    (a, f[1].clone())
}

/// `main` 1 ahead, `f` 3 ahead of their fork. Returns `main`'s and `f`'s commits.
fn diverged_case(t: &TestRepo) -> (String, String) {
    commits(t, "base", 1);
    let f = branch_ahead(t, "f", 3);
    let main = commits(t, "main", 1).remove(0);
    (main, f[2].clone())
}

/// `f` an ancestor of `main`, with a merge commit between. Returns `f`'s commit and the
/// number of commits `main` has that `f` has not.
fn merge_between_case(t: &TestRepo) -> (String, u32) {
    let f = commits(t, "base", 1).remove(0);
    t.git(&["branch", "f"]);
    branch_ahead(t, "side", 1);
    commits(t, "main", 1);
    t.git(&["merge", "-q", "--no-ff", "--no-edit", "side"]);
    let count: u32 = t.git(&["rev-list", "--count", "f..main"]).parse().unwrap();
    assert_eq!(count, 3);
    (f, count)
}

// ---- Merge ----

#[test]
fn merge_of_a_branch_ahead_moves_forward() {
    let t = TestRepo::new();
    let (_, f) = fast_forward_case(&t);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        moves(&f, 0, 2)
    );
}

#[test]
fn merge_with_fast_forward_off_adds_a_merge_commit() {
    for value in ["false", "no"] {
        let t = TestRepo::new();
        let (a, f) = fast_forward_case(&t);
        t.git(&["config", "merge.ff", value]);
        assert_eq!(
            ask(&t, ForecastKind::Merge, "refs/heads/f"),
            adds(&[&a, &f], 2),
            "merge.ff={value}"
        );
    }
}

#[test]
fn merge_of_an_ancestor_changes_nothing() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    t.git(&["branch", "f"]);
    commits(&t, "main", 2);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        Forecast::Nothing
    );
}

#[test]
fn merge_of_a_diverged_branch_adds_a_merge_commit() {
    let t = TestRepo::new();
    let (main, f) = diverged_case(&t);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        adds(&[&main, &f], 3)
    );
}

#[test]
fn merge_of_a_diverged_branch_with_fast_forward_only_is_unknown() {
    let t = TestRepo::new();
    diverged_case(&t);
    t.git(&["config", "merge.ff", "only"]);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        Forecast::Unknown
    );
}

#[test]
fn merge_with_branch_merge_options_is_unknown() {
    let t = TestRepo::new();
    fast_forward_case(&t);
    t.git(&["config", "branch.main.mergeoptions", "--no-ff"]);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        Forecast::Unknown
    );
}

#[test]
fn merge_with_signatures_verified_is_unknown() {
    let t = TestRepo::new();
    fast_forward_case(&t);
    t.git(&["config", "merge.verifySignatures", "true"]);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        Forecast::Unknown
    );
}

#[test]
fn merge_of_an_annotated_tag_follows_it_to_its_commit() {
    let t = TestRepo::new();
    let (_, f) = fast_forward_case(&t);
    t.git(&["tag", "-a", "v1", "-m", "annotated", &f]);
    assert!(matches!(
        ask(&t, ForecastKind::Merge, "refs/tags/v1"),
        Forecast::Moves { to, .. } if to == f
    ));
}

/// `fast_forward_case`, then an annotated tag `v1` at `f`'s commit renamed to `renamed`
/// (`git tag renamed v1; git tag -d v1`): the tag object still says `v1`. Returns HEAD's
/// commit and `f`'s.
fn renamed_tag_case(t: &TestRepo) -> (String, String) {
    let (a, f) = fast_forward_case(t);
    t.git(&["tag", "-a", "v1", "-m", "annotated", &f]);
    t.git(&["tag", "renamed", "v1"]);
    t.git(&["tag", "-d", "v1"]);
    (a, f)
}

#[test]
fn merge_of_a_renamed_annotated_tag_that_would_move_is_unknown() {
    let t = TestRepo::new();
    renamed_tag_case(&t);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/tags/renamed"),
        Forecast::Unknown
    );
}

#[test]
fn merge_with_fast_forward_only_and_nothing_ahead_moves() {
    let t = TestRepo::new();
    let (_, f) = fast_forward_case(&t);
    t.git(&["config", "merge.ff", "only"]);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/f"),
        moves(&f, 0, 2)
    );
}

// ---- Rebase ----

#[test]
fn rebase_with_rebase_merges_off_onto_an_ancestor_with_a_merge_between_copies() {
    let t = TestRepo::new();
    let (f, count) = merge_between_case(&t);
    t.git(&["config", "rebase.rebaseMerges", "false"]);
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/f"),
        copies(&f, count)
    );
}

#[test]
fn rebase_onto_the_same_commit_changes_nothing() {
    let t = TestRepo::new();
    commits(&t, "base", 2);
    t.git(&["branch", "f"]);
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/f"),
        Forecast::Nothing
    );
}

#[test]
fn rebase_onto_a_descendant_moves_forward() {
    let t = TestRepo::new();
    let (_, f) = fast_forward_case(&t);
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/f"),
        moves(&f, 0, 2)
    );
}

#[test]
fn rebase_onto_a_linear_ancestor_changes_nothing() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    t.git(&["branch", "f"]);
    commits(&t, "main", 2);
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/f"),
        Forecast::Nothing
    );
}

#[test]
fn rebase_onto_a_diverged_branch_copies_the_branch() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    let f = branch_ahead(&t, "f", 1).remove(0);
    commits(&t, "main", 2);
    assert_eq!(ask(&t, ForecastKind::Rebase, "refs/heads/f"), copies(&f, 2));
}

#[test]
fn rebase_onto_an_ancestor_with_a_merge_between_copies() {
    let t = TestRepo::new();
    let (f, count) = merge_between_case(&t);
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/f"),
        copies(&f, count)
    );
}

#[test]
fn rebase_keeping_merges_onto_an_ancestor_with_a_merge_between_is_unknown() {
    let t = TestRepo::new();
    merge_between_case(&t);
    t.git(&["config", "rebase.rebaseMerges", "true"]);
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/f"),
        Forecast::Unknown
    );
}

// ---- Cherry-pick and revert ----

#[test]
fn cherry_pick_of_a_commit_elsewhere_adds_a_commit() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    let c = branch_ahead(&t, "f", 1).remove(0);
    let main = commits(&t, "main", 1).remove(0);
    assert_eq!(ask(&t, ForecastKind::CherryPick, &c), adds(&[&main], 1));
}

#[test]
fn cherry_pick_of_a_commit_below_head_is_moot() {
    let t = TestRepo::new();
    let c = commits(&t, "base", 2).remove(0);
    assert_eq!(ask(&t, ForecastKind::CherryPick, &c), Forecast::Moot);
}

#[test]
fn revert_of_a_commit_below_head_adds_a_commit() {
    let t = TestRepo::new();
    let ids = commits(&t, "base", 2);
    assert_eq!(ask(&t, ForecastKind::Revert, &ids[0]), adds(&[&ids[1]], 1));
}

#[test]
fn revert_of_a_commit_elsewhere_is_moot() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    let c = branch_ahead(&t, "f", 1).remove(0);
    commits(&t, "main", 1);
    assert_eq!(ask(&t, ForecastKind::Revert, &c), Forecast::Moot);
}

// ---- Reset ----

#[test]
fn reset_to_heads_own_commit_changes_nothing() {
    let t = TestRepo::new();
    let main = commits(&t, "base", 2).remove(1);
    assert_eq!(ask(&t, ForecastKind::Reset, &main), Forecast::Nothing);
}

#[test]
fn reset_to_a_diverged_commit_moves_the_branch() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    let c = branch_ahead(&t, "f", 1).remove(0);
    commits(&t, "main", 2);
    assert_eq!(ask(&t, ForecastKind::Reset, &c), moves(&c, 2, 1));
}

// ---- States in which nothing is forecast ----

#[test]
fn a_branch_with_no_commit_forecasts_nothing() {
    let t = TestRepo::new();
    let main = commits(&t, "base", 1).remove(0);
    t.git(&["checkout", "-q", "--orphan", "new"]);
    for kind in KINDS {
        let rev = match kind {
            ForecastKind::Merge | ForecastKind::Rebase => "refs/heads/main",
            _ => main.as_str(),
        };
        assert_eq!(ask(&t, kind, rev), Forecast::Unknown, "{kind:?}");
    }
}

#[test]
fn a_merge_stopped_on_a_conflict_forecasts_nothing() {
    let t = TestRepo::new();
    t.write("a.txt", b"base\n");
    t.commit("base");
    t.git(&["checkout", "-q", "-b", "f"]);
    t.write("a.txt", b"theirs\n");
    let f = t.commit("theirs");
    t.git(&["checkout", "-q", "main"]);
    t.write("a.txt", b"ours\n");
    t.commit("ours");
    assert!(!t.try_git(&["merge", "--no-edit", "f"]));
    for kind in KINDS {
        let rev = match kind {
            ForecastKind::Merge | ForecastKind::Rebase => "refs/heads/f",
            _ => f.as_str(),
        };
        assert_eq!(ask(&t, kind, rev), Forecast::Unknown, "{kind:?}");
    }
}

/// Runs `git args` in `dir` with `t`'s isolated configuration; panics on failure.
fn git_in(t: &TestRepo, dir: &Path, args: &[&str]) {
    let mut command = Command::new("git");
    command.args(args).current_dir(dir);
    for (key, value) in t.isolation_env() {
        command.env(key, value);
    }
    let out = command.output().expect("run git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_merge_across_the_edge_of_a_shallow_clone_is_unknown() {
    let source = TestRepo::new();
    commits(&source, "base", 3);
    branch_ahead(&source, "f", 3);
    commits(&source, "main", 3);
    let dir = tempfile::tempdir().unwrap();
    let clone = dir.path().canonicalize().unwrap().join("clone");
    let url = format!("file://{}", source.path().display());
    git_in(
        &source,
        source.path(),
        &[
            "clone",
            "-q",
            "--depth",
            "1",
            "--branch",
            "main",
            &url,
            clone.to_str().unwrap(),
        ],
    );
    git_in(
        &source,
        &clone,
        &["fetch", "-q", "--depth", "1", "origin", "f:refs/heads/f"],
    );
    let repo = memegit_core::Repo::open(&clone).unwrap();
    assert_eq!(
        forecast(&repo, ForecastKind::Merge, "refs/heads/f").unwrap(),
        Forecast::Unknown
    );
}

#[test]
fn merge_of_a_descendant_from_a_detached_head_moves() {
    let t = TestRepo::new();
    let (a, f) = fast_forward_case(&t);
    t.git(&["checkout", "-q", "--detach", &a]);
    assert_eq!(ask(&t, ForecastKind::Merge, &f), moves(&f, 0, 2));
}

#[test]
fn a_rev_that_is_a_tree_or_names_nothing_is_an_error() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
    let missing = "0".repeat(40);
    for kind in KINDS {
        for rev in [tree.as_str(), missing.as_str(), "refs/heads/nope", ""] {
            assert!(
                forecast(&t.repo(), kind, rev).is_err(),
                "{kind:?} of {rev:?}"
            );
        }
    }
}

// ---- The walk's limit ----

/// A repository whose `main` is a line of `n` empty commits, one second apart; returns
/// their ids, oldest first.
fn line_of(t: &TestRepo, n: usize) -> Vec<String> {
    let mut stream = String::new();
    for i in 1..=n {
        stream.push_str(&format!(
            "commit refs/heads/main\nmark :{i}\ncommitter T <t@example.com> {} +0000\ndata 0\n",
            1_000_000_000 + i
        ));
        if i > 1 {
            stream.push_str(&format!("from :{}\n", i - 1));
        }
        stream.push('\n');
    }
    t.git_with_stdin(&["fast-import", "--quiet"], stream.as_bytes());
    let ids: Vec<String> = t
        .git(&["rev-list", "--reverse", "main"])
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(ids.len(), n);
    ids
}

#[test]
fn a_target_farther_than_the_walks_limit_is_unknown_and_a_nearer_one_answers() {
    let t = TestRepo::new();
    let ids = line_of(&t, WALK_LIMIT + 50);
    let root = &ids[0];
    let near = &ids[ids.len() - 101];
    assert_eq!(ask(&t, ForecastKind::Merge, root), Forecast::Unknown);
    assert_eq!(ask(&t, ForecastKind::CherryPick, root), Forecast::Unknown);
    assert_eq!(ask(&t, ForecastKind::Merge, near), Forecast::Nothing);
    assert_eq!(ask(&t, ForecastKind::CherryPick, near), Forecast::Moot);
}

// ---- Truth: what Git then does is in the class forecast ----

/// The parents of HEAD's commit, in order.
fn head_parents(t: &TestRepo) -> Vec<String> {
    t.git(&["rev-list", "--parents", "-n", "1", "HEAD"])
        .split_whitespace()
        .skip(1)
        .map(str::to_string)
        .collect()
}

/// Runs the app's own command for `kind` on `rev` and checks that what Git did is in the
/// class of `forecast`.
fn check_truth(t: &TestRepo, kind: ForecastKind, rev: &str, forecast: &Forecast) {
    let before = head(t);
    let args: Vec<&str> = match kind {
        ForecastKind::Merge => vec!["merge", "--no-edit", "--end-of-options", rev],
        ForecastKind::Rebase => vec!["rebase", "--end-of-options", rev],
        ForecastKind::CherryPick => vec!["cherry-pick", "--end-of-options", rev],
        ForecastKind::Revert => vec!["revert", "--no-edit", "--end-of-options", rev],
        ForecastKind::Reset => unreachable!("no truth test runs a reset"),
    };
    let succeeded = t.try_git(&args);
    let after = head(t);
    match forecast {
        Forecast::Nothing => {
            assert!(succeeded, "{kind:?}");
            assert_eq!(after, before, "{kind:?}: HEAD's commit unchanged");
        }
        Forecast::Moot => assert_eq!(after, before, "{kind:?}: HEAD's commit unchanged"),
        Forecast::Moves { to, .. } => {
            assert!(succeeded, "{kind:?}");
            assert_eq!(&after, to, "{kind:?}: HEAD's commit is `to`");
        }
        Forecast::Adds { parents, .. } => {
            assert!(succeeded, "{kind:?}");
            assert_ne!(after, before, "{kind:?}: a new commit");
            assert_eq!(&head_parents(t), parents, "{kind:?}: its parents");
        }
        Forecast::Copies { onto, commits } => {
            assert!(succeeded, "{kind:?}");
            assert!(
                t.try_git(&["merge-base", "--is-ancestor", onto, "HEAD"]),
                "{kind:?}: the branch sits on `onto`"
            );
            let new: u32 = t
                .git(&["rev-list", "--count", &format!("{onto}..HEAD")])
                .parse()
                .unwrap();
            assert!(
                new <= *commits,
                "{kind:?}: {new} new commits, at most {commits}"
            );
        }
        Forecast::Unknown => panic!("{kind:?}: a truth test needs an answer"),
    }
}

/// Asks the forecast, checks it is `expected` in class, and runs Git to check it.
fn truth(t: &TestRepo, kind: ForecastKind, rev: &str, expected: fn(&Forecast) -> bool) {
    let f = ask(t, kind, rev);
    assert!(expected(&f), "{kind:?} of {rev}: {f:?}");
    check_truth(t, kind, rev, &f);
}

#[test]
fn truth_merge_moves() {
    let t = TestRepo::new();
    fast_forward_case(&t);
    truth(&t, ForecastKind::Merge, "refs/heads/f", |f| {
        matches!(f, Forecast::Moves { .. })
    });
}

#[test]
fn truth_merge_adds_with_fast_forward_off() {
    let t = TestRepo::new();
    fast_forward_case(&t);
    t.git(&["config", "merge.ff", "false"]);
    truth(&t, ForecastKind::Merge, "refs/heads/f", |f| {
        matches!(f, Forecast::Adds { .. })
    });
}

#[test]
fn truth_merge_of_an_annotated_tag_in_its_own_place_moves() {
    let t = TestRepo::new();
    let (_, f) = fast_forward_case(&t);
    t.git(&["tag", "-a", "v1", "-m", "annotated", &f]);
    truth(&t, ForecastKind::Merge, "refs/tags/v1", |f| {
        matches!(f, Forecast::Moves { .. })
    });
    assert_eq!(head(&t), f, "HEAD's commit is the tag's commit");
}

#[test]
fn truth_merge_of_a_renamed_annotated_tag_makes_a_merge_commit() {
    let t = TestRepo::new();
    let (a, f) = renamed_tag_case(&t);
    assert!(t.try_git(&["merge", "--no-edit", "--end-of-options", "renamed"]));
    assert_eq!(head_parents(&t), vec![a, f], "a commit with two parents");
}

#[test]
fn truth_merge_nothing() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    t.git(&["branch", "f"]);
    commits(&t, "main", 2);
    truth(&t, ForecastKind::Merge, "refs/heads/f", |f| {
        *f == Forecast::Nothing
    });
}

#[test]
fn truth_rebase_nothing_onto_a_linear_ancestor() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    t.git(&["branch", "f"]);
    commits(&t, "main", 2);
    truth(&t, ForecastKind::Rebase, "refs/heads/f", |f| {
        *f == Forecast::Nothing
    });
}

#[test]
fn truth_rebase_copies_onto_a_diverged_branch() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    branch_ahead(&t, "f", 1);
    commits(&t, "main", 2);
    truth(&t, ForecastKind::Rebase, "refs/heads/f", |f| {
        matches!(f, Forecast::Copies { .. })
    });
}

#[test]
fn truth_rebase_moves_onto_a_descendant() {
    let t = TestRepo::new();
    fast_forward_case(&t);
    truth(&t, ForecastKind::Rebase, "refs/heads/f", |f| {
        matches!(f, Forecast::Moves { .. })
    });
}

#[test]
fn truth_cherry_pick_moot() {
    let t = TestRepo::new();
    let c = commits(&t, "base", 2).remove(0);
    truth(&t, ForecastKind::CherryPick, &c, |f| *f == Forecast::Moot);
}

#[test]
fn truth_revert_moot() {
    let t = TestRepo::new();
    commits(&t, "base", 1);
    let c = branch_ahead(&t, "f", 1).remove(0);
    commits(&t, "main", 1);
    truth(&t, ForecastKind::Revert, &c, |f| *f == Forecast::Moot);
}

// ---- Unrelated histories ----

/// `main` with 3 commits and `orphan`, a branch sharing no commit with it, with 2.
/// Returns `main`'s commit and `orphan`'s.
fn unrelated_case(t: &TestRepo) -> (String, String) {
    let main = commits(t, "base", 3).remove(2);
    t.git(&["checkout", "-q", "--orphan", "orphan"]);
    t.git(&["rm", "-q", "-r", "--cached", "."]);
    for f in ["base0.txt", "base1.txt", "base2.txt"] {
        std::fs::remove_file(t.path().join(f)).unwrap();
    }
    let orphan = commits(t, "orphan", 2).remove(1);
    t.git(&["checkout", "-q", "main"]);
    (main, orphan)
}

#[test]
fn histories_that_share_no_commit_answer_merge_unknown_and_the_rest_by_their_rules() {
    let t = TestRepo::new();
    let (_, orphan) = unrelated_case(&t);
    assert_eq!(
        ask(&t, ForecastKind::Merge, "refs/heads/orphan"),
        Forecast::Unknown
    );
    assert_eq!(
        ask(&t, ForecastKind::Rebase, "refs/heads/orphan"),
        copies(&orphan, 3)
    );
    assert_eq!(ask(&t, ForecastKind::Reset, &orphan), moves(&orphan, 3, 2));
}

#[test]
fn truth_merge_of_an_unrelated_history_changes_nothing() {
    let t = TestRepo::new();
    unrelated_case(&t);
    let before = head(&t);
    t.try_git(&[
        "merge",
        "--no-edit",
        "--end-of-options",
        "refs/heads/orphan",
    ]);
    assert_eq!(head(&t), before, "Git refuses unrelated histories");
}

//! Times `read::diff::commit_file` on the commit tagged `fixture/diff-2000` in
//! `target/fixtures/history`, which changes `data/big.txt` by 2,000 lines (1,500 added,
//! 500 removed). With `--gate` it fails unless the median run takes under 80 ms.
//!
//! Report-only lines follow, with no gate of their own:
//!
//! - `unstaged worktree diff of one file`: `worktree_file(.., Unstaged)` of the first
//!   tracked file in `target/fixtures/tree` (50,000 files), read only: the index parse,
//!   the attribute stack and filter pipeline, and the hash for the stamp;
//! - `commit details + added file diff`, twice: `details` of a commit, then `commit_file`
//!   of one added file, in a repository the bench builds in a temporary folder. With 500
//!   added and 500 deleted files the pairs exceed `MAX_RENAME_PAIRS`, so it times the tree
//!   diff and the exact-rename pass; with 100 and 100 (10,000 pairs, the limit) it times
//!   the similarity search too.
//!
//! Repositories are opened with `Repo::open_isolated`, and every Git the bench starts has
//! its own `HOME` and `XDG_CONFIG_HOME`: the developer's configuration changes nothing.
//!
//! `cargo bench -p memegit-core --bench diff -- --gate`

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::read::commits;
use memegit_core::read::diff::{self, DiffBody, WorktreeSide};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/fixtures/history");
const TAG: &str = "fixture/diff-2000";
const PATH: &str = "data/big.txt";
const RUNS: usize = 20;
const GATE: Duration = Duration::from_millis(80);
const TREE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/fixtures/tree");

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let repo = Repo::open_isolated(Path::new(FIXTURE))
        .unwrap_or_else(|e| panic!("open {FIXTURE} (run `npm run fixtures`): {e}"));
    let oid = repo
        .gix_for_read()
        .expect("open a handle")
        .find_reference(format!("refs/tags/{TAG}").as_str())
        .and_then(|mut tag| tag.peel_to_commit())
        .unwrap_or_else(|e| panic!("resolve {TAG}: {e}"))
        .id
        .to_string();

    let mut times = Vec::with_capacity(RUNS);
    let mut changed = 0;
    for _ in 0..RUNS {
        let started = Instant::now();
        let d = diff::commit_file(&repo, &oid, PATH).expect("diff the fixture commit");
        times.push(started.elapsed());
        let DiffBody::Text(hunks) = &d.body else {
            panic!("expected a text diff, got {:?}", d.body);
        };
        changed = hunks
            .iter()
            .flat_map(|h| &h.lines)
            .filter(|l| l.kind != diff::LineKind::Context)
            .count();
    }
    let first = times[0];
    times.sort();
    let median = times[RUNS / 2];
    let (min, max) = (times[0], times[RUNS - 1]);
    println!(
        "diff commit_file {TAG} {PATH}: {changed} changed lines; first {first:.2?}, \
         min {min:.2?}, median {median:.2?}, max {max:.2?} over {RUNS} runs (gate: median < {GATE:?})"
    );
    assert_eq!(changed, 2_000, "the fixture commit changes 2,000 lines");

    unstaged_worktree_diff();
    details_and_added_file(500, "tree diff and exact-rename pass");
    details_and_added_file(100, "with the similarity search");

    if gate && median >= GATE {
        eprintln!("GATE FAILED: median {median:.2?} >= {GATE:?}");
        std::process::exit(1);
    }
}

/// Report only: the unstaged diff of one clean tracked file on the 50,000-file fixture.
fn unstaged_worktree_diff() {
    let tree = Path::new(TREE);
    let repo = Repo::open_isolated(tree)
        .unwrap_or_else(|e| panic!("open {TREE} (run `npm run fixtures`): {e}"));
    let index = repo
        .gix_for_read()
        .expect("open a handle")
        .open_index()
        .expect("read the index");
    let first = index.entries().first().expect("a tracked file");
    let path = String::from_utf8(first.path(&index).to_vec()).expect("a UTF-8 path");
    let times = (0..RUNS)
        .map(|_| {
            let started = Instant::now();
            diff::worktree_file(&repo, &path, WorktreeSide::Unstaged)
                .expect("diff the working-tree file");
            started.elapsed()
        })
        .collect();
    report(
        &format!("unstaged worktree diff of one file ({path:?}, 50k fixture)"),
        times,
    );
}

/// Report only: `details` of a commit with `churn` added and `churn` deleted files, then
/// the diff of one added file, as a click on it in the commit panel reads them; `what`:
/// what the line times.
fn details_and_added_file(churn: usize, what: &str) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let work = dir.path().join("repo");
    std::fs::create_dir(&work).expect("make the repository folder");
    let run = |args: &[&str]| {
        let status = git(&work)
            .env("HOME", dir.path())
            .env("XDG_CONFIG_HOME", dir.path().join("no-config"))
            .args(args)
            .status()
            .expect("run git");
        assert!(status.success(), "git {args:?}");
    };
    run(&["init", "-q", "-b", "main"]);
    let write = |name: String, side: &str, i: usize| {
        let file = work.join(name);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("make a folder");
        let text: String = (0..40)
            .map(|line| format!("{side} file {i} line {line}\n"))
            .collect();
        std::fs::write(file, text).expect("write a file");
    };
    for i in 0..churn {
        write(format!("old/d{}/f{i}.txt", i % 10), "old", i);
    }
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "before"]);
    std::fs::remove_dir_all(work.join("old")).expect("delete the old files");
    for i in 0..churn {
        write(format!("new/d{}/g{i}.txt", i % 10), "new", i);
    }
    run(&["add", "-A"]);
    run(&["commit", "-q", "-m", "churn"]);

    let repo = Repo::open_isolated(&work).expect("open the built repository");
    let oid = commits::head_oid(&repo)
        .expect("read HEAD")
        .expect("a commit");
    let added = "new/d0/g0.txt";
    let mut both = Vec::with_capacity(RUNS);
    let mut file_only = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let d = commits::details(&repo, &oid).expect("read the commit");
        let listed = started.elapsed();
        assert_eq!(d.files.len(), 2 * churn, "the commit's file list");
        let f = diff::commit_file(&repo, &oid, added).expect("diff the added file");
        both.push(started.elapsed());
        file_only.push(started.elapsed() - listed);
        assert_eq!(f.kind, commits::ChangeKind::Added);
    }
    report(
        &format!("commit details + added file diff ({churn} added, {churn} deleted: {what})"),
        both,
    );
    report("  of which the added file diff", file_only);
}

/// Git with no configuration but the repository's own, and a fixed identity.
fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_NAME", "Bench")
        .env("GIT_AUTHOR_EMAIL", "bench@example.invalid")
        .env("GIT_COMMITTER_NAME", "Bench")
        .env("GIT_COMMITTER_EMAIL", "bench@example.invalid");
    cmd
}

/// Prints the median, min and max of `times` (report only, no gate).
fn report(name: &str, mut times: Vec<Duration>) {
    times.sort();
    let n = times.len();
    println!(
        "{name}: median {:.2?}, min {:.2?}, max {:.2?} over {n} runs (report only)",
        times[n / 2],
        times[0],
        times[n - 1],
    );
}

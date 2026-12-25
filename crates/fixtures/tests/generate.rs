//! Runs the real `memegit-fixtures` binary at small sizes and checks the
//! repositories it writes with `git`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A scratch directory removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path =
            std::env::temp_dir().join(format!("memegit-fixtures-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixtures(args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_memegit-fixtures"))
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "memegit-fixtures {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

// The one list of a clean Git environment, the one the tool itself (`src/main.rs`) and
// the core's tests use.
#[path = "../../core/tests/common/clean_git_env.rs"]
mod clean_git_env;

/// `git -C dir args…` with an environment built from nothing: the one list with `HOME` at
/// `dir` and no global configuration, so nothing of the person's (a `GIT_DIR`, their
/// configuration, `GIT_TRACE`) changes what a check reads.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .env_clear()
        .envs(clean_git_env::clean_git_env(dir, Path::new("/dev/null")))
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn count_lines(text: String) -> usize {
    text.lines().count()
}

/// The most branch tips that existed at once. Walking commits in date
/// order, a commit opens a tip and closes the tips of its parents.
fn max_live_branches(dir: &Path) -> usize {
    let log = git(
        dir,
        &[
            "log",
            "--all",
            "--reverse",
            "--date-order",
            "--format=%H %P",
        ],
    );
    let mut tips = std::collections::HashSet::new();
    let mut most = 0;
    for line in log.lines() {
        let mut hashes = line.split(' ');
        let commit = hashes.next().unwrap();
        for parent in hashes {
            tips.remove(parent);
        }
        tips.insert(commit);
        most = most.max(tips.len());
    }
    most
}

#[test]
fn history_matches_requested_shape() {
    let tmp = TempDir::new();
    let dir = tmp.join("history");
    let dir_arg = dir.to_str().unwrap();
    fixtures(&["history", dir_arg, "--commits", "2000", "--refs", "100"]);

    assert_eq!(git(&dir, &["rev-list", "--all", "--count"]), "2000");
    let merges: f64 = git(&dir, &["rev-list", "--all", "--merges", "--count"])
        .parse()
        .unwrap();
    assert!(
        (merges / 2000.0 - 0.2).abs() < 0.03,
        "merge ratio {}",
        merges / 2000.0
    );
    assert_eq!(count_lines(git(&dir, &["for-each-ref"])), 100);
    assert_eq!(git(&dir, &["status", "--porcelain"]), "");
}

#[test]
fn history_is_deterministic_for_a_seed() {
    let tmp = TempDir::new();
    let first = tmp.join("first");
    let second = tmp.join("second");
    for dir in [&first, &second] {
        let dir_arg = dir.to_str().unwrap();
        fixtures(&["history", dir_arg, "--commits", "500", "--refs", "60"]);
    }

    assert_eq!(
        git(&first, &["rev-parse", "HEAD"]),
        git(&second, &["rev-parse", "HEAD"])
    );
    assert_eq!(
        git(&first, &["for-each-ref"]),
        git(&second, &["for-each-ref"])
    );
}

#[test]
fn history_has_a_tagged_2000_line_text_diff() {
    let tmp = TempDir::new();
    let dir = tmp.join("history");
    let dir_arg = dir.to_str().unwrap();
    fixtures(&["history", dir_arg, "--commits", "100", "--refs", "40"]);

    let parents = git(
        &dir,
        &["rev-list", "--parents", "-n", "1", "fixture/diff-2000"],
    );
    assert_eq!(parents.split(' ').count(), 2, "not a single-parent commit");

    let numstat = git(
        &dir,
        &["show", "--numstat", "--format=", "fixture/diff-2000"],
    );
    let lines: Vec<&str> = numstat.lines().collect();
    assert_eq!(lines.len(), 1, "expected one changed file: {numstat}");
    let fields: Vec<&str> = lines[0].split('\t').collect();
    // Binary files report "-"; parsing proves the file is text.
    let added: u64 = fields[0].parse().unwrap();
    let deleted: u64 = fields[1].parse().unwrap();
    assert!(added + deleted >= 2000, "{added} added + {deleted} deleted");
    // A modification: the diff view needs an old and a new side.
    assert!(added > 0 && deleted > 0, "{added} added, {deleted} deleted");
    assert_eq!(count_lines(git(&dir, &["for-each-ref"])), 40);

    let tagged = git(&dir, &["rev-parse", "fixture/diff-2000^{commit}"]);
    let log = git(&dir, &["log", "--all", "--numstat", "--format=commit %H"]);
    let mut commit = "";
    let mut big_diffs = Vec::new();
    for line in log.lines() {
        if let Some(hash) = line.strip_prefix("commit ") {
            commit = hash;
        } else if let [added, deleted, path] = line.split('\t').collect::<Vec<_>>()[..] {
            let changed: u64 = added.parse::<u64>().unwrap() + deleted.parse::<u64>().unwrap();
            if changed >= 2000 {
                big_diffs.push((commit.to_string(), path.to_string()));
            }
        }
    }
    assert_eq!(big_diffs, [(tagged, "data/big.txt".to_string())]);
}

#[test]
fn history_keeps_live_branches_within_max_live() {
    let tmp = TempDir::new();
    let dir = tmp.join("history");
    let dir_arg = dir.to_str().unwrap();
    fixtures(&[
        "history",
        dir_arg,
        "--commits",
        "2000",
        "--max-live",
        "10",
        "--refs",
        "100",
    ]);

    let most = max_live_branches(&dir);
    assert!(
        (8..=10).contains(&most),
        "at most {most} branches alive at once"
    );
}

#[test]
fn history_is_one_pack_without_commit_graph() {
    let tmp = TempDir::new();
    let dir = tmp.join("history");
    let dir_arg = dir.to_str().unwrap();
    fixtures(&["history", dir_arg, "--commits", "500", "--refs", "60"]);

    let packs = std::fs::read_dir(dir.join(".git/objects/pack"))
        .unwrap()
        .filter(|entry| entry.as_ref().unwrap().path().extension() == Some("pack".as_ref()))
        .count();
    assert_eq!(packs, 1);
    let counts = git(&dir, &["count-objects", "-v"]);
    assert!(counts.lines().any(|line| line == "count: 0"), "{counts}");
    assert!(counts.lines().any(|line| line == "garbage: 0"), "{counts}");
    assert!(!dir.join(".git/objects/info/commit-graph").exists());
    assert!(!dir.join(".git/objects/info/commit-graphs").exists());
}

#[test]
fn tree_has_requested_files_and_modifications() {
    let tmp = TempDir::new();
    let dir = tmp.join("tree");
    let dir_arg = dir.to_str().unwrap();
    fixtures(&[
        "tree",
        dir_arg,
        "--files",
        "3000",
        "--depth",
        "6",
        "--modified",
        "40",
    ]);

    assert_eq!(count_lines(git(&dir, &["ls-files"])), 3000);
    assert_eq!(count_lines(git(&dir, &["status", "--porcelain"])), 40);
    let deepest = git(&dir, &["ls-files"])
        .lines()
        .map(|path| path.matches('/').count())
        .max()
        .unwrap();
    assert_eq!(deepest, 6);
}

#[test]
fn existing_fixture_is_kept() {
    let tmp = TempDir::new();
    let dir = tmp.join("tree");
    let dir_arg = dir.to_str().unwrap();
    let args = ["tree", dir_arg, "--files", "200", "--modified", "5"];
    fixtures(&args);
    let marker = dir.join("marker-untracked");
    std::fs::write(&marker, "kept").unwrap();

    let second = fixtures(&args);

    assert!(marker.exists(), "existing fixture was regenerated");
    assert!(String::from_utf8_lossy(&second.stderr).contains("skipping"));
}

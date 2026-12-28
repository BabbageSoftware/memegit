//! The references read (`read::refs::list`), on two repositories, each a median of 15
//! reads after 2 warm-ups, every read printed:
//!
//! - the 100,000-commit fixture (`target/fixtures/history`), only read;
//! - a repository made for the bench in a temporary folder: a line of [`COMMITS`] commits
//!   and [`BRANCHES`] branches, each with an upstream on `origin` a few commits ahead of
//!   it or behind it, so every branch's ahead and behind counts are walked.
//!
//! Git runs with no configuration but the repository's own (`GIT_CONFIG_GLOBAL=/dev/null`,
//! `GIT_CONFIG_NOSYSTEM=1`) and a `HOME` of its own; the reads open each repository with
//! `Repo::open_isolated`. The `origin` address is a folder that does not exist: nothing
//! is fetched.
//!
//! No threshold is decided for it yet: `--gate` is accepted and it exits 0.
//!
//! `cargo bench -p perseus-core --bench refs`

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use perseus_core::Repo;
use perseus_core::read::refs::{self, Refs};

/// Commits in the made repository's line.
const COMMITS: usize = 2_000;
/// Branches in the made repository, every one with an upstream.
const BRANCHES: usize = 1_000;
const WARMUP: usize = 2;
const RUNS: usize = 15;

fn main() {
    // Accepted so `cargo bench -- --gate` runs this bench too; no threshold is decided.
    let _gate = std::env::args().any(|a| a == "--gate");

    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history");
    let repo = Repo::open_isolated(&fixture)
        .expect("open target/fixtures/history (run `npm run fixtures`)");
    measure("refs read (history fixture)", &repo);

    let root = tempfile::tempdir().expect("make a temporary folder");
    let dir = root.path().canonicalize().expect("canonicalize it");
    let made = make_branches(&dir);
    let repo = Repo::open_isolated(&made).expect("open the made repository");
    measure(
        &format!("refs read ({BRANCHES} branches with upstreams, {COMMITS} commits)"),
        &repo,
    );
}

/// Makes the repository of many branches in `dir/repo` and returns its path. Commits come
/// from one `git fast-import`, references from one `git update-ref --stdin`, and the
/// upstream settings are written to `.git/config` at once.
fn make_branches(dir: &Path) -> std::path::PathBuf {
    let home = dir.join("home");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&home).expect("make the bench HOME");
    std::fs::create_dir_all(&repo).expect("make the repository folder");
    let git = |args: &[&str], input: Option<&[u8]>| -> String {
        let mut child = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run git");
        let mut stdin = child.stdin.take().expect("stdin");
        if let Some(input) = input {
            stdin.write_all(input).expect("write to git");
        }
        drop(stdin);
        let out = child.wait_with_output().expect("run git");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    git(&["init", "-q", "-b", "main"], None);

    let mut stream = String::new();
    for i in 1..=COMMITS {
        let message = format!("commit {i}\n");
        stream.push_str(&format!(
            "commit refs/heads/main\nmark :{i}\ncommitter Bench <bench@example.com> {} +0000\ndata {}\n{message}",
            1_700_000_000 + i,
            message.len(),
        ));
        if i > 1 {
            stream.push_str(&format!("from :{}\n", i - 1));
        }
        stream.push_str(&format!(
            "M 644 inline f.txt\ndata {}\n{i}\n\n",
            i.to_string().len() + 1
        ));
    }
    git(&["fast-import", "--quiet"], Some(stream.as_bytes()));
    let line: Vec<String> = git(&["rev-list", "--reverse", "main"], None)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(line.len(), COMMITS, "the line has every commit");

    // Branch `i` sits on a commit of its own; its upstream is up to 20 commits ahead of
    // it (even `i`) or behind it (odd `i`).
    let mut updates = String::new();
    let mut config = String::from(
        "[remote \"origin\"]\n\turl = ../origin-not-there.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n",
    );
    for i in 0..BRANCHES {
        let name = format!("branch-{i:04}");
        let at = 25 + (i * 7) % (COMMITS - 50);
        let step = 1 + i % 20;
        let upstream = if i % 2 == 0 { at + step } else { at - step };
        updates.push_str(&format!("create refs/heads/{name} {}\n", line[at]));
        updates.push_str(&format!(
            "create refs/remotes/origin/{name} {}\n",
            line[upstream]
        ));
        config.push_str(&format!(
            "[branch \"{name}\"]\n\tremote = origin\n\tmerge = refs/heads/{name}\n"
        ));
    }
    git(&["update-ref", "--stdin"], Some(updates.as_bytes()));
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(repo.join(".git/config"))
        .expect("open the repository's config");
    file.write_all(config.as_bytes())
        .expect("write the upstreams");
    repo
}

/// Times `RUNS` reads of `repo`'s references after `WARMUP` untimed ones, prints every
/// read and the median.
fn measure(name: &str, repo: &Repo) {
    let mut last: Option<Refs> = None;
    for _ in 0..WARMUP {
        last = Some(refs::list(repo).expect(name));
    }
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            last = Some(refs::list(repo).expect(name));
            start.elapsed()
        })
        .collect();
    let refs = last.expect("read");
    let runs: Vec<String> = times
        .iter()
        .map(|t| format!("{:.2}", t.as_secs_f64() * 1e3))
        .collect();
    times.sort();
    let with_upstream = refs.locals.iter().filter(|b| b.upstream.is_some()).count();
    println!(
        "{name}: median {:.2} ms, min {:.2} ms, max {:.2} ms ({} local branches, {with_upstream} with an upstream, {} remote branches, {} tags)",
        times[RUNS / 2].as_secs_f64() * 1e3,
        times[0].as_secs_f64() * 1e3,
        times[RUNS - 1].as_secs_f64() * 1e3,
        refs.locals.len(),
        refs.remotes.len(),
        refs.tags.len(),
    );
    println!("  runs (ms): {}", runs.join(" "));
}

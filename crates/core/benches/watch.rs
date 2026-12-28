//! A burst of 10,000 file events through the watcher's reporting loop
//! (`watch::feed`, the hook the watcher's counting tests use: the reporting thread with no
//! file system stream), on a repository made for the bench in a temporary folder. Three
//! bursts, each a median of 7 runs after 1 warm-up, every run printed, each run on a new
//! reporting thread (so the ignore answers it remembers start empty):
//!
//! - `ignored folder`: every event in `node_modules/pkg<n>/lib/` (an ignored folder);
//! - `ignored files`: every event an ignored `*.log` file in one of 100 folders that are
//!   not ignored, so each is matched against the ignore rules;
//! - `working tree`: every event a file that is not ignored.
//!
//! Each burst is followed by one event in `.git/refs/heads/`, so the burst always ends in
//! a callback, which reads the count of ignore matches the thread made
//! (`watch::excluded_calls`). A run's time is from the first event sent to that callback,
//! less the quiet time the watcher waits for before it reports (`watch::QUIET`): the loop's
//! own work.
//!
//! Git runs with no configuration but the repository's own (`GIT_CONFIG_GLOBAL=/dev/null`,
//! `GIT_CONFIG_NOSYSTEM=1`) and a `HOME` of its own; the repository is opened with
//! `Repo::open_isolated`.
//!
//! No threshold is decided for it yet: `--gate` is accepted and it exits 0.
//!
//! `cargo bench -p perseus-core --bench watch`

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use perseus_core::Repo;
use perseus_core::watch::{self, ChangeScope};

/// Events in one burst.
const EVENTS: usize = 10_000;
const WARMUP: usize = 1;
const RUNS: usize = 7;

fn main() {
    // Accepted so `cargo bench -- --gate` runs this bench too; no threshold is decided.
    let _gate = std::env::args().any(|a| a == "--gate");

    let root = tempfile::tempdir().expect("make a temporary folder");
    let dir = root.path().canonicalize().expect("canonicalize it");
    let workdir = make_repo(&dir);
    let repo = Repo::open_isolated(&workdir).expect("open the made repository");

    measure("watcher burst: ignored folder", &repo, |i| {
        workdir.join(format!("node_modules/pkg{}/lib/index{i}.js", i % 50))
    });
    measure("watcher burst: ignored files", &repo, |i| {
        workdir.join(format!("src/d{}/out{i}.log", i % 100))
    });
    measure("watcher burst: working tree", &repo, |i| {
        workdir.join(format!("src/d{}/f{i}.txt", i % 100))
    });
}

/// A repository in `dir/repo` that ignores `node_modules/` and `*.log`, with a few tracked
/// files committed (so the index the loop may read is not empty). Returns its path.
fn make_repo(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    let repo = dir.join("repo");
    std::fs::create_dir_all(&home).expect("make the bench HOME");
    std::fs::create_dir_all(repo.join("src")).expect("make the repository folder");
    let git = |args: &[&str]| {
        let ok = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("HOME", &home)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .expect("run git")
            .status
            .success();
        assert!(ok, "git {args:?} failed");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join(".gitignore"), "node_modules/\n*.log\n").expect("write .gitignore");
    for i in 0..100 {
        std::fs::write(repo.join(format!("src/tracked{i}.txt")), format!("{i}\n"))
            .expect("write a file");
    }
    git(&["add", "-A"]);
    git(&[
        "-c",
        "user.name=Bench",
        "-c",
        "user.email=bench@example.com",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-q",
        "-m",
        "files",
    ]);
    repo
}

/// Runs the burst `path(0..EVENTS)` `RUNS` times after `WARMUP` untimed runs, prints every
/// run and the median, and the scopes and ignore matches of the last.
fn measure(name: &str, repo: &Repo, path: impl Fn(usize) -> PathBuf) {
    let paths: Vec<PathBuf> = (0..EVENTS).map(&path).collect();
    let sentinel = repo.git_dir().join("refs/heads/bench-sentinel");
    let mut last = None;
    let mut times: Vec<Duration> = Vec::new();
    for run in 0..WARMUP + RUNS {
        let (tx, rx) = mpsc::channel();
        let feed = watch::feed(repo, move |scopes: Vec<ChangeScope>| {
            let _ = tx.send((Instant::now(), scopes, watch::excluded_calls()));
        })
        .expect("start the reporting thread");
        let start = Instant::now();
        for p in &paths {
            feed.send(vec![p.clone()], false);
        }
        feed.send(vec![sentinel.clone()], false);
        let (at, scopes, matches) = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("the burst's callback");
        drop(feed);
        if run >= WARMUP {
            times.push(at.duration_since(start).saturating_sub(watch::QUIET));
        }
        last = Some((scopes, matches));
    }
    let (scopes, matches) = last.expect("ran");
    let runs: Vec<String> = times
        .iter()
        .map(|t| format!("{:.2}", t.as_secs_f64() * 1e3))
        .collect();
    times.sort();
    println!(
        "{name}: median {:.2} ms, min {:.2} ms, max {:.2} ms ({EVENTS} events, {matches} ignore matches, scopes {scopes:?})",
        times[RUNS / 2].as_secs_f64() * 1e3,
        times[0].as_secs_f64() * 1e3,
        times[RUNS - 1].as_secs_f64() * 1e3,
    );
    println!("  runs (ms): {}", runs.join(" "));
}

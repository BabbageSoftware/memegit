//! Status on the 50,000-file fixture (`target/fixtures/tree`, 200 files modified), read by
//! `git status --porcelain=v2 -z` and by `gix`. With `--gate` it fails unless the shipped
//! `status` takes under 150 ms (median of the timed runs). The fixture is shared and
//! read-only: the bench fails if the index file changed.
//!
//! `cargo bench -p memegit-core --bench status -- --gate`

use std::path::Path;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::platform::locate_git;
use memegit_core::read::status::{self, Status};

const GATE: Duration = Duration::from_millis(150);
const WARMUP: usize = 2;
const RUNS: usize = 15;

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/tree");
    let repo = Repo::open(&fixture).expect("open target/fixtures/tree (run `npm run fixtures`)");
    let git = locate_git().expect("git");
    let index = repo.git_dir().join("index");
    let index_before = std::fs::metadata(&index).and_then(|m| m.modified()).ok();

    let by_git = measure("git status --porcelain=v2 -z", || {
        status::status_with_git(&repo, &git)
    });
    let by_gix = measure("gix status", || status::status_with_gix(&repo));
    let shipped_git = status::GitStatus {
        git: git.clone(),
        env: memegit_core::write::EnvSource::fixed(std::env::vars().collect()),
    };
    let shipped = measure("status (shipped)", || status::status(&repo, &shipped_git));

    let index_after = std::fs::metadata(&index).and_then(|m| m.modified()).ok();
    assert_eq!(
        index_before, index_after,
        "the bench wrote the fixture's index"
    );
    println!("fixture index unchanged: {index_after:?}");
    println!(
        "fastest: {}",
        if by_git <= by_gix { "git child" } else { "gix" }
    );
    let passed = shipped < GATE;
    println!(
        "gate status: median {shipped:?} < {GATE:?}: {}",
        if passed { "pass" } else { "FAIL" }
    );
    if gate && !passed {
        std::process::exit(1);
    }
}

/// Times `RUNS` calls after `WARMUP` untimed ones, prints every run, returns the median.
fn measure(name: &str, f: impl Fn() -> memegit_core::Result<Status>) -> Duration {
    let mut last = None;
    for _ in 0..WARMUP {
        last = Some(f().expect(name));
    }
    let mut times: Vec<Duration> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            last = Some(f().expect(name));
            start.elapsed()
        })
        .collect();
    let s = last.expect("ran");
    let runs: Vec<String> = times
        .iter()
        .map(|t| format!("{:.1}", t.as_secs_f64() * 1e3))
        .collect();
    times.sort();
    let median = times[RUNS / 2];
    println!(
        "{name}: median {:.1} ms, min {:.1} ms, max {:.1} ms ({} staged, {} unstaged)",
        median.as_secs_f64() * 1e3,
        times[0].as_secs_f64() * 1e3,
        times[RUNS - 1].as_secs_f64() * 1e3,
        s.staged.len(),
        s.unstaged.len(),
    );
    println!("  runs (ms): {}", runs.join(" "));
    median
}

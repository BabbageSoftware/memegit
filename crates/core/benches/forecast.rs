//! Times `read::forecast::forecast` on the 100,000-commit fixture (`target/fixtures/history`).
//!
//! `cargo bench -p perseus-core --bench forecast -- --gate` exits non-zero unless:
//! - `forecast near`: a merge of the commit 50 first-parent steps below HEAD takes
//!   < 5 ms,
//! - `forecast far merge`: a merge of the history's root commit, farther than the walk's
//!   limit (the answer is `Unknown`), takes < 50 ms, and
//! - `forecast far cherry-pick`: a cherry-pick of the root commit (`Unknown` too) takes
//!   < 50 ms,
//!
//! each as the median of 21 calls after 2 warm-ups, every call a whole `forecast` (the
//! repository handle, the walk and the configuration read), with the operating system's
//! file cache warmed beforehand by reading the repository's files once.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use perseus_core::Repo;
use perseus_core::read::forecast::{Forecast, ForecastKind, WALK_LIMIT, forecast};
use perseus_core::write::FastForward;

const RUNS: usize = 21;
const WARMUP: usize = 2;
const NEAR_MS: f64 = 5.0;
const FAR_MS: f64 = 50.0;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history")
}

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let path = fixture();
    let repo = Repo::open(&path).unwrap_or_else(|e| {
        panic!(
            "open {}: {} (run `npm run fixtures`)",
            path.display(),
            e.message
        )
    });
    let warmed = warm_file_cache(&path.join(".git"));
    println!(
        "file cache warmed: read {:.0} MB of the fixture's .git once before sampling",
        warmed as f64 / 1_000_000.0
    );
    let near = git(&path, &["rev-parse", "--verify", "HEAD~50^{commit}"]);
    let root = git(&path, &["rev-list", "--max-parents=0", "HEAD"]);
    assert_eq!(root.lines().count(), 1, "the fixture has one root commit");
    println!("walk limit: {WALK_LIMIT} commits");

    let near_ms = measure("forecast near", || {
        let f =
            forecast(&repo, ForecastKind::Merge, &near, FastForward::Never).expect("forecast near");
        assert_eq!(f, Forecast::Nothing, "HEAD already contains HEAD~50");
    });
    let far_merge_ms = measure("forecast far merge", || {
        let f = forecast(&repo, ForecastKind::Merge, &root, FastForward::Never)
            .expect("forecast far merge");
        assert_eq!(f, Forecast::Unknown, "the root is past the walk's limit");
    });
    let far_pick_ms = measure("forecast far cherry-pick", || {
        let f = forecast(&repo, ForecastKind::CherryPick, &root, FastForward::Never)
            .expect("forecast far pick");
        assert_eq!(f, Forecast::Unknown, "the root is past the walk's limit");
    });

    let gates = [
        ("forecast near (median of calls)", near_ms, NEAR_MS),
        ("forecast far merge (median of calls)", far_merge_ms, FAR_MS),
        (
            "forecast far cherry-pick (median of calls)",
            far_pick_ms,
            FAR_MS,
        ),
    ];
    let mut failed = false;
    for (name, value, limit) in gates {
        let pass = value < limit;
        failed |= !pass;
        println!(
            "gate {name}: {value:.3} ms < {limit} ms: {}",
            if pass { "PASS" } else { "FAIL" }
        );
    }
    if gate && failed {
        std::process::exit(1);
    }
}

/// Runs `f` `WARMUP` times, then `RUNS` times timed; prints every call and returns the
/// median in milliseconds.
fn measure(name: &str, f: impl Fn()) -> f64 {
    for _ in 0..WARMUP {
        f();
    }
    let mut times: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            f();
            ms(start.elapsed())
        })
        .collect();
    let calls: Vec<String> = times.iter().map(|t| format!("{t:.2}")).collect();
    println!("{name}: calls (ms) {}", calls.join(" "));
    times.sort_by(f64::total_cmp);
    let median = times[RUNS / 2];
    println!(
        "{name}: min {:.3} ms, median {median:.3} ms, max {:.3} ms over {RUNS} calls",
        times[0],
        times[RUNS - 1]
    );
    median
}

/// Runs `git args` in `dir` and returns its trimmed output; panics on failure.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// Reads every file under `dir` once, so samples measure a warm file cache. Returns bytes.
fn warm_file_cache(dir: &Path) -> usize {
    let mut total = 0;
    for entry in std::fs::read_dir(dir).expect("read the fixture").flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => total += warm_file_cache(&path),
            Ok(t) if t.is_file() => total += std::fs::read(&path).map_or(0, |b| b.len()),
            _ => {}
        }
    }
    total
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

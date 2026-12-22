//! Commit graph speed and memory on the 100,000-commit fixture (`target/fixtures/history`).
//!
//! `cargo bench -p memegit-core --bench graph -- --gate` exits non-zero unless:
//! - the first 2,000 rows are known < 150 ms after `start`, and
//! - the layout is complete < 1,500 ms after `start`,
//!
//! each as the median of 5 samples, every sample the first store started in a fresh
//! process (as in the app), with the operating system's file cache warmed beforehand by
//! reading the repository's files once; and, on one store,
//! - `rows(50_000, 50_200)` takes < 2 ms (slowest of 10 calls), and
//! - `search("needle")` takes < 300 ms (slowest of 3 calls), and
//! - resident memory after completion, above the process's before `start`, stays
//!   < 25 MB for `start` and for `start_exact` (largest of their fresh-process samples).
//!
//! Every store is started with the fixture's size as its commit limit, so it holds the
//! whole fixture, as before the limit existed.
//!
//! It also prints every sample, each sample's resident memory before `start` and after
//! completion, the store's own memory, the number of lanes used, and how long
//! `start_exact` takes to complete (3 fresh-process samples, not gated).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::graph::{GraphLen, GraphOptions, GraphStore};

/// Commits in the fixture: every store's limit.
const FIXTURE_COMMITS: u32 = 100_000;
const SAMPLES: usize = 5;
const EXACT_SAMPLES: usize = 3;
const FIRST_ROWS: u32 = 2_000;
const FIRST_ROWS_MS: f64 = 150.0;
const COMPLETE_MS: f64 = 1_500.0;
const PAGE_MS: f64 = 2.0;
const SEARCH_MS: f64 = 300.0;
/// Resident memory a completed store may add, in bytes (1 MB = 1,000,000 bytes).
const RESIDENT_LIMIT: usize = 25_000_000;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history")
}

fn open() -> Repo {
    let path = fixture();
    Repo::open(&path).unwrap_or_else(|e| {
        panic!(
            "open {}: {} (run `npm run fixtures`)",
            path.display(),
            e.message
        )
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--sample") {
        sample(args.iter().any(|a| a == "--exact"));
        return;
    }
    let gate = args.iter().any(|a| a == "--gate");

    let warmed = warm_file_cache(&fixture().join(".git"));
    println!(
        "file cache warmed: read {:.0} MB of the fixture's .git once before sampling",
        mb(warmed)
    );

    let mut first = Vec::new();
    let mut complete = Vec::new();
    let mut resident = 0;
    let mut exact_resident = 0;
    for i in 0..SAMPLES {
        let s = run_sample(false);
        assert!(!s.needs_exact, "the fixture needs no exact order");
        assert_eq!(s.known, 100_000);
        println!(
            "sample {} (fresh process): first {FIRST_ROWS} rows {:.1} ms, complete {:.1} ms, \
             resident {:.1} MB before start, {:.1} MB after completion (+{:.1} MB), needs_exact {}",
            i + 1,
            s.first_ms,
            s.complete_ms,
            mb(s.rss_before),
            mb(s.rss_after),
            mb(s.rss_after.saturating_sub(s.rss_before)),
            s.needs_exact
        );
        first.push(s.first_ms);
        complete.push(s.complete_ms);
        resident = resident.max(s.rss_after.saturating_sub(s.rss_before));
    }
    for i in 0..EXACT_SAMPLES {
        let s = run_sample(true);
        assert!(!s.needs_exact);
        assert_eq!(s.known, 100_000);
        let added = s.rss_after.saturating_sub(s.rss_before);
        exact_resident = exact_resident.max(added);
        println!(
            "start_exact sample {} (fresh process): complete {:.1} ms, resident {:.1} MB before start, \
             {:.1} MB after completion (+{:.1} MB), needs_exact {}",
            i + 1,
            s.complete_ms,
            mb(s.rss_before),
            mb(s.rss_after),
            mb(added),
            s.needs_exact
        );
    }

    // Reads on one complete store.
    let store = GraphStore::start(&open(), GraphOptions::all(FIXTURE_COMMITS), |_| {});
    wait(&store, |len| len.complete);
    let len = store.len();
    assert_eq!(
        (len.known, len.truncated),
        (FIXTURE_COMMITS, false),
        "the whole fixture is loaded"
    );
    let page = slowest(10, || {
        assert_eq!(store.rows(50_000, 50_200).len(), 200);
    });
    let search = slowest(3, || {
        store.search("needle");
    });
    println!(
        "rows(50000, 50200): slowest of 10 calls {page:.3} ms; search(\"needle\"): slowest of 3 calls {search:.1} ms ({} matches)",
        store.search("needle").len()
    );
    let heap = store.heap_bytes();
    println!(
        "store memory: {:.1} MB held ({:.0} bytes per commit)",
        mb(heap),
        heap as f64 / f64::from(len.known)
    );
    let rows = store.rows(0, len.known);
    let lanes = rows
        .iter()
        .flat_map(|r| std::iter::once(r.lane).chain(r.edges.iter().flat_map(|e| [e.from, e.to])))
        .max()
        .map_or(0, |max| max + 1);
    let edges: usize = rows.iter().map(|r| r.edges.len()).sum();
    println!(
        "lanes used: {lanes} (edges per row: {:.1})",
        edges as f64 / f64::from(len.known)
    );

    let gates = [
        (
            "first 2,000 rows (median of samples)",
            median(&first),
            FIRST_ROWS_MS,
        ),
        (
            "complete layout (median of samples)",
            median(&complete),
            COMPLETE_MS,
        ),
        ("rows(50000, 50200) (slowest call)", page, PAGE_MS),
        ("search(\"needle\") (slowest call)", search, SEARCH_MS),
    ];
    let memory = [
        ("streaming: resident (largest sample)", resident),
        ("exact: resident (largest sample)", exact_resident),
    ];
    let mut failed = false;
    for (name, added) in memory {
        let pass = added < RESIDENT_LIMIT;
        failed |= !pass;
        println!(
            "gate {name}: +{:.1} MB < {:.0} MB: {}",
            mb(added),
            mb(RESIDENT_LIMIT),
            if pass { "PASS" } else { "FAIL" }
        );
    }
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

/// What one fresh-process sample measured.
struct Sample {
    first_ms: f64,
    complete_ms: f64,
    rss_before: usize,
    rss_after: usize,
    needs_exact: bool,
    known: u32,
}

/// Runs this benchmark again as a child that measures one store and prints one line.
fn run_sample(exact: bool) -> Sample {
    let mut command = Command::new(std::env::current_exe().expect("own path"));
    command.arg("--sample");
    if exact {
        command.arg("--exact");
    }
    let out = command.output().expect("run a sample");
    assert!(
        out.status.success(),
        "sample failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let line = String::from_utf8_lossy(&out.stdout);
    let f: Vec<&str> = line.split_whitespace().collect();
    assert_eq!(
        f.first(),
        Some(&"SAMPLE"),
        "unexpected sample output: {line}"
    );
    Sample {
        first_ms: f[1].parse().unwrap(),
        complete_ms: f[2].parse().unwrap(),
        rss_before: f[3].parse().unwrap(),
        rss_after: f[4].parse().unwrap(),
        needs_exact: f[5] == "true",
        known: f[6].parse().unwrap(),
    }
}

/// The child's side: the first store in this process, timed from `start`.
fn sample(exact: bool) {
    let repo = open();
    let rss_before = resident_bytes();
    let start = Instant::now();
    let store = if exact {
        GraphStore::start_exact(&repo, GraphOptions::all(FIXTURE_COMMITS), |_| {})
    } else {
        GraphStore::start(&repo, GraphOptions::all(FIXTURE_COMMITS), |_| {})
    };
    wait(&store, |len| len.known >= FIRST_ROWS || len.complete);
    let first = ms(start.elapsed());
    wait(&store, |len| len.complete);
    let complete = ms(start.elapsed());
    assert!(store.error().is_none(), "{:?}", store.error());
    // Settle: the walk thread frees its working state after it marks completion.
    std::thread::sleep(Duration::from_millis(200));
    let rss_after = resident_bytes();
    println!(
        "SAMPLE {first} {complete} {rss_before} {rss_after} {} {}",
        store.needs_exact(),
        store.len().known
    );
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

fn wait(store: &GraphStore, done: impl Fn(GraphLen) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(store.len()) {
        assert!(Instant::now() < deadline, "the walk did not finish");
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// The slowest of `n` calls of `f`, in milliseconds.
fn slowest(n: usize, f: impl Fn()) -> f64 {
    (0..n)
        .map(|_| {
            let start = Instant::now();
            f();
            ms(start.elapsed())
        })
        .fold(0.0, f64::max)
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / 1_000_000.0
}

/// This process's resident memory, as `ps` reports it (the measure the memory gate uses).
fn resident_bytes() -> usize {
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("run ps");
    let kib: usize = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("ps prints resident KiB");
    kib * 1024
}

//! Commit graph speed and memory on the 100,000-commit fixture (`target/fixtures/history`).
//!
//! `cargo bench -p memegit-core --bench graph -- --gate` exits non-zero unless, as the
//! median of the runs: the first 2,000 rows are known < 150 ms after `start`, the layout
//! is complete < 1,500 ms after `start`, `rows(50_000, 50_200)` takes < 2 ms (slowest of
//! its calls) and `search("needle")` takes < 300 ms (slowest of its calls).
//! Also prints every run, the store's memory and the number of lanes used.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::graph::GraphStore;

const RUNS: usize = 5;
const FIRST_ROWS: u32 = 2_000;
const FIRST_ROWS_MS: f64 = 150.0;
const COMPLETE_MS: f64 = 1_500.0;
const PAGE_MS: f64 = 2.0;
const SEARCH_MS: f64 = 300.0;

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history");
    let repo = Repo::open(&path).unwrap_or_else(|e| {
        panic!(
            "open {}: {} (run `npm run fixtures`)",
            path.display(),
            e.message
        )
    });

    let mut first = Vec::new();
    let mut complete = Vec::new();
    let mut page = Vec::new();
    let mut search = Vec::new();
    for run in 0..RUNS {
        let rss_before = resident_bytes();
        let start = Instant::now();
        let store = GraphStore::start(&repo, |_| {});
        wait(&store, |len| len.known >= FIRST_ROWS || len.complete);
        first.push(ms(start.elapsed()));
        wait(&store, |len| len.complete);
        complete.push(ms(start.elapsed()));
        let len = store.len();
        assert!(store.error().is_none(), "{:?}", store.error());

        page.push(slowest(10, || {
            let rows = store.rows(50_000, 50_200);
            assert_eq!(rows.len(), 200);
        }));
        search.push(slowest(3, || {
            store.search("needle");
        }));

        if run == 0 {
            // Settle: the walk thread frees its working state after it marks completion.
            std::thread::sleep(Duration::from_millis(200));
            let rss_after = resident_bytes();
            let rows = store.rows(0, len.known);
            let lanes = rows
                .iter()
                .flat_map(|r| {
                    std::iter::once(r.lane).chain(r.edges.iter().flat_map(|e| [e.from, e.to]))
                })
                .max()
                .map_or(0, |max| max + 1);
            let edges: usize = rows.iter().map(|r| r.edges.len()).sum();
            drop(rows);
            let heap = store.heap_bytes();
            println!("commits: {}", len.known);
            println!(
                "lanes used: {lanes} (edges per row: {:.1})",
                edges as f64 / len.known as f64
            );
            println!(
                "store memory: {:.1} MB held ({:.0} bytes per commit); resident {:.1} MB before start, {:.1} MB after completion (+{:.1} MB)",
                mb(heap),
                heap as f64 / f64::from(len.known),
                mb(rss_before),
                mb(rss_after),
                mb(rss_after.saturating_sub(rss_before)),
            );
            println!(
                "search(\"needle\") matches: {}",
                store.search("needle").len()
            );
        }
        println!(
            "run {}: first {FIRST_ROWS} rows {:.1} ms, complete {:.1} ms, rows(50000, 50200) {:.3} ms, search {:.1} ms",
            run + 1,
            first[run],
            complete[run],
            page[run],
            search[run]
        );
    }

    let gates = [
        ("first 2,000 rows", median(&first), FIRST_ROWS_MS),
        ("complete layout", median(&complete), COMPLETE_MS),
        ("rows(50000, 50200)", median(&page), PAGE_MS),
        ("search(\"needle\")", median(&search), SEARCH_MS),
    ];
    let mut failed = false;
    for (name, value, limit) in gates {
        let pass = value < limit;
        failed |= !pass;
        println!(
            "gate {name}: median {value:.3} ms < {limit} ms: {}",
            if pass { "PASS" } else { "FAIL" }
        );
    }
    if gate && failed {
        std::process::exit(1);
    }
}

fn wait(store: &GraphStore, done: impl Fn(memegit_core::graph::GraphLen) -> bool) {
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

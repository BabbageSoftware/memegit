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
//! - `run` from row 50,000 to row 52,000, and from row 52,000 to row 50,000, each takes
//!   < 20 ms (slowest of 10 calls), and
//! - resident memory after completion, above the process's before `start`, stays
//!   < 25 MB for `start` and for `start_exact` (largest of their fresh-process samples).
//!
//! Every store is started with the fixture's size as its commit limit, so it holds the
//! whole fixture, as before the limit existed.
//!
//! The narrower scopes are held to the same gates, each in fresh-process samples at the
//! same limit: `Mine` for one of the fixture's six authors ([`MINE_EMAIL`]), streaming
//! (first rows, complete, memory) and sorted (complete, memory), and `CurrentBranch`,
//! streaming (first rows, complete, memory). A `Mine` sample must end with at least
//! 2,000 rows: one with none would measure nothing.
//!
//! So are two priority branches ([`priority_branches`]: `main` and the feature branch
//! with the newest commit), in fresh-process samples at the same limit: `All` and
//! `CurrentBranch`, streaming (first rows, complete, memory).
//!
//! Two more `All` samples, held to the same gates, measure the comparison of a priority
//! branch with its upstream, which runs before the first row. The fixture has no
//! upstreams, and other benches and tests count its references, so they run on a second
//! repository made once ([`upstream_fixture`], `target/fixtures-upstreams`): it borrows
//! the fixture's objects, has all its references, and adds two branches with upstreams
//! on `origin`, which point at the fixture's own commits (no commit is added):
//! - "Upstream ahead": `bench/behind` at `main~40` with nothing of its own, its upstream
//!   at `main`'s tip, as after a fetch: its line starts at the upstream;
//! - "Upstream far": `bench/far` at `main`'s tip, its upstream at `main`'s root commit, so
//!   the comparison finds no shared commit near the tips and reads as far as it may.
//!
//! The repository's HEAD is a third branch of its own, `bench/old`, at `main~30000`
//! ([`OLD_HEAD_STEPS`]; no upstream). One more sample, "Cursor catch-up", held to the same
//! gates, is `CurrentBranch` there with `main` as the priority branch: `main`'s line is one
//! the walk does not start from, so its cursor reads `main`'s first-parent commits from the
//! tip down to HEAD's commit time before the first row is placed (about 30,000 reads, far
//! fewer than the limit).
//!
//! The second repository records the fixture's `main` it was made from, and how it was
//! made; it is made again when either differs (a regenerated fixture, a changed bench).
//!
//! It also prints every sample, each sample's resident memory before `start` and after
//! completion, the store's own memory, the number of lanes used, and how long
//! `start_exact` takes to complete (3 fresh-process samples, not gated).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::graph::{GraphLen, GraphOptions, GraphScope, GraphStore, RunTo, run};

/// Commits in the fixture: every store's limit.
const FIXTURE_COMMITS: u32 = 100_000;
const SAMPLES: usize = 5;
const EXACT_SAMPLES: usize = 3;
const FIRST_ROWS: u32 = 2_000;
const FIRST_ROWS_MS: f64 = 150.0;
const COMPLETE_MS: f64 = 1_500.0;
const PAGE_MS: f64 = 2.0;
const SEARCH_MS: f64 = 300.0;
const RUN_MS: f64 = 20.0;
/// Resident memory a completed store may add, in bytes (1 MB = 1,000,000 bytes).
const RESIDENT_LIMIT: usize = 25_000_000;
/// The fixture's author whose commits the `Mine` samples show (about a sixth of them).
const MINE_EMAIL: &str = "finley@example.com";

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history")
}

fn open(path: &Path) -> Repo {
    Repo::open(path).unwrap_or_else(|e| {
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
        let scope = if args.iter().any(|a| a == "--mine") {
            GraphScope::Mine
        } else if args.iter().any(|a| a == "--current-branch") {
            GraphScope::CurrentBranch
        } else {
            GraphScope::All
        };
        let priority = args
            .iter()
            .find_map(|a| a.strip_prefix("--priority="))
            .map(|names| names.split(',').map(String::from).collect())
            .unwrap_or_default();
        let repo = if args.iter().any(|a| a == "--upstreams") {
            upstream_fixture()
        } else {
            fixture()
        };
        sample(&repo, args.iter().any(|a| a == "--exact"), scope, priority);
        return;
    }
    let gate = args.iter().any(|a| a == "--gate");

    let upstreams = make_upstream_fixture();
    let warmed =
        warm_file_cache(&fixture().join(".git")) + warm_file_cache(&upstreams.join(".git"));
    println!(
        "file cache warmed: read {:.0} MB of the fixture's .git once before sampling",
        mb(warmed)
    );

    let mut first = Vec::new();
    let mut complete = Vec::new();
    let mut resident = 0;
    let mut exact_resident = 0;
    for i in 0..SAMPLES {
        let s = run_sample(false, GraphScope::All, &[], false);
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
        let s = run_sample(true, GraphScope::All, &[], false);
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

    let mine = scope_samples("Mine", GraphScope::Mine, false, &[], false, SAMPLES);
    let mine_exact = scope_samples(
        "Mine start_exact",
        GraphScope::Mine,
        true,
        &[],
        false,
        EXACT_SAMPLES,
    );
    let current = scope_samples(
        "Current branch",
        GraphScope::CurrentBranch,
        false,
        &[],
        false,
        SAMPLES,
    );
    let priority = priority_branches();
    println!("priority branches: {}", priority.join(", "));
    let prioritised = scope_samples(
        "Priority All",
        GraphScope::All,
        false,
        &priority,
        false,
        SAMPLES,
    );
    let prioritised_current = scope_samples(
        "Priority Current branch",
        GraphScope::CurrentBranch,
        false,
        &priority,
        false,
        SAMPLES,
    );
    let ahead = scope_samples(
        "Upstream ahead",
        GraphScope::All,
        false,
        &["bench/behind".into()],
        true,
        SAMPLES,
    );
    let far = scope_samples(
        "Upstream far",
        GraphScope::All,
        false,
        &["bench/far".into()],
        true,
        SAMPLES,
    );
    let catch_up = scope_samples(
        "Cursor catch-up",
        GraphScope::CurrentBranch,
        false,
        &["main".into()],
        true,
        SAMPLES,
    );

    // Reads on one complete store.
    let store = GraphStore::start(
        &open(&fixture()),
        GraphOptions::all(FIXTURE_COMMITS),
        |_| {},
    );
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
    let repo = open(&fixture());
    let oid_at = |row: u32| store.rows(row, row + 1).remove(0).oid;
    let (lower, upper) = (oid_at(50_000), oid_at(52_000));
    let run_slowest = |anchor: &str, to: &str| {
        let to = RunTo::Row(to.to_string());
        let taken = run(&repo, &store, anchor, &to).unwrap().commits.len();
        (
            slowest(10, || {
                run(&repo, &store, anchor, &to).unwrap();
            }),
            taken,
        )
    };
    let (run_down, down_taken) = run_slowest(&lower, &upper);
    let (run_up, up_taken) = run_slowest(&upper, &lower);
    println!(
        "run 50000 to 52000: slowest of 10 calls {run_down:.3} ms ({down_taken} commits); run 52000 to 50000: slowest of 10 calls {run_up:.3} ms ({up_taken} commits)"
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
        ("run 50000 to 52000 (slowest call)", run_down, RUN_MS),
        ("run 52000 to 50000 (slowest call)", run_up, RUN_MS),
        (
            "Mine streaming: first 2,000 rows (median of samples)",
            mine.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Mine streaming: complete layout (median of samples)",
            mine.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Mine exact: complete layout (median of samples)",
            mine_exact.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Current branch streaming: first 2,000 rows (median of samples)",
            current.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Current branch streaming: complete layout (median of samples)",
            current.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Priority All streaming: first 2,000 rows (median of samples)",
            prioritised.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Priority All streaming: complete layout (median of samples)",
            prioritised.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Priority Current branch streaming: first 2,000 rows (median of samples)",
            prioritised_current.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Priority Current branch streaming: complete layout (median of samples)",
            prioritised_current.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Upstream ahead streaming: first 2,000 rows (median of samples)",
            ahead.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Upstream ahead streaming: complete layout (median of samples)",
            ahead.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Upstream far streaming: first 2,000 rows (median of samples)",
            far.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Upstream far streaming: complete layout (median of samples)",
            far.complete_ms,
            COMPLETE_MS,
        ),
        (
            "Cursor catch-up streaming: first 2,000 rows (median of samples)",
            catch_up.first_ms,
            FIRST_ROWS_MS,
        ),
        (
            "Cursor catch-up streaming: complete layout (median of samples)",
            catch_up.complete_ms,
            COMPLETE_MS,
        ),
    ];
    let memory = [
        ("streaming: resident (largest sample)", resident),
        ("exact: resident (largest sample)", exact_resident),
        ("Mine streaming: resident (largest sample)", mine.resident),
        ("Mine exact: resident (largest sample)", mine_exact.resident),
        (
            "Current branch streaming: resident (largest sample)",
            current.resident,
        ),
        (
            "Priority All streaming: resident (largest sample)",
            prioritised.resident,
        ),
        (
            "Priority Current branch streaming: resident (largest sample)",
            prioritised_current.resident,
        ),
        (
            "Upstream ahead streaming: resident (largest sample)",
            ahead.resident,
        ),
        (
            "Upstream far streaming: resident (largest sample)",
            far.resident,
        ),
        (
            "Cursor catch-up streaming: resident (largest sample)",
            catch_up.resident,
        ),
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

/// What the fresh-process samples of one scope measured.
struct ScopeResult {
    /// Median time to the first 2,000 rows.
    first_ms: f64,
    /// Median time to completion.
    complete_ms: f64,
    /// Largest resident memory added.
    resident: usize,
}

/// Runs `count` fresh-process samples of a store in `scope` with priority branches
/// `priority` at the fixture's size, printing each, on [`upstream_fixture`] when
/// `upstreams`. Every sample must hold at least 2,000 rows and, streaming, need no exact
/// order.
fn scope_samples(
    name: &str,
    scope: GraphScope,
    exact: bool,
    priority: &[String],
    upstreams: bool,
    count: usize,
) -> ScopeResult {
    let mut first = Vec::new();
    let mut complete = Vec::new();
    let mut resident = 0;
    for i in 0..count {
        let s = run_sample(exact, scope, priority, upstreams);
        assert!(!s.needs_exact, "{name}: the fixture needs no exact order");
        assert!(
            s.known >= FIRST_ROWS,
            "{name}: {} rows, fewer than {FIRST_ROWS}: the sample measures too little",
            s.known
        );
        let added = s.rss_after.saturating_sub(s.rss_before);
        resident = resident.max(added);
        first.push(s.first_ms);
        complete.push(s.complete_ms);
        println!(
            "{name} sample {} (fresh process): {} rows, first {FIRST_ROWS} rows {:.1} ms, \
             complete {:.1} ms, resident {:.1} MB before start, {:.1} MB after completion \
             (+{:.1} MB), needs_exact {}",
            i + 1,
            s.known,
            s.first_ms,
            s.complete_ms,
            mb(s.rss_before),
            mb(s.rss_after),
            mb(added),
            s.needs_exact
        );
    }
    ScopeResult {
        first_ms: median(&first),
        complete_ms: median(&complete),
        resident,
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

/// The priority branches of the priority samples: `main`, then the fixture's feature
/// branch with the newest commit (its line starts among the first rows, and in
/// `CurrentBranch` on `main` it is a line the walk only passes).
fn priority_branches() -> Vec<String> {
    let out = Command::new("git")
        .args([
            "for-each-ref",
            "--sort=-committerdate",
            "--count=1",
            "--format=%(refname:short)",
            "refs/heads/feature",
        ])
        .current_dir(fixture())
        .output()
        .expect("run git for-each-ref");
    assert!(out.status.success(), "git for-each-ref failed");
    let feature = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(!feature.is_empty(), "the fixture has a feature branch");
    vec!["main".into(), feature]
}

/// Runs this benchmark again as a child that measures one store in `scope` with priority
/// branches `priority` (on [`upstream_fixture`] when `upstreams`) and prints one line.
fn run_sample(exact: bool, scope: GraphScope, priority: &[String], upstreams: bool) -> Sample {
    let mut command = Command::new(std::env::current_exe().expect("own path"));
    command.arg("--sample");
    if upstreams {
        command.arg("--upstreams");
    }
    if !priority.is_empty() {
        command.arg(format!("--priority={}", priority.join(",")));
    }
    if exact {
        command.arg("--exact");
    }
    match scope {
        GraphScope::All => {}
        GraphScope::Mine => {
            command.arg("--mine");
        }
        GraphScope::CurrentBranch => {
            command.arg("--current-branch");
        }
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

/// The child's side: the first store in this process, in `scope` with priority branches
/// `priority`, timed from `start`.
fn sample(path: &Path, exact: bool, scope: GraphScope, priority: Vec<String>) {
    let repo = open(path);
    let options = GraphOptions {
        limit: FIXTURE_COMMITS,
        scope,
        email: (scope == GraphScope::Mine).then(|| MINE_EMAIL.to_string()),
        priority,
    };
    let rss_before = resident_bytes();
    let start = Instant::now();
    let store = if exact {
        GraphStore::start_exact(&repo, options, |_| {})
    } else {
        GraphStore::start(&repo, options, |_| {})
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

/// The repository of the upstream samples (see the header): next to the fixture's folder,
/// in this checkout's own `target`.
fn upstream_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures-upstreams")
}

/// How [`make_upstream_fixture`] builds; raised whenever it builds differently, so a copy
/// made before is made again.
const UPSTREAM_FIXTURE_VERSION: u32 = 2;
/// The file in [`upstream_fixture`]'s `.git` that records what it was built from: the
/// fixture's `main` and [`UPSTREAM_FIXTURE_VERSION`].
const UPSTREAM_FIXTURE_STAMP: &str = "memegit-bench-built-from";
/// First-parent steps from `main`'s tip to `bench/old`, the upstream fixture's HEAD.
const OLD_HEAD_STEPS: u32 = 30_000;

/// Makes [`upstream_fixture`] unless it exists and was built, as today, from the fixture as
/// it is now (a regenerated fixture has other commits: a copy borrowing the old one's
/// objects would point at missing ones), and returns its path. It is built in a folder of
/// its own and renamed into place, so an interrupted run leaves nothing half made. The
/// fixture itself is only read.
fn make_upstream_fixture() -> PathBuf {
    let dir = upstream_fixture();
    let source = fixture()
        .canonicalize()
        .expect("the fixture exists (run `npm run fixtures`)");
    let source_main = Command::new("git")
        .args(["rev-parse", "main"])
        .current_dir(&source)
        .output()
        .expect("run git rev-parse");
    assert!(source_main.status.success(), "the fixture has a main");
    let stamp = format!(
        "{} {UPSTREAM_FIXTURE_VERSION}\n",
        String::from_utf8_lossy(&source_main.stdout).trim()
    );
    let stamp_file = |dir: &Path| dir.join(".git").join(UPSTREAM_FIXTURE_STAMP);
    if std::fs::read_to_string(stamp_file(&dir)).is_ok_and(|s| s == stamp) {
        return dir;
    }
    let _ = std::fs::remove_dir_all(&dir);
    let git = |cwd: &Path, args: &[&str], input: Option<&str>| -> String {
        use std::io::Write;
        let mut child = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("run git");
        if let Some(input) = input {
            child
                .stdin
                .take()
                .expect("stdin")
                .write_all(input.as_bytes())
                .expect("write to git");
        }
        let out = child.wait_with_output().expect("run git");
        assert!(out.status.success(), "git {args:?} failed");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let building = dir.with_extension("building");
    let _ = std::fs::remove_dir_all(&building);
    std::fs::create_dir_all(&building).expect("make the upstream fixture's folder");
    git(&building, &["init", "-q", "-b", "main"], None);
    std::fs::write(
        building.join(".git/objects/info/alternates"),
        format!("{}\n", source.join(".git/objects").display()),
    )
    .expect("borrow the fixture's objects");
    let refs = git(
        &source,
        &["for-each-ref", "--format=create %(refname) %(objectname)"],
        None,
    );
    let main = git(&source, &["rev-parse", "main"], None);
    let behind = git(&source, &["rev-parse", "main~40"], None);
    let old = git(
        &source,
        &["rev-parse", &format!("main~{OLD_HEAD_STEPS}")],
        None,
    );
    let roots = git(&source, &["rev-list", "--max-parents=0", "main"], None);
    let root = roots
        .lines()
        .last()
        .expect("main has a root commit")
        .to_string();
    let added = [
        ("refs/heads/bench/behind", &behind),
        ("refs/remotes/origin/bench/behind", &main),
        ("refs/heads/bench/far", &main),
        ("refs/remotes/origin/bench/far", &root),
        ("refs/heads/bench/old", &old),
    ];
    let mut updates = format!("{refs}\n");
    for (name, id) in added {
        updates.push_str(&format!("create {name} {id}\n"));
    }
    git(&building, &["update-ref", "--stdin"], Some(&updates));
    git(&building, &["pack-refs", "--all"], None);
    git(
        &building,
        &["symbolic-ref", "HEAD", "refs/heads/bench/old"],
        None,
    );
    let url = source.display().to_string();
    let config = [
        ("remote.origin.url", url.as_str()),
        ("remote.origin.fetch", "+refs/heads/*:refs/remotes/origin/*"),
        ("branch.bench/behind.remote", "origin"),
        ("branch.bench/behind.merge", "refs/heads/bench/behind"),
        ("branch.bench/far.remote", "origin"),
        ("branch.bench/far.merge", "refs/heads/bench/far"),
    ];
    for (key, value) in config {
        git(&building, &["config", key, value], None);
    }
    std::fs::write(stamp_file(&building), stamp).expect("record what the fixture is from");
    std::fs::rename(&building, &dir).expect("move the upstream fixture into place");
    dir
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

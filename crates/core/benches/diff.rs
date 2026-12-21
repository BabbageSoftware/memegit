//! Times `read::diff::commit_file` on the commit tagged `fixture/diff-2000` in
//! `target/fixtures/history`, which changes `data/big.txt` by 2,000 lines (1,500 added,
//! 500 removed). With `--gate` it fails unless the median run takes under 80 ms.
//!
//! `cargo bench -p memegit-core --bench diff -- --gate`

use std::path::Path;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::read::diff::{self, DiffBody};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/fixtures/history");
const TAG: &str = "fixture/diff-2000";
const PATH: &str = "data/big.txt";
const RUNS: usize = 20;
const GATE: Duration = Duration::from_millis(80);

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let repo = Repo::open(Path::new(FIXTURE))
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
    if gate && median >= GATE {
        eprintln!("GATE FAILED: median {median:.2?} >= {GATE:?}");
        std::process::exit(1);
    }
}

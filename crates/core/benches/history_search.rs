//! The search of the whole history (`search_history`) on a fixture history, by default
//! `target/fixtures/history`; another repository can be named as the first argument.
//!
//! `cargo bench -p perseus-core --bench history_search [-- <repository>]` prints, as the
//! median of 5 runs on one warm process, for a text that matches nothing (the whole
//! history walked), a text in many messages, an author's name, and the oldest commit's id
//! prefix: the time to the first match (a page of one), the time to a full page of 500,
//! and how many commits each walked; then the time `history_position` takes to place the
//! oldest commit. It gates nothing. The repository is opened reading its own
//! configuration only (`Repo::open_isolated`).

use std::path::{Path, PathBuf};
use std::time::Instant;

use perseus_core::Repo;
use perseus_core::graph::{
    GraphScope, HISTORY_PAGE, HistoryPage, HistoryQuery, history_position, search_history,
};
use perseus_core::write::CancelToken;

/// Runs per measurement; the median is printed.
const SAMPLES: usize = 5;

/// The repository measured: the first argument that is not an option, else the fixture.
fn repository() -> PathBuf {
    std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/history")
        })
}

/// The median of `SAMPLES` runs of `f`, in milliseconds, with the last run's result.
fn median<T>(mut f: impl FnMut() -> T) -> (f64, T) {
    let mut times = Vec::new();
    let mut last = None;
    for _ in 0..SAMPLES {
        let start = Instant::now();
        last = Some(f());
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    (times[SAMPLES / 2], last.expect("one run"))
}

/// A page of at most `max` matches of `text` in scope `All`.
fn page(repo: &Repo, text: &str, max: usize) -> HistoryPage {
    let query = HistoryQuery {
        text,
        scope: GraphScope::All,
        email: None,
    };
    search_history(repo, query, 0, max, &CancelToken::new()).expect("search")
}

/// Measures every search and prints the numbers.
fn main() {
    let path = repository();
    let repo = Repo::open_isolated(&path).unwrap_or_else(|e| {
        panic!(
            "open {}: {} (run `npm run fixtures`)",
            path.display(),
            e.message
        )
    });
    // The oldest commit, by walking the whole history once (also warms the file cache).
    let all = page(&repo, "no such text in any commit", HISTORY_PAGE);
    println!("{}: {} commits", path.display(), all.searched);
    let gix = gix::open_opts(&path, gix::open::Options::isolated()).expect("open with gix");
    let oldest = {
        let head = gix.head_id().expect("HEAD").detach();
        let mut id = head;
        loop {
            let commit = gix.find_commit(id).expect("commit");
            match commit.parent_ids().next() {
                Some(p) => id = p.detach(),
                None => break id.to_string(),
            }
        }
    };
    for (name, text) in [
        ("no match (the whole history)", "no such text in any commit"),
        ("a word in many messages", "update"),
        ("an author's name", "avery quill"),
        ("the oldest commit's id prefix", &oldest[..10]),
    ] {
        let (first_ms, first) = median(|| page(&repo, text, 1));
        let (full_ms, full) = median(|| page(&repo, text, HISTORY_PAGE));
        println!(
            "{name} ({text:?}): first match {first_ms:.1} ms ({} commits walked), \
             page of {} {full_ms:.1} ms ({} commits walked, more: {})",
            first.searched,
            full.matches.len(),
            full.searched,
            full.more
        );
    }
    let (ms, position) = median(|| {
        history_position(
            &repo,
            GraphScope::All,
            &oldest,
            1_000_000,
            &CancelToken::new(),
        )
        .expect("position")
    });
    println!("history_position of the oldest commit: {position:?} in {ms:.1} ms");
}

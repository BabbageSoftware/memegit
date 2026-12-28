//! The commit graph: walk order, lanes, edges, labels and search, on real repositories.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::common::TestRepo;
use perseus_core::Repo;
use perseus_core::graph::{GraphLen, GraphOptions, GraphRow, GraphScope, GraphStore};
use perseus_core::read::refs::{RefKind, RefLabel};

/// A limit above every history these tests walk.
const ALL: u32 = 100_000;

/// Waits until `store`'s walk is complete.
fn wait(store: GraphStore) -> GraphStore {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !store.len().complete {
        assert!(Instant::now() < deadline, "graph walk did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    store
}

/// Starts a store on `repo` and waits until its walk is complete.
fn complete(repo: &Repo) -> GraphStore {
    let store = GraphStore::start(repo, GraphOptions::all(ALL), |_| {});
    let deadline = Instant::now() + Duration::from_secs(60);
    while !store.len().complete {
        assert!(Instant::now() < deadline, "graph walk did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    store
}

fn all_rows(store: &GraphStore) -> Vec<GraphRow> {
    store.rows(0, store.len().known)
}

/// A 3,000-commit history from the fixture generator, made once and kept in Cargo's
/// temporary folder for later runs (the generator keeps a repository that exists).
fn history() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("graph-history-3000");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let status = Command::new(cargo)
            .args([
                "run",
                "--quiet",
                "--release",
                "-p",
                "perseus-fixtures",
                "--",
            ])
            .arg("history")
            .arg(&path)
            .args(["--commits", "3000", "--refs", "60", "--seed", "1"])
            .status()
            .expect("run the fixture generator");
        assert!(status.success(), "fixture generator failed");
        path
    })
}

/// `git rev-list --parents` over everything the graph walks: each commit and its parents.
fn parents_of_everything(dir: &Path) -> Vec<Vec<String>> {
    let out = crate::common::git_output(dir, &["rev-list", "--parents", "--all"]);
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| line.split(' ').map(String::from).collect())
        .collect()
}

#[test]
fn linear_history_uses_one_lane() {
    let t = TestRepo::new();
    for i in 0..5 {
        t.commit(&format!("commit {i}"));
    }
    let store = complete(&t.repo());
    assert_eq!(
        store.len(),
        GraphLen {
            known: 5,
            complete: true,
            truncated: false,
        }
    );
    let rows = all_rows(&store);
    assert_eq!(rows.len(), 5);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row.lane, 0, "row {i}");
        assert!(!row.is_merge);
        assert_eq!(row.summary, format!("commit {}", 4 - i));
        assert_eq!(row.author, "Test");
        let lanes: Vec<(u16, u16)> = row.edges.iter().map(|e| (e.from, e.to)).collect();
        if i == 4 {
            assert!(lanes.is_empty(), "the root commit has no edges");
        } else {
            assert_eq!(lanes, [(0, 0)], "row {i}");
            assert_eq!(row.edges[0].color, row.color);
        }
    }
}

#[test]
fn children_always_precede_parents() {
    let dir = history();
    let store = complete(&Repo::open_isolated(dir).unwrap());
    let commits = parents_of_everything(dir);
    assert_eq!(store.len().known as usize, commits.len());
    for ids in &commits {
        let child = store.index_of(&ids[0]).expect("every commit has a row");
        for parent in &ids[1..] {
            let parent = store.index_of(parent).expect("every parent has a row");
            assert!(child < parent, "{} is above its parent", ids[0]);
        }
    }
    let rows = all_rows(&store);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(store.index_of(&row.oid), Some(i as u32));
    }
}

#[test]
fn merge_row_has_an_edge_to_each_parent_lane() {
    let t = TestRepo::new();
    t.commit("base");
    t.git(&["checkout", "-q", "-b", "feature"]);
    let side = t.commit("side");
    t.git(&["checkout", "-q", "main"]);
    let main = t.commit("main work");
    t.git(&["merge", "-q", "--no-ff", "-m", "merge feature", "feature"]);
    let store = complete(&t.repo());
    let rows = all_rows(&store);
    assert_eq!(rows.len(), 4);
    let merge = &rows[0];
    assert!(merge.is_merge);
    let lane_of = |oid: &str| rows[store.index_of(oid).unwrap() as usize].lane;
    let mut leaving: Vec<u16> = merge
        .edges
        .iter()
        .filter(|e| e.from == merge.lane)
        .map(|e| e.to)
        .collect();
    leaving.sort();
    let mut parents = vec![lane_of(&main), lane_of(&side)];
    parents.sort();
    assert_eq!(leaving, parents);
    assert_ne!(parents[0], parents[1]);
    assert!(rows[1..].iter().all(|r| !r.is_merge));
}

#[test]
fn lanes_are_reused_after_a_branch_ends() {
    let store = complete(&Repo::open_isolated(history()).unwrap());
    let rows = all_rows(&store);
    let max = rows
        .iter()
        .flat_map(|r| std::iter::once(r.lane).chain(r.edges.iter().flat_map(|e| [e.from, e.to])))
        .max()
        .unwrap();
    assert!(max <= 31, "max lane {max}");
}

#[test]
fn rows_carry_ref_labels() {
    let t = TestRepo::new();
    let first = t.commit("first");
    t.git(&["tag", "v1"]);
    t.git(&["tag", "-a", "v1-annotated", "-m", "annotated"]);
    t.git(&["update-ref", "refs/remotes/origin/main", &first]);
    t.commit("second");
    let store = complete(&t.repo());
    let rows = all_rows(&store);
    let label = |name: &str, kind| RefLabel {
        name: name.into(),
        kind,
    };
    assert_eq!(
        rows[0].refs,
        [label("HEAD", RefKind::Head), label("main", RefKind::Local)]
    );
    assert_eq!(
        rows[1].refs,
        [
            label("origin/main", RefKind::Remote),
            label("v1", RefKind::Tag),
            label("v1-annotated", RefKind::Tag),
        ]
    );
}

#[test]
fn detached_head_has_a_head_label_alone() {
    let t = TestRepo::new();
    let first = t.commit("first");
    t.commit("second");
    t.git(&["checkout", "-q", "--detach", &first]);
    let store = complete(&t.repo());
    let rows = all_rows(&store);
    assert_eq!(
        rows[0].refs,
        [RefLabel {
            name: "main".into(),
            kind: RefKind::Local
        }]
    );
    assert_eq!(
        rows[1].refs,
        [RefLabel {
            name: "HEAD".into(),
            kind: RefKind::Head
        }]
    );
}

#[test]
fn rows_are_clamped_to_known_length() {
    let t = TestRepo::new();
    for i in 0..3 {
        t.commit(&format!("c{i}"));
    }
    let store = complete(&t.repo());
    let known = store.len().known;
    assert_eq!(known, 3);
    assert!(store.rows(known, known + 50).is_empty());
    assert_eq!(store.rows(1, known + 50).len(), 2);
    assert!(store.rows(2, 1).is_empty());
}

#[test]
fn empty_repository_yields_a_complete_empty_graph() {
    let t = TestRepo::new();
    let (tx, rx) = mpsc::channel();
    let store = GraphStore::start(&t.repo(), GraphOptions::all(ALL), move |len| {
        let _ = tx.send(len);
    });
    let last = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("progress is reported");
    assert_eq!(
        last,
        GraphLen {
            known: 0,
            complete: true,
            truncated: false,
        }
    );
    assert_eq!(store.len(), last);
    assert!(store.rows(0, 10).is_empty());
    assert!(store.search("anything").is_empty());
    assert!(store.error().is_none());
}

#[test]
fn search_matches_message_author_and_hash_prefix() {
    let t = TestRepo::new();
    let base = t.commit("Base commit");
    t.git(&[
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "Fix parser\n\nThe NEEDLE was in the body.",
        "--author",
        "Zed Quux <zed@quux.example>",
    ]);
    t.commit("Third: needle in the title");
    t.commit("Fourth");
    let store = complete(&t.repo());
    // Rows: 0 Fourth, 1 Third, 2 Fix parser, 3 Base.
    assert_eq!(store.search("needle"), [1, 2], "full message, any case");
    assert_eq!(store.search("zed q"), [2], "author name");
    assert_eq!(store.search("QUUX.EXAMPLE"), [2], "author email");
    assert_eq!(store.search(&base[..4]), [3], "4-character hash prefix");
    assert_eq!(store.search(&base[..10].to_uppercase()), [3]);
    assert!(store.search("").is_empty());
    assert!(store.search("no such text").is_empty());
}

#[test]
fn index_of_finds_rows_and_rejects_unknown_ids() {
    let t = TestRepo::new();
    let first = t.commit("first");
    let second = t.commit("second");
    let store = complete(&t.repo());
    assert_eq!(store.index_of(&second), Some(0));
    assert_eq!(store.index_of(&first), Some(1));
    assert_eq!(store.index_of(&"0".repeat(40)), None);
    assert_eq!(store.index_of(&first[..10]), None);
    assert_eq!(store.index_of("not an id"), None);
}

#[test]
fn the_same_repository_always_gives_the_same_rows() {
    let dir = history();
    let a = all_rows(&complete(&Repo::open_isolated(dir).unwrap()));
    let b = all_rows(&complete(&Repo::open_isolated(dir).unwrap()));
    assert_eq!(a.len(), 3000);
    assert!(a == b);
}

#[test]
fn rows_read_in_pages_match_rows_read_at_once() {
    let store = complete(&Repo::open_isolated(history()).unwrap());
    let whole = all_rows(&store);
    let mut paged = Vec::new();
    for start in (0..3000).step_by(77) {
        paged.extend(store.rows(start, start + 77));
    }
    assert!(whole == paged);
}

/// Follows a line that leaves row `from` in `lane` down to the row whose commit it reaches.
fn follow(rows: &[GraphRow], from: usize, mut lane: u16) -> usize {
    for (r, row) in rows.iter().enumerate().skip(from + 1) {
        if row.lane == lane {
            return r;
        }
        let edge = row.edges.iter().find(|e| e.from == lane);
        let edge = edge.unwrap_or_else(|| panic!("a line from row {from} stops at row {r}"));
        lane = edge.to;
    }
    panic!("a line from row {from} runs off the bottom")
}

/// Every commit has a row, sits above its parents, and its own lines (those leaving its
/// lane) end at exactly its parents' rows, per `git rev-list --parents --all`.
fn assert_lines_reach_parents(store: &GraphStore, dir: &Path) {
    let rows = all_rows(store);
    let commits = parents_of_everything(dir);
    assert_eq!(rows.len(), commits.len(), "one row per commit");
    let row_of: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.oid.as_str(), i))
        .collect();
    for ids in &commits {
        let child = row_of[ids[0].as_str()];
        let row = &rows[child];
        let mut parents: Vec<usize> = ids[1..].iter().map(|p| row_of[p.as_str()]).collect();
        for &parent in &parents {
            assert!(parent > child, "{} is not above its parent", ids[0]);
        }
        let mut reached: Vec<usize> = row
            .edges
            .iter()
            .filter(|e| e.from == row.lane)
            .map(|e| follow(&rows, child, e.to))
            .collect();
        parents.sort();
        reached.sort();
        assert_eq!(reached, parents, "the lines of {}", ids[0]);
        assert_eq!(row.is_merge, parents.len() > 1);
    }
}

/// Starts an exact store on `repo` and waits until it is complete.
fn complete_exact(repo: &Repo) -> GraphStore {
    let store = GraphStore::start_exact(repo, GraphOptions::all(ALL), |_| {});
    let deadline = Instant::now() + Duration::from_secs(60);
    while !store.len().complete {
        assert!(Instant::now() < deadline, "graph walk did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    store
}

#[test]
fn every_commits_lines_end_at_its_parents() {
    let dir = history();
    let streaming = complete(&Repo::open_isolated(dir).unwrap());
    assert!(!streaming.needs_exact());
    assert_lines_reach_parents(&streaming, dir);
    let exact = complete_exact(&Repo::open_isolated(dir).unwrap());
    assert!(!exact.needs_exact());
    assert_lines_reach_parents(&exact, dir);
    // Without clock skew both orders are newest first.
    let rows = all_rows(&exact);
    assert!(all_rows(&streaming) == rows);
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(exact.index_of(&row.oid), Some(i as u32));
    }
    assert_eq!(
        exact.search("merge branch"),
        streaming.search("merge branch")
    );
    assert_eq!(exact.search(&rows[1234].oid[..8]), [1234]);
}

/// A base time for repositories with commit times out of order.
const T: i64 = 1_600_000_000;

/// Checks a repository whose commit times defeat the streaming order: the streaming store
/// says so, and the exact store draws it correctly.
fn assert_skew_needs_exact(t: &TestRepo) {
    let streaming = complete(&t.repo());
    assert!(
        streaming.needs_exact(),
        "the streaming walk notices the skew"
    );
    assert!(streaming.error().is_none());
    let exact = complete_exact(&t.repo());
    assert!(
        streaming.len().known < exact.len().known,
        "the streaming walk ends at the skew, keeping only the rows placed before it"
    );
    assert!(!exact.needs_exact());
    assert!(exact.error().is_none());
    assert_lines_reach_parents(&exact, t.path());
}

#[test]
fn a_side_branch_with_a_slow_clock_needs_the_exact_order() {
    // M merges A (main) and B; B was made on a machine whose clock was behind. A and B
    // share parent P, which the streaming walk reaches through A and places before B.
    let t = TestRepo::new();
    t.commit_at("R", T + 10);
    t.commit_at("P", T + 90);
    t.git(&["checkout", "-q", "-b", "side"]);
    t.commit_at("B", T + 50);
    t.git(&["checkout", "-q", "main"]);
    t.commit_at("A", T + 99);
    t.git(&["merge", "-q", "--no-ff", "--no-commit", "side"]);
    t.commit_at("M", T + 100);
    assert_skew_needs_exact(&t);
}

#[test]
fn a_future_dated_grandparent_reached_from_another_tip_needs_the_exact_order() {
    let t = TestRepo::new();
    t.commit_at("G", T + 900);
    t.git(&["checkout", "-q", "-b", "b1"]);
    t.commit_at("C", T + 60);
    t.commit_at("D", T + 70);
    t.git(&["checkout", "-q", "main"]);
    t.commit_at("T2", T + 100);
    assert_skew_needs_exact(&t);
}

#[test]
fn a_tagged_parent_newer_than_its_child_needs_the_exact_order() {
    let t = TestRepo::new();
    t.commit_at("A", T + 100);
    t.git(&["tag", "a"]);
    t.commit_at("B", T + 50);
    t.commit_at("C", T + 200);
    assert_skew_needs_exact(&t);
}

#[test]
fn an_error_found_with_the_skew_is_kept() {
    // B, older than its tagged first parent A, also names a second parent D whose
    // object is gone: taking B both finds the skew and fails to read D.
    let t = TestRepo::new();
    let a = t.commit_at("A", T + 100);
    t.git(&["tag", "a"]);
    let d = t.commit_at("D", T + 10);
    t.git(&["reset", "-q", "--hard", &a]);
    std::fs::write(t.path().join(".git/MERGE_HEAD"), format!("{d}\n")).unwrap();
    // Without it, `git commit` drops A as an ancestor of D.
    std::fs::write(t.path().join(".git/MERGE_MODE"), "no-ff").unwrap();
    t.commit_at("B", T + 50);
    t.commit_at("C", T + 200);
    let object = t.path().join(".git/objects").join(&d[..2]).join(&d[2..]);
    std::fs::remove_file(object).expect("remove D's object");
    let store = complete(&t.repo());
    assert!(store.needs_exact());
    let error = store.error().expect("the missing parent is reported");
    assert!(error.message.contains(&d), "{}", error.message);
}

#[test]
fn a_child_older_than_its_parent_on_a_plain_chain_streams_correctly() {
    // Found along the only path to the parent, so the streaming walk lowers its time.
    let t = TestRepo::new();
    t.commit_at("A", T + 100);
    t.commit_at("B", T + 50);
    t.commit_at("C", T + 200);
    let store = complete(&t.repo());
    assert!(!store.needs_exact());
    assert_lines_reach_parents(&store, t.path());
}

#[test]
fn rows_carry_author_time() {
    let t = TestRepo::new();
    t.git(&[
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "dated",
        "--date",
        "2001-02-03T04:05:06Z",
    ]);
    let store = complete(&t.repo());
    assert_eq!(store.rows(0, 1)[0].time, 981_173_106);
}

#[test]
fn messages_that_are_not_utf8_are_shown_lossily() {
    let t = TestRepo::new();
    t.git(&["config", "i18n.commitEncoding", "ISO-8859-1"]);
    t.git_with_stdin(
        &["commit", "-q", "--allow-empty", "-F", "-"],
        b"caf\xe9 au lait\n",
    );
    let store = complete(&t.repo());
    let row = &store.rows(0, 1)[0];
    assert_eq!(row.summary, "caf\u{fffd} au lait");
    assert_eq!(store.search("au lait"), [0]);
}

#[test]
fn a_missing_object_ends_the_walk_with_what_is_known() {
    let t = TestRepo::new();
    let first = t.commit("first");
    t.commit("second");
    t.commit("third");
    let object = t
        .path()
        .join(".git/objects")
        .join(&first[..2])
        .join(&first[2..]);
    std::fs::remove_file(object).expect("remove the root commit's object");
    let store = complete(&t.repo());
    let rows = all_rows(&store);
    let summaries: Vec<&str> = rows.iter().map(|r| r.summary.as_str()).collect();
    assert_eq!(summaries, ["third", "second"]);
    let error = store.error().expect("the walk reports what went wrong");
    assert!(error.message.contains(&first), "{}", error.message);
}

#[test]
fn a_reference_to_a_missing_commit_is_skipped_and_reported() {
    let t = TestRepo::new();
    t.commit("first");
    t.commit("second");
    let ghost = "1234567890123456789012345678901234567890";
    std::fs::write(t.path().join(".git/refs/heads/ghost"), format!("{ghost}\n")).unwrap();
    let store = complete(&t.repo());
    assert_eq!(store.len().known, 2);
    let error = store.error().expect("the missing commit is reported");
    assert!(error.message.contains(ghost), "{}", error.message);
}

#[test]
fn dropping_the_store_stops_the_walk() {
    let (tx, rx) = mpsc::channel::<GraphLen>();
    let store = GraphStore::start(
        &Repo::open_isolated(history()).unwrap(),
        GraphOptions::all(ALL),
        move |len| {
            let _ = tx.send(len);
        },
    );
    drop(store);
    // The walk thread owns the callback; it is dropped when the thread ends.
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            _ => assert!(Instant::now() < deadline, "the walk is still running"),
        }
    }
}

#[test]
fn progress_is_throttled_and_ends_complete() {
    let (tx, rx) = mpsc::channel::<(Instant, GraphLen)>();
    let store = GraphStore::start(
        &Repo::open_isolated(history()).unwrap(),
        GraphOptions::all(ALL),
        move |len| {
            let _ = tx.send((Instant::now(), len));
        },
    );
    let mut reports = Vec::new();
    while let Ok(report) = rx.recv_timeout(Duration::from_secs(30)) {
        let done = report.1.complete;
        reports.push(report);
        if done {
            break;
        }
    }
    let (_, last) = reports.last().expect("progress is reported");
    assert_eq!(*last, store.len());
    assert!(last.complete);
    assert_eq!(reports.iter().filter(|(_, l)| l.complete).count(), 1);
    for pair in reports.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= Duration::from_millis(100));
        assert!(pair[1].1.known >= pair[0].1.known);
    }
}

#[test]
fn edges_and_rows_agree_on_colors() {
    let store = complete(&Repo::open_isolated(history()).unwrap());
    let rows = all_rows(&store);
    // A commit's line continues in its own lane with its own colour.
    let mut colors: HashMap<u16, u16> = HashMap::new();
    for row in &rows {
        if let Some(e) = row
            .edges
            .iter()
            .find(|e| e.from == row.lane && e.to == row.lane)
        {
            assert_eq!(e.color, row.color);
        }
        colors.insert(row.lane, row.color);
    }
    assert!(colors.len() > 1);
}

/// Starts a store of at most `limit` commits, streaming or exact, and waits for it.
fn limited(repo: &Repo, limit: u32, exact: bool) -> GraphStore {
    wait(if exact {
        GraphStore::start_exact(repo, GraphOptions::all(limit), |_| {})
    } else {
        GraphStore::start(repo, GraphOptions::all(limit), |_| {})
    })
}

/// Deletes commit `id`'s loose object, so reading it fails.
fn make_unreadable(t: &TestRepo, id: &str) {
    let object = t.path().join(".git/objects").join(&id[..2]).join(&id[2..]);
    std::fs::remove_file(object).expect("remove a commit's object");
}

#[test]
fn the_walk_reads_nothing_beyond_the_limit_and_the_parents_of_the_last_rows() {
    // c0 ← c1 ← … ← c9. With a limit of 4, rows are c9..c6 and c5 (c6's parent) is read
    // for its line; c0..c4 are never read, so making them unreadable changes nothing.
    for exact in [false, true] {
        let t = TestRepo::new();
        let ids: Vec<String> = (0..10)
            .map(|i| t.commit_at(&format!("c{i}"), T + i))
            .collect();
        for id in &ids[..5] {
            make_unreadable(&t, id);
        }
        let store = limited(&t.repo(), 4, exact);
        assert_eq!(
            store.len(),
            GraphLen {
                known: 4,
                complete: true,
                truncated: true,
            },
            "exact: {exact}"
        );
        assert!(
            store.error().is_none(),
            "exact: {exact}: {:?}",
            store.error()
        );
        let summaries: Vec<String> = all_rows(&store).into_iter().map(|r| r.summary).collect();
        assert_eq!(summaries, ["c9", "c8", "c7", "c6"], "exact: {exact}");
    }
}

#[test]
fn truncated_says_whether_history_was_left_at_the_limit() {
    for exact in [false, true] {
        let t = TestRepo::new();
        for i in 0..5 {
            t.commit_at(&format!("c{i}"), T + i);
        }
        let len = |limit| limited(&t.repo(), limit, exact).len();
        let shorter = len(6);
        assert_eq!(
            (shorter.known, shorter.truncated),
            (5, false),
            "exact: {exact}"
        );
        let exactly = len(5);
        assert_eq!(
            (exactly.known, exactly.truncated),
            (5, false),
            "exact: {exact}"
        );
        let longer = len(4);
        assert_eq!(
            (longer.known, longer.truncated),
            (4, true),
            "exact: {exact}"
        );
    }
}

/// Where a line leaving row `from` in `lane` ends: the row of the commit it reaches, or
/// `None` when it runs off the bottom of the last row.
fn follow_to_end(rows: &[GraphRow], from: usize, mut lane: u16) -> Option<usize> {
    for (r, row) in rows.iter().enumerate().skip(from + 1) {
        if row.lane == lane {
            return Some(r);
        }
        let edge = row.edges.iter().find(|e| e.from == lane);
        let edge = edge.unwrap_or_else(|| panic!("a line from row {from} stops at row {r}"));
        lane = edge.to;
    }
    None
}

/// The rows of a store cut at the limit: each commit's own lines end at the rows of its
/// loaded parents, and one line runs off the bottom for each parent not loaded.
fn assert_lines_at_the_cut(store: &GraphStore, dir: &Path) {
    let rows = all_rows(store);
    let parents: HashMap<String, Vec<String>> = parents_of_everything(dir)
        .into_iter()
        .map(|ids| (ids[0].clone(), ids[1..].to_vec()))
        .collect();
    let row_of: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.oid.as_str(), i))
        .collect();
    let lanes = rows
        .iter()
        .flat_map(|r| r.edges.iter().map(|e| e.from.max(e.to)));
    let widest = lanes.chain(rows.iter().map(|r| r.lane)).max().unwrap();
    assert!(widest <= 31, "max lane {widest}");
    for (child, row) in rows.iter().enumerate() {
        let mut loaded: Vec<usize> = Vec::new();
        let mut off = 0;
        for parent in &parents[&row.oid] {
            match row_of.get(parent.as_str()) {
                Some(&p) => {
                    assert!(p > child, "{} is not above its parent", row.oid);
                    loaded.push(p);
                }
                None => off += 1,
            }
        }
        let mut reached = Vec::new();
        let mut ran_off = 0;
        for e in row.edges.iter().filter(|e| e.from == row.lane) {
            match follow_to_end(&rows, child, e.to) {
                Some(r) => reached.push(r),
                None => ran_off += 1,
            }
        }
        loaded.sort();
        reached.sort();
        reached.dedup();
        assert_eq!(reached, loaded, "the lines of {}", row.oid);
        assert!(
            ran_off >= off.min(1),
            "a line of {} runs to its unloaded parents",
            row.oid
        );
    }
}

#[test]
fn rows_at_the_cut_keep_their_lines_toward_parents_not_loaded() {
    let dir = history();
    let everything = all_rows(&complete(&Repo::open_isolated(dir).unwrap()));
    for exact in [false, true] {
        let store = limited(&Repo::open_isolated(dir).unwrap(), 500, exact);
        let len = store.len();
        assert_eq!((len.known, len.truncated), (500, true), "exact: {exact}");
        assert!(store.error().is_none());
        assert_lines_at_the_cut(&store, dir);
        let rows = all_rows(&store);
        // The newest 500 commits, as the whole graph orders them (without clock skew both
        // orders are the same). Only the last row differs: nothing follows it to bend to.
        assert!(rows[..499] == everything[..499], "exact: {exact}");
        assert_eq!(rows[499].oid, everything[499].oid);
        // The last row's lines all run off the bottom.
        assert!(!rows[499].edges.is_empty());
    }
}

#[test]
fn a_commit_beyond_the_cut_has_no_row_and_is_not_searched() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let old = t.commit_at("needle old", T);
        t.commit_at("middle", T + 1);
        let new = t.commit_at("needle new", T + 2);
        let store = limited(&t.repo(), 2, exact);
        assert_eq!(store.index_of(&new), Some(0));
        assert_eq!(store.index_of(&old), None, "exact: {exact}");
        assert_eq!(store.search("needle"), [0], "exact: {exact}");
        assert!(store.search(&old[..8]).is_empty());
    }
}

#[test]
fn both_walks_hold_the_same_commits_when_clocks_are_out_of_order() {
    // The skewed history of `a_side_branch_with_a_slow_clock_needs_the_exact_order`,
    // cut after four rows: the exact walk lays out the commits the streaming walk takes.
    let t = TestRepo::new();
    t.commit_at("R", T + 10);
    t.commit_at("P", T + 90);
    t.git(&["checkout", "-q", "-b", "side"]);
    t.commit_at("B", T + 50);
    t.git(&["checkout", "-q", "main"]);
    t.commit_at("A", T + 99);
    t.git(&["merge", "-q", "--no-ff", "--no-commit", "side"]);
    t.commit_at("M", T + 100);
    let exact = limited(&t.repo(), 4, true);
    let len = exact.len();
    assert_eq!((len.known, len.truncated), (4, true));
    assert!(exact.error().is_none());
    let summaries: Vec<String> = all_rows(&exact).into_iter().map(|r| r.summary).collect();
    assert_eq!(summaries, ["M", "A", "B", "P"]);
    assert_lines_at_the_cut(&exact, t.path());
}

#[test]
fn a_commit_reached_and_not_loaded_is_known_to_be_past_the_limit() {
    // c0 ← … ← c9, a tag on c1, and a commit no reference reaches (like a stash).
    for exact in [false, true] {
        let t = TestRepo::new();
        let ids: Vec<String> = (0..10)
            .map(|i| t.commit_at(&format!("c{i}"), T + i))
            .collect();
        t.git(&["tag", "old", &ids[1]]);
        let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
        let loose = t.git(&["commit-tree", &tree, "-p", &ids[9], "-m", "stash-like"]);
        let store = limited(&t.repo(), 4, exact);
        assert!(store.len().truncated);
        assert!(
            store.past_limit(&ids[5]),
            "a parent of the last row, exact: {exact}"
        );
        assert!(store.past_limit(&ids[1]), "a tagged commit, exact: {exact}");
        assert!(!store.past_limit(&ids[3]), "never reached, exact: {exact}");
        assert!(
            !store.past_limit(&loose),
            "no reference reaches it, exact: {exact}"
        );
        assert!(!store.past_limit(&ids[9]), "loaded, exact: {exact}");
        assert!(!store.past_limit("not an id"));
        // A graph that holds its whole history has nothing past its limit.
        let whole = limited(&t.repo(), 100, exact);
        assert!(!whole.past_limit(&ids[1]) && !whole.past_limit(&loose));
    }
}

/// Starts a store of at most `limit` commits in `scope`, streaming or exact, and waits for it.
fn scoped(repo: &Repo, scope: GraphScope, limit: u32, exact: bool) -> GraphStore {
    scoped_as(repo, scope, None, limit, exact)
}

/// [`scoped`], with the person's e-mail `email`.
fn scoped_as(
    repo: &Repo,
    scope: GraphScope,
    email: Option<&str>,
    limit: u32,
    exact: bool,
) -> GraphStore {
    let options = GraphOptions {
        limit,
        scope,
        email: email.map(String::from),
        priority: Vec::new(),
    };
    wait(if exact {
        GraphStore::start_exact(repo, options, |_| {})
    } else {
        GraphStore::start(repo, options, |_| {})
    })
}

fn summaries(store: &GraphStore) -> Vec<String> {
    all_rows(store).into_iter().map(|r| r.summary).collect()
}

/// The commits of [`branch_history`].
struct Branches {
    m1: String,
    m2: String,
    s1: String,
    u1: String,
}

/// `main`: m1 ← m2, checked out; `side`: m1 ← s1; `refs/remotes/origin/main`: m1 ← u1;
/// `main`'s upstream is `origin/main`. Commit times rise in the order m1, s1, u1, m2.
fn branch_history(t: &TestRepo) -> Branches {
    let m1 = t.commit_at("m1", T + 1);
    t.git(&["checkout", "-q", "-b", "side"]);
    let s1 = t.commit_at("s1", T + 2);
    // A commit only the remote branch reaches, as a fetch leaves it.
    t.git(&["checkout", "-q", "--detach", &m1]);
    let u1 = t.commit_at("u1", T + 3);
    t.git(&["update-ref", "refs/remotes/origin/main", &u1]);
    t.git(&["checkout", "-q", "main"]);
    let m2 = t.commit_at("m2", T + 4);
    t.git(&[
        "config",
        "remote.origin.url",
        "https://example.invalid/repo.git",
    ]);
    t.git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
    t.git(&["config", "branch.main.remote", "origin"]);
    t.git(&["config", "branch.main.merge", "refs/heads/main"]);
    Branches { m1, m2, s1, u1 }
}

#[test]
fn current_branch_shows_head_and_its_upstream_only() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let b = branch_history(&t);
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert_eq!(summaries(&store), ["m2", "u1", "m1"], "exact: {exact}");
        assert_eq!(store.index_of(&b.s1), None, "exact: {exact}");
        // The order All gives the same commits.
        let all = scoped(&t.repo(), GraphScope::All, ALL, exact);
        let in_all: Vec<String> = summaries(&all).into_iter().filter(|s| s != "s1").collect();
        assert_eq!(summaries(&store), in_all, "exact: {exact}");
        assert!(store.error().is_none(), "exact: {exact}");
    }
}

#[test]
fn current_branch_keeps_labels_on_rows_it_shows() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let b = branch_history(&t);
        t.git(&["tag", "v1", &b.m1]);
        t.git(&["branch", "other", &b.m1]);
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        let rows = all_rows(&store);
        let m1 = rows.iter().find(|r| r.oid == b.m1).expect("m1 has a row");
        let label = |name: &str, kind| RefLabel {
            name: name.into(),
            kind,
        };
        assert_eq!(
            m1.refs,
            [label("other", RefKind::Local), label("v1", RefKind::Tag)],
            "exact: {exact}"
        );
        assert_eq!(
            rows[0].refs,
            [label("HEAD", RefKind::Head), label("main", RefKind::Local)],
            "exact: {exact}"
        );
    }
}

#[test]
fn current_branch_follows_an_upstream_that_is_a_local_branch() {
    for exact in [false, true] {
        let t = TestRepo::new();
        branch_history(&t);
        t.git(&["config", "branch.main.remote", "."]);
        t.git(&["config", "branch.main.merge", "refs/heads/side"]);
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert_eq!(summaries(&store), ["m2", "s1", "m1"], "exact: {exact}");
    }
}

/// A change made to [`branch_history`] before a test walks it.
type Change = fn(&TestRepo, &Branches);

#[test]
fn current_branch_is_head_alone_without_a_usable_upstream() {
    let cases: [(&str, Change); 6] = [
        // As push and pull read it (design, constraint 3): Git reports no upstream for a
        // short merge value with a named remote.
        ("a short merge value", |t, _| {
            t.git(&["config", "branch.main.merge", "main"]);
        }),
        ("a merge value set twice", |t, _| {
            t.git(&["config", "--add", "branch.main.merge", "refs/heads/main"]);
        }),
        ("no upstream configured", |t, _| {
            t.git(&["config", "--unset", "branch.main.remote"]);
            t.git(&["config", "--unset", "branch.main.merge"]);
        }),
        ("upstream deleted", |t, _| {
            t.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
        }),
        ("no such remote", |t, _| {
            t.git(&["config", "branch.main.remote", "nowhere"]);
        }),
        ("detached HEAD", |t, b| {
            t.git(&["checkout", "-q", "--detach", &b.m2]);
        }),
    ];
    for (case, change) in cases {
        for exact in [false, true] {
            let t = TestRepo::new();
            let b = branch_history(&t);
            change(&t, &b);
            let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
            assert_eq!(summaries(&store), ["m2", "m1"], "{case}, exact: {exact}");
            assert!(store.error().is_none(), "{case}, exact: {exact}");
        }
    }
}

#[test]
fn current_branch_of_a_branch_with_no_commit_shows_its_upstream() {
    for exact in [false, true] {
        let t = TestRepo::new();
        branch_history(&t);
        t.git(&["checkout", "-q", "--orphan", "fresh"]);
        let without = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert_eq!(
            without.len(),
            GraphLen {
                known: 0,
                complete: true,
                truncated: false,
            },
            "exact: {exact}"
        );
        assert!(without.error().is_none(), "exact: {exact}");
        t.git(&["config", "branch.fresh.remote", "origin"]);
        t.git(&["config", "branch.fresh.merge", "refs/heads/main"]);
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert_eq!(summaries(&store), ["u1", "m1"], "exact: {exact}");
        assert!(store.error().is_none(), "exact: {exact}");
    }
}

#[test]
fn current_branch_obeys_the_limit() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let ids: Vec<String> = (0..10)
            .map(|i| t.commit_at(&format!("c{i}"), T + i))
            .collect();
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, 4, exact);
        assert_eq!(
            store.len(),
            GraphLen {
                known: 4,
                complete: true,
                truncated: true,
            },
            "exact: {exact}"
        );
        assert!(store.past_limit(&ids[5]), "exact: {exact}");
    }
}

#[test]
fn a_branch_left_out_by_the_scope_is_outside_it() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let b = branch_history(&t);
        let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
        let loose = t.git(&["commit-tree", &tree, "-p", &b.m2, "-m", "loose"]);
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert!(store.outside_scope(&b.s1), "exact: {exact}");
        assert!(!store.outside_scope(&b.m1), "has a row, exact: {exact}");
        assert!(!store.outside_scope(&loose), "no reference, exact: {exact}");
        assert!(!store.outside_scope("not an id"), "exact: {exact}");
        let all = scoped(&t.repo(), GraphScope::All, ALL, exact);
        assert!(!all.outside_scope(&b.s1), "exact: {exact}");
        assert!(!all.outside_scope(&b.u1), "exact: {exact}");

        // Past the limit: c0 ← … ← c9 on main, a tag on c1, limit 4.
        let t = TestRepo::new();
        let ids: Vec<String> = (0..10)
            .map(|i| t.commit_at(&format!("c{i}"), T + i))
            .collect();
        t.git(&["tag", "old", &ids[1]]);
        let all = scoped(&t.repo(), GraphScope::All, 4, exact);
        assert!(!all.outside_scope(&ids[1]), "exact: {exact}");
        assert!(all.past_limit(&ids[1]), "exact: {exact}");
        let current = scoped(&t.repo(), GraphScope::CurrentBranch, 4, exact);
        assert!(!current.outside_scope(&ids[5]), "exact: {exact}");
        assert!(current.past_limit(&ids[5]), "exact: {exact}");
        assert!(
            current.outside_scope(&ids[1]),
            "never reached, exact: {exact}"
        );
        assert!(!current.past_limit(&ids[1]), "exact: {exact}");
    }
}

/// A problem that did not end the walk (a reference to a missing commit, skipped and
/// reported) leaves what the walk decided about the scope standing; an error that ended it
/// does not.
#[test]
fn a_problem_that_did_not_end_the_walk_keeps_outside_scope() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let b = branch_history(&t);
        let ghost = "1234567890123456789012345678901234567890";
        std::fs::write(t.path().join(".git/refs/heads/ghost"), format!("{ghost}\n")).unwrap();
        // Nobody's commits are the person's with no e-mail: every commit is left out.
        let mine = scoped(&t.repo(), GraphScope::Mine, ALL, exact);
        assert!(mine.error().is_some(), "exact: {exact}");
        assert!(mine.outside_scope(&b.m1), "exact: {exact}");
        assert!(mine.outside_scope(&b.s1), "exact: {exact}");
    }
}

/// The person in the tests of scope `Mine`, and someone else.
const ADA: (&str, &str) = ("Ada", "ada@example.com");
const BOB: (&str, &str) = ("Bob", "bob@example.com");

/// Commits nothing new with `msg` at `seconds`, authored and committed by `who`.
fn commit_by(t: &TestRepo, who: (&str, &str), msg: &str, seconds: i64) -> String {
    t.git(&["config", "user.name", who.0]);
    t.git(&["config", "user.email", who.1]);
    t.commit_at(msg, seconds)
}

/// A store in scope `Mine` for Ada.
fn mine(repo: &Repo, limit: u32, exact: bool) -> GraphStore {
    scoped_as(repo, GraphScope::Mine, Some(ADA.1), limit, exact)
}

fn oids(store: &GraphStore) -> Vec<String> {
    all_rows(store).into_iter().map(|r| r.oid).collect()
}

/// The ids of `store`'s rows whose author is named `name`, in row order.
fn oids_by(store: &GraphStore, name: &str) -> Vec<String> {
    all_rows(store)
        .into_iter()
        .filter(|r| r.author == name)
        .map(|r| r.oid)
        .collect()
}

/// Every commit `git log --all` lists: its author e-mail (lowercase) and its parents.
fn authors_and_parents(dir: &Path) -> HashMap<String, (String, Vec<String>)> {
    let out = crate::common::git_output(dir, &["log", "--all", "--format=%H %ae %P"]);
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let mut f = line.split(' ').filter(|s| !s.is_empty());
            let id = f.next().unwrap().to_string();
            let email = f.next().unwrap().to_lowercase();
            (id, (email, f.map(String::from).collect()))
        })
        .collect()
}

/// The rows of a store in scope `Mine` for `email`: every line leaving a row ends at a
/// row whose commit is a parent of it, or runs off the bottom; each parent with a row is
/// reached; a line runs off the bottom only when a parent by the person has no row.
fn assert_lines_join_only_parents(store: &GraphStore, dir: &Path, email: &str) {
    let rows = all_rows(store);
    let commits = authors_and_parents(dir);
    let row_of: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.oid.as_str(), i))
        .collect();
    for (child, row) in rows.iter().enumerate() {
        let (author, parents) = &commits[&row.oid];
        assert_eq!(author, email, "{} is not the person's", row.oid);
        let mut shown = Vec::new();
        let mut own_unshown = 0;
        for parent in parents {
            match row_of.get(parent.as_str()) {
                Some(&p) => {
                    assert!(p > child, "{} is not above its parent", row.oid);
                    shown.push(p);
                }
                None if commits[parent].0 == email => own_unshown += 1,
                None => {}
            }
        }
        let mut reached = Vec::new();
        let mut ran_off = 0;
        for e in row.edges.iter().filter(|e| e.from == row.lane) {
            match follow_to_end(&rows, child, e.to) {
                Some(r) => reached.push(r),
                None => ran_off += 1,
            }
        }
        shown.sort();
        reached.sort();
        reached.dedup();
        assert_eq!(reached, shown, "the lines of {}", row.oid);
        if own_unshown == 0 {
            assert_eq!(ran_off, 0, "a line of {} runs off the bottom", row.oid);
        } else {
            assert!(ran_off >= 1, "a line of {} runs to its own parent", row.oid);
        }
    }
}

#[test]
fn mine_is_all_with_the_others_removed() {
    let dir = history();
    for exact in [false, true] {
        for limit in [1000, ALL] {
            let repo = Repo::open_isolated(dir).unwrap();
            let all = scoped(&repo, GraphScope::All, limit, exact);
            let mine = scoped_as(
                &repo,
                GraphScope::Mine,
                Some("finley@example.com"),
                limit,
                exact,
            );
            let expected = oids_by(&all, "Finley Rook");
            assert!(!expected.is_empty());
            assert_eq!(oids(&mine), expected, "limit {limit}, exact: {exact}");
            assert_eq!(mine.len().truncated, all.len().truncated);
            assert!(mine.error().is_none() && !mine.needs_exact());
            assert_lines_join_only_parents(&mine, dir, "finley@example.com");
        }
    }
}

#[test]
fn mine_matches_the_email_whatever_its_case_or_spacing() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let first = commit_by(&t, ("Ada", "Ada@Example.com"), "first", T + 1);
        commit_by(&t, BOB, "other", T + 2);
        let second = commit_by(&t, ("Ada", "Ada@Example.com"), "second", T + 3);
        let store = scoped_as(
            &t.repo(),
            GraphScope::Mine,
            Some(" ada@example.COM "),
            ALL,
            exact,
        );
        assert_eq!(oids(&store), [second, first], "exact: {exact}");
    }
}

#[test]
fn the_sorted_mine_walk_keeps_no_message_of_a_commit_it_hides() {
    // Nothing reads a hidden commit's message: rows, search and summaries go through
    // the rows shown. A long one by someone else must not stay in memory.
    let t = TestRepo::new();
    let own = commit_by(&t, ADA, "mine", T + 1);
    let long = "x".repeat(200_000);
    commit_by(&t, BOB, &long, T + 2);
    let repo = t.repo();
    let all = scoped(&repo, GraphScope::All, ALL, true);
    let store = mine(&repo, ALL, true);
    assert_eq!(oids(&store), [own]);
    assert_eq!(summaries(&store), ["mine"]);
    // All holds the long message; Mine does not.
    assert!(
        store.heap_bytes() + long.len() / 2 <= all.heap_bytes(),
        "Mine holds {} bytes, All {}",
        store.heap_bytes(),
        all.heap_bytes()
    );
}

#[test]
fn mine_without_an_email_shows_nothing() {
    for exact in [false, true] {
        let t = TestRepo::new();
        commit_by(&t, ADA, "a1", T + 1);
        commit_by(&t, BOB, "b1", T + 2);
        let store = scoped_as(&t.repo(), GraphScope::Mine, None, ALL, exact);
        assert_eq!(
            store.len(),
            GraphLen {
                known: 0,
                complete: true,
                truncated: false,
            },
            "exact: {exact}"
        );
        assert!(store.error().is_none(), "exact: {exact}");
    }
}

#[test]
fn a_line_joins_only_a_row_and_its_parent() {
    // a1 ← b1 ← a2 ← a3: b1 is someone else's.
    for exact in [false, true] {
        let t = TestRepo::new();
        commit_by(&t, ADA, "a1", T + 1);
        commit_by(&t, BOB, "b1", T + 2);
        commit_by(&t, ADA, "a2", T + 3);
        commit_by(&t, ADA, "a3", T + 4);
        let store = mine(&t.repo(), ALL, exact);
        let rows = all_rows(&store);
        assert_eq!(summaries(&store), ["a3", "a2", "a1"], "exact: {exact}");
        let own = |row: &GraphRow| -> Vec<u16> {
            row.edges
                .iter()
                .filter(|e| e.from == row.lane)
                .map(|e| e.to)
                .collect()
        };
        assert_eq!(own(&rows[0]), [rows[1].lane], "exact: {exact}");
        assert!(own(&rows[1]).is_empty(), "exact: {exact}");
        for row in &rows {
            assert!(
                row.edges.iter().all(|e| e.from == row.lane),
                "no line passes by, exact: {exact}"
            );
        }
        assert_lines_join_only_parents(&store, t.path(), ADA.1);
    }
}

#[test]
fn a_merge_keeps_only_the_lines_to_the_persons_own_parents() {
    for exact in [false, true] {
        let t = TestRepo::new();
        commit_by(&t, ADA, "base", T + 1);
        t.git(&["checkout", "-q", "-b", "side"]);
        commit_by(&t, BOB, "foreign", T + 2);
        t.git(&["checkout", "-q", "main"]);
        commit_by(&t, ADA, "own", T + 3);
        t.git(&["merge", "-q", "--no-ff", "--no-commit", "side"]);
        commit_by(&t, ADA, "merge", T + 4);
        let store = mine(&t.repo(), ALL, exact);
        assert_eq!(
            summaries(&store),
            ["merge", "own", "base"],
            "exact: {exact}"
        );
        let rows = all_rows(&store);
        assert!(rows[0].is_merge);
        let own: Vec<_> = rows[0]
            .edges
            .iter()
            .filter(|e| e.from == rows[0].lane)
            .collect();
        assert_eq!(own.len(), 1, "exact: {exact}");
        assert_eq!(follow_to_end(&rows, 0, own[0].to), Some(1));
        assert_lines_join_only_parents(&store, t.path(), ADA.1);
    }
}

/// c0 ← c1 ← … ← c9, the odd ones (c9 the newest) by Ada, the even ones by Bob.
fn alternating(t: &TestRepo) -> Vec<String> {
    (0..10)
        .map(|i| {
            let who = if i % 2 == 1 { ADA } else { BOB };
            commit_by(t, who, &format!("c{i}"), T + i)
        })
        .collect()
}

#[test]
fn mine_counts_walked_commits_toward_the_limit() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let ids = alternating(&t);
        let store = mine(&t.repo(), 4, exact);
        assert_eq!(summaries(&store), ["c9", "c7"], "exact: {exact}");
        assert!(store.len().truncated, "exact: {exact}");
        assert!(store.past_limit(&ids[5]), "exact: {exact}");
        assert_lines_join_only_parents(&store, t.path(), ADA.1);
    }
}

#[test]
fn a_row_at_the_cut_keeps_its_line_to_an_own_parent_not_loaded() {
    // c0 ← c1 ← c2 ← c3, limit 2: c3 (Bob's) and c2 (Ada's) are walked; c1 is not loaded.
    for (parent, lines) in [(ADA, 1), (BOB, 0)] {
        for exact in [false, true] {
            let t = TestRepo::new();
            commit_by(&t, ADA, "c0", T);
            commit_by(&t, parent, "c1", T + 1);
            commit_by(&t, ADA, "c2", T + 2);
            commit_by(&t, BOB, "c3", T + 3);
            let store = mine(&t.repo(), 2, exact);
            assert_eq!(summaries(&store), ["c2"], "exact: {exact}");
            let row = &store.rows(0, 1)[0];
            let own: Vec<_> = row.edges.iter().filter(|e| e.from == row.lane).collect();
            assert_eq!(own.len(), lines, "{}, exact: {exact}", parent.0);
            let rows = all_rows(&store);
            for e in own {
                assert_eq!(
                    follow_to_end(&rows, 0, e.to),
                    None,
                    "it runs off the bottom"
                );
            }
            assert_lines_join_only_parents(&store, t.path(), ADA.1);
        }
    }
}

/// The history of `a_side_branch_with_a_slow_clock_needs_the_exact_order`, its commits
/// spread over Ada and Bob; with `slow`, B's clock is behind (B older than its parent P).
fn slow_clock(t: &TestRepo, slow: bool) {
    commit_by(t, ADA, "R", T + 10);
    commit_by(t, BOB, "P", T + 90);
    t.git(&["checkout", "-q", "-b", "side"]);
    commit_by(t, ADA, "B", if slow { T + 50 } else { T + 95 });
    t.git(&["checkout", "-q", "main"]);
    commit_by(t, BOB, "A", T + 99);
    t.git(&["merge", "-q", "--no-ff", "--no-commit", "side"]);
    commit_by(t, ADA, "M", T + 100);
}

#[test]
fn mine_needs_the_sorted_walk_exactly_when_all_does() {
    for slow in [true, false] {
        let t = TestRepo::new();
        slow_clock(&t, slow);
        let all = scoped(&t.repo(), GraphScope::All, ALL, false);
        let mine = mine(&t.repo(), ALL, false);
        assert_eq!(all.needs_exact(), slow);
        assert_eq!(mine.needs_exact(), all.needs_exact(), "slow: {slow}");
    }
}

#[test]
fn the_sorted_walk_orders_mine_as_all() {
    let t = TestRepo::new();
    slow_clock(&t, true);
    let all = scoped(&t.repo(), GraphScope::All, ALL, true);
    let mine = mine(&t.repo(), ALL, true);
    assert_eq!(oids(&mine), oids_by(&all, ADA.0));
    assert_eq!(summaries(&mine), ["M", "B", "R"]);
    assert!(!mine.needs_exact() && mine.error().is_none());
    assert_lines_join_only_parents(&mine, t.path(), ADA.1);
}

#[test]
fn a_commit_walked_and_not_shown_is_outside_the_scope() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let ids = alternating(&t);
        let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
        let loose = t.git(&["commit-tree", &tree, "-p", &ids[9], "-m", "stash-like"]);
        let store = mine(&t.repo(), 4, exact);
        assert!(store.outside_scope(&ids[8]), "Bob's, exact: {exact}");
        assert!(store.outside_scope(&ids[6]), "Bob's, exact: {exact}");
        assert!(!store.outside_scope(&ids[9]), "has a row, exact: {exact}");
        assert!(
            !store.outside_scope(&ids[5]),
            "past the limit, exact: {exact}"
        );
        assert!(store.past_limit(&ids[5]), "exact: {exact}");
        assert!(!store.outside_scope(&loose), "no reference, exact: {exact}");
        assert!(!store.outside_scope("not an id"));
        let all = scoped(&t.repo(), GraphScope::All, 4, exact);
        assert!(!all.outside_scope(&ids[8]), "exact: {exact}");
    }
}

#[test]
fn mine_is_searched_and_found_by_row() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let ids: Vec<String> = (0..10)
            .map(|i| {
                let (who, word) = if i % 2 == 1 {
                    (ADA, "needle")
                } else {
                    (BOB, "other")
                };
                commit_by(&t, who, &format!("{word} c{i}"), T + i)
            })
            .collect();
        let store = mine(&t.repo(), ALL, exact);
        // Rows: c9, c7, c5, c3, c1.
        assert_eq!(store.search("needle"), [0, 1, 2, 3, 4], "exact: {exact}");
        assert!(store.search("other").is_empty(), "exact: {exact}");
        assert_eq!(store.search(&ids[3][..8]), [3], "exact: {exact}");
        assert!(store.search(&ids[4][..8]).is_empty(), "exact: {exact}");
        assert_eq!(store.index_of(&ids[7]), Some(1), "exact: {exact}");
        assert_eq!(store.index_of(&ids[8]), None, "exact: {exact}");
    }
}

#[test]
fn a_mine_walk_with_no_rows_reports_once_complete() {
    for exact in [false, true] {
        let t = TestRepo::new();
        for i in 0..5 {
            commit_by(&t, BOB, &format!("b{i}"), T + i);
        }
        let options = GraphOptions {
            limit: ALL,
            scope: GraphScope::Mine,
            email: Some(ADA.1.into()),
            priority: Vec::new(),
        };
        let (tx, rx) = mpsc::channel();
        let report = move |len| {
            let _ = tx.send(len);
        };
        let _store = if exact {
            GraphStore::start_exact(&t.repo(), options, report)
        } else {
            GraphStore::start(&t.repo(), options, report)
        };
        let mut reports = Vec::new();
        while let Ok(len) = rx.recv_timeout(Duration::from_secs(10)) {
            reports.push(len);
            if len.complete {
                break;
            }
        }
        assert_eq!(
            reports.last(),
            Some(&GraphLen {
                known: 0,
                complete: true,
                truncated: false,
            }),
            "exact: {exact}"
        );
    }
}

#[test]
fn nothing_is_outside_the_scope_when_the_walk_needs_the_sorted_walk() {
    // The streaming walk ends at B: A (Bob's) was walked without a row, and `other` was
    // never reached from HEAD; neither is known to be outside the scope.
    let t = TestRepo::new();
    slow_clock(&t, true);
    let a = t.git(&["rev-parse", "main^1"]);
    let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
    let root = t.git(&["rev-list", "--max-parents=0", "HEAD"]);
    let off = t.git(&["commit-tree", &tree, "-p", &root, "-m", "off"]);
    t.git(&["update-ref", "refs/heads/other", &off]);
    let mine_streaming = mine(&t.repo(), ALL, false);
    assert!(mine_streaming.needs_exact());
    assert!(!mine_streaming.outside_scope(&a));
    let current = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, false);
    assert!(current.needs_exact());
    assert!(!current.outside_scope(&off));
    // The sorted walks finish and know.
    assert!(mine(&t.repo(), ALL, true).outside_scope(&a));
    assert!(scoped(&t.repo(), GraphScope::CurrentBranch, ALL, true).outside_scope(&off));
}

#[test]
fn nothing_is_outside_the_scope_when_the_walk_ends_on_an_error() {
    // first ← second ← third, first's object gone; `other` branches off third.
    for exact in [false, true] {
        let t = TestRepo::new();
        let first = commit_by(&t, ADA, "first", T + 1);
        let second = commit_by(&t, BOB, "second", T + 2);
        let third = commit_by(&t, ADA, "third", T + 3);
        let tree = t.git(&["rev-parse", "HEAD^{tree}"]);
        let off = t.git(&["commit-tree", &tree, "-p", &third, "-m", "off"]);
        let mine_before = mine(&t.repo(), ALL, exact);
        assert!(mine_before.outside_scope(&second), "exact: {exact}");
        t.git(&["update-ref", "refs/heads/other", &off]);
        let current_before = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert!(current_before.outside_scope(&off), "exact: {exact}");
        make_unreadable(&t, &first);
        let store = mine(&t.repo(), ALL, exact);
        assert!(store.error().is_some(), "exact: {exact}");
        assert!(!store.outside_scope(&second), "exact: {exact}");
        let current = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert!(current.error().is_some(), "exact: {exact}");
        assert!(!current.outside_scope(&off), "exact: {exact}");
    }
}

/// A `branch.main.remote` that is not UTF-8 (written by hand): the current branch's graph
/// is read without a panic, its upstream treated as unset.
#[test]
fn current_branch_reads_a_branch_remote_that_is_not_utf8_as_unset() {
    use std::io::Write;
    for exact in [false, true] {
        let t = TestRepo::new();
        t.write("a.txt", b"a\n");
        let tip = t.commit("a");
        std::fs::OpenOptions::new()
            .append(true)
            .open(t.path().join(".git/config"))
            .unwrap()
            .write_all(b"[branch \"main\"]\n\tremote = o\xff\n\tmerge = refs/heads/main\n")
            .unwrap();
        let store = scoped(&t.repo(), GraphScope::CurrentBranch, ALL, exact);
        assert!(store.error().is_none(), "exact: {exact}");
        let rows = all_rows(&store);
        assert_eq!(rows.len(), 1, "exact: {exact}");
        assert_eq!(rows[0].oid, tip, "exact: {exact}");
    }
}

#[test]
fn every_other_worktree_has_a_label_on_its_head_and_a_detached_one_is_a_tip() {
    let t = TestRepo::new();
    let first = t.commit("first");
    t.commit("second");
    let parent = t.path().parent().unwrap().to_path_buf();
    let on_branch = parent.join("on-branch");
    let detached = parent.join("detached");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "side",
        on_branch.to_str().unwrap(),
        &first,
    ]);
    t.git(&[
        "worktree",
        "add",
        "-q",
        "--detach",
        detached.to_str().unwrap(),
        &first,
    ]);
    // A commit reachable only from the detached worktree's HEAD.
    t.git(&[
        "-C",
        detached.to_str().unwrap(),
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "only there",
    ]);
    let only = t.git(&["-C", detached.to_str().unwrap(), "rev-parse", "HEAD"]);

    let store = complete(&t.repo());
    let rows = all_rows(&store);
    let label = |name: &Path| RefLabel {
        name: name.to_str().unwrap().into(),
        kind: RefKind::Worktree,
    };
    let row = |oid: &str| rows.iter().find(|r| r.oid == oid).expect("commit drawn");
    assert_eq!(row(&only).refs, [label(&detached)]);
    assert_eq!(
        row(&first).refs,
        [
            RefLabel {
                name: "side".into(),
                kind: RefKind::Local
            },
            label(&on_branch),
        ]
    );
    // This tab's own worktree has no such label.
    assert!(
        rows.iter()
            .flat_map(|r| &r.refs)
            .all(|l| l.name != t.path().to_str().unwrap())
    );

    // From the linked tab, the main worktree is the other one.
    let store = complete(&Repo::open_isolated(&on_branch).unwrap());
    let rows = all_rows(&store);
    let main = t.git(&["rev-parse", "main"]);
    let top = rows.iter().find(|r| r.oid == main).unwrap();
    assert_eq!(
        top.refs,
        [
            RefLabel {
                name: "main".into(),
                kind: RefKind::Local
            },
            label(t.path()),
        ]
    );
}

/// A store of every commit in `scope` with priority branches `names`, streaming or
/// exact, for the person `email`, once its walk is complete.
fn prioritised(
    repo: &Repo,
    scope: GraphScope,
    email: Option<&str>,
    names: &[&str],
    exact: bool,
) -> GraphStore {
    let options = GraphOptions {
        limit: ALL,
        scope,
        email: email.map(String::from),
        priority: names.iter().map(|n| n.to_string()).collect(),
    };
    wait(if exact {
        GraphStore::start_exact(repo, options, |_| {})
    } else {
        GraphStore::start(repo, options, |_| {})
    })
}

/// Every row of a streaming store in `scope` with priority branches `names`.
fn with_priority(repo: &Repo, scope: GraphScope, names: &[&str]) -> Vec<GraphRow> {
    all_rows(&prioritised(repo, scope, None, names, false))
}

/// Every row of a store in `scope` with priority branches `names`, streaming or exact.
fn rows_with_priority(
    repo: &Repo,
    scope: GraphScope,
    names: &[&str],
    exact: bool,
) -> Vec<GraphRow> {
    all_rows(&prioritised(repo, scope, None, names, exact))
}

/// The lane of commit `oid` among `rows`.
fn lane_of(rows: &[GraphRow], oid: &str) -> u16 {
    rows.iter()
        .find(|r| r.oid == oid)
        .unwrap_or_else(|| panic!("{oid} has a row"))
        .lane
}

#[test]
fn main_keeps_the_left_lane_under_a_newer_feature() {
    let t = TestRepo::new();
    let a = t.commit_at("A", T + 1);
    let b = t.commit_at("B", T + 2);
    t.git(&["checkout", "-q", "-b", "feature"]);
    let f = t.commit_at("F", T + 3);
    let rows = with_priority(&t.repo(), GraphScope::All, &["main"]);
    assert_eq!(rows[0].oid, f);
    assert_eq!((lane_of(&rows, &a), lane_of(&rows, &b)), (0, 0));
    assert_eq!(lane_of(&rows, &f), 1);
    for row in rows.iter().filter(|r| r.oid != f) {
        assert_eq!(row.color, 0, "{}", row.summary);
    }
    let today = with_priority(&t.repo(), GraphScope::All, &[]);
    assert_eq!(lane_of(&today, &f), 0);
}

/// The commits of [`git_flow_history`].
struct Flow {
    a: String,
    m: String,
    d1: String,
    d2: String,
    r: String,
}

/// `main`: A ← M, M merging `release` (--no-ff); `develop`: A ← D1 ← D2; `release`:
/// D1 ← R. Commit times rise in the order A, D1, D2, R, M.
fn git_flow_history(t: &TestRepo) -> Flow {
    let a = t.commit_at("A", T + 1);
    t.git(&["checkout", "-q", "-b", "develop"]);
    let d1 = t.commit_at("D1", T + 2);
    let d2 = t.commit_at("D2", T + 3);
    t.git(&["checkout", "-q", "-b", "release", &d1]);
    let r = t.commit_at("R", T + 4);
    t.git(&["checkout", "-q", "main"]);
    t.git(&["merge", "-q", "--no-ff", "-m", "M", "release"]);
    let m = t.git(&["rev-parse", "HEAD"]);
    Flow { a, m, d1, d2, r }
}

#[test]
fn a_git_flow_history_reads_main_then_develop() {
    let t = TestRepo::new();
    let f = git_flow_history(&t);
    let rows = with_priority(&t.repo(), GraphScope::All, &["main", "develop"]);
    let lanes = |rows: &[GraphRow]| [&f.a, &f.m, &f.d1, &f.d2, &f.r].map(|oid| lane_of(rows, oid));
    let [a, m, d1, d2, r] = lanes(&rows);
    assert_eq!([a, m, d1, d2], [0, 0, 1, 1]);
    assert!(r >= 2, "R is in lane {r}");
    let rows = with_priority(&t.repo(), GraphScope::All, &["develop", "main"]);
    let [a, m, d1, d2, r] = lanes(&rows);
    assert_eq!([d2, d1, a, m], [0, 0, 0, 1]);
    assert!(r >= 2, "R is in lane {r}");
}

#[test]
fn a_name_with_no_branch_takes_no_lane() {
    let t = TestRepo::new();
    git_flow_history(&t);
    t.git(&["checkout", "-q", "-b", "feature", "develop"]);
    t.commit_at("F", T + 9);
    let repo = t.repo();
    assert!(
        with_priority(&repo, GraphScope::All, &["nope", "main"])
            == with_priority(&repo, GraphScope::All, &["main"])
    );
    assert!(
        with_priority(&repo, GraphScope::All, &["nope"])
            == with_priority(&repo, GraphScope::All, &[])
    );
}

/// `main`: A; `release/1.0`: A ← R0; `release/1.1`: A ← R1; `feature/x`: A ← F. Commit
/// times rise in that order. Returns A, R0, R1 and F.
fn release_history(t: &TestRepo) -> [String; 4] {
    let a = t.commit_at("A", T + 1);
    let on = |branch: &str, summary: &str, at: i64| {
        t.git(&["checkout", "-q", "-b", branch, &a]);
        t.commit_at(summary, at)
    };
    let r0 = on("release/1.0", "R0", T + 2);
    let r1 = on("release/1.1", "R1", T + 3);
    let f = on("feature/x", "F", T + 4);
    t.git(&["checkout", "-q", "main"]);
    [a, r0, r1, f]
}

#[test]
fn a_pattern_gives_each_branch_it_matches_a_lane_in_name_order() {
    let t = TestRepo::new();
    let [a, r0, r1, f] = release_history(&t);
    let repo = t.repo();
    for exact in [false, true] {
        let rows = rows_with_priority(&repo, GraphScope::All, &["main", "release/*"], exact);
        assert_eq!(
            [&a, &r0, &r1].map(|oid| lane_of(&rows, oid)),
            [0, 1, 2],
            "exact: {exact}"
        );
        assert!(lane_of(&rows, &f) >= 3);
        assert!(
            rows == rows_with_priority(
                &repo,
                GraphScope::All,
                &["main", "release/1.0", "release/1.1"],
                exact
            )
        );
    }
}

#[test]
fn a_name_before_a_pattern_keeps_its_own_place() {
    let t = TestRepo::new();
    let [a, r0, r1, _] = release_history(&t);
    let repo = t.repo();
    let rows = with_priority(
        &repo,
        GraphScope::All,
        &["main", "release/1.1", "release/*"],
    );
    assert_eq!([&a, &r1, &r0].map(|oid| lane_of(&rows, oid)), [0, 1, 2]);
    // A name after the pattern keeps its place too: the pattern leaves it out.
    let rows = with_priority(
        &repo,
        GraphScope::All,
        &["release/*", "main", "release/1.0"],
    );
    assert_eq!([&r1, &r0].map(|oid| lane_of(&rows, oid)), [0, 2]);
    assert!(
        rows == with_priority(
            &repo,
            GraphScope::All,
            &["release/1.1", "main", "release/1.0"]
        )
    );
    // A pattern that matches nothing takes no lane.
    assert!(
        with_priority(&repo, GraphScope::All, &["nope/*", "main"])
            == with_priority(&repo, GraphScope::All, &["main"])
    );
}

#[test]
fn two_priority_branches_at_one_commit_give_it_to_the_first() {
    let t = TestRepo::new();
    t.commit_at("A", T + 1);
    t.commit_at("B", T + 2);
    t.git(&["branch", "develop"]);
    for exact in [false, true] {
        let rows = rows_with_priority(&t.repo(), GraphScope::All, &["main", "develop"], exact);
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert_eq!(row.lane, 0, "{} exact: {exact}", row.summary);
            assert!(row.edges.iter().all(|e| e.from == 0 && e.to == 0));
        }
    }
}

#[test]
fn a_name_given_again_is_ignored() {
    let t = TestRepo::new();
    git_flow_history(&t);
    let repo = t.repo();
    for exact in [false, true] {
        let once = rows_with_priority(&repo, GraphScope::All, &["main", "develop"], exact);
        let again = ["main", "main", "develop", "main"];
        assert!(rows_with_priority(&repo, GraphScope::All, &again, exact) == once);
    }
}

#[test]
fn a_name_past_the_sixteenth_is_ignored() {
    // Fifteen names with no branch, then develop (the 16th: it takes a line) and main.
    let t = TestRepo::new();
    let f = git_flow_history(&t);
    let repo = t.repo();
    let missing: Vec<String> = (1..=15).map(|i| format!("nope{i}")).collect();
    let mut names: Vec<&str> = missing.iter().map(String::as_str).collect();
    names.extend(["develop", "main"]);
    for exact in [false, true] {
        let rows = rows_with_priority(&repo, GraphScope::All, &names, exact);
        assert!(rows == rows_with_priority(&repo, GraphScope::All, &["develop"], exact));
        assert_eq!(lane_of(&rows, &f.d2), 0, "exact: {exact}");
        assert!(lane_of(&rows, &f.m) >= 1, "exact: {exact}");
    }
}

#[test]
fn commits_fetched_on_the_upstream_are_on_the_branchs_line() {
    let t = TestRepo::new();
    t.commit_at("A", T + 1);
    let b = t.commit_at("B", T + 2);
    t.git(&["checkout", "-q", "--detach", &b]);
    let c = t.commit_at("C", T + 3);
    let d = t.commit_at("D", T + 4);
    // Newer than the fetched commits: without priority it would take lane 0.
    t.git(&["checkout", "-q", "-b", "elsewhere", &b]);
    let e = t.commit_at("E", T + 5);
    t.git(&["update-ref", "refs/remotes/origin/main", &d]);
    t.git(&[
        "config",
        "remote.origin.url",
        "https://example.invalid/repo.git",
    ]);
    t.git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
    t.git(&["config", "branch.main.remote", "origin"]);
    t.git(&["config", "branch.main.merge", "refs/heads/main"]);
    for exact in [false, true] {
        let rows = rows_with_priority(&t.repo(), GraphScope::All, &["main"], exact);
        for oid in [&b, &c, &d] {
            assert_eq!(lane_of(&rows, oid), 0, "exact: {exact}");
        }
        assert!(lane_of(&rows, &e) >= 1, "exact: {exact}");
    }
}

#[test]
fn a_diverged_upstream_keeps_its_own_commits_out_of_the_lane() {
    let t = TestRepo::new();
    let b = t.commit_at("B", T + 1);
    let l = t.commit_at("L", T + 2);
    t.git(&["checkout", "-q", "--detach", &b]);
    let u = t.commit_at("U", T + 3);
    t.git(&["checkout", "-q", "main"]);
    t.git(&["update-ref", "refs/remotes/origin/main", &u]);
    t.git(&[
        "config",
        "remote.origin.url",
        "https://example.invalid/repo.git",
    ]);
    t.git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
    t.git(&["config", "branch.main.remote", "origin"]);
    t.git(&["config", "branch.main.merge", "refs/heads/main"]);
    for exact in [false, true] {
        let rows = rows_with_priority(&t.repo(), GraphScope::All, &["main"], exact);
        assert_eq!(
            (lane_of(&rows, &l), lane_of(&rows, &b)),
            (0, 0),
            "exact: {exact}"
        );
        assert!(lane_of(&rows, &u) >= 1, "exact: {exact}");
    }
}

#[test]
fn an_upstream_too_far_ahead_to_compare_quickly_leaves_the_line_at_the_tip() {
    // main at B; origin/main 1,001 commits past B, more than the comparison may read.
    let t = TestRepo::new();
    let b = t.commit_at("B", T + 1);
    let mut script = String::new();
    for i in 1..=1001 {
        let from = if i == 1 {
            format!("from {b}\n")
        } else {
            String::new()
        };
        let message = format!("U{i}");
        script.push_str(&format!(
            "commit refs/remotes/origin/main\ncommitter Test <test@example.com> {} +0000\n\
             data {}\n{message}\n{from}\n",
            T + 1 + i,
            message.len(),
        ));
    }
    t.git_with_stdin(&["fast-import", "--quiet"], script.as_bytes());
    t.git(&[
        "config",
        "remote.origin.url",
        "https://example.invalid/repo.git",
    ]);
    t.git(&[
        "config",
        "remote.origin.fetch",
        "+refs/heads/*:refs/remotes/origin/*",
    ]);
    t.git(&["config", "branch.main.remote", "origin"]);
    t.git(&["config", "branch.main.merge", "refs/heads/main"]);
    for exact in [false, true] {
        let rows = rows_with_priority(&t.repo(), GraphScope::All, &["main"], exact);
        assert_eq!(rows.len(), 1002);
        assert_eq!(lane_of(&rows, &b), 0, "exact: {exact}");
        // The fetched commits are ordinary: right of main's lane.
        assert!(rows[0].lane >= 1, "lane {} exact: {exact}", rows[0].lane);
    }
}

#[test]
fn current_branch_keeps_priority_lanes_for_lines_it_only_passes() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let a = t.commit_at("A", T + 1);
        t.git(&["checkout", "-q", "-b", "develop"]);
        let d1 = t.commit_at("D1", T + 2);
        t.commit_at("D2", T + 3);
        t.commit_at("D3", T + 4);
        t.git(&["checkout", "-q", "-b", "feature", &d1]);
        let f = t.commit_at("F", T + 5);
        let store = prioritised(
            &t.repo(),
            GraphScope::CurrentBranch,
            None,
            &["main", "develop"],
            exact,
        );
        let rows = all_rows(&store);
        let shown: Vec<&str> = rows.iter().map(|r| r.oid.as_str()).collect();
        assert_eq!(shown, [&f, &d1, &a], "exact: {exact}");
        let lanes: Vec<u16> = rows.iter().map(|r| r.lane).collect();
        assert_eq!(lanes, [2, 1, 0], "exact: {exact}");
    }
}

/// `main`: A; `develop`: A ← D1 ← … ← D`n`; `feature`: D1 ← F, checked out. Returns
/// A, D1, F and the develop commits from D1 up.
fn passed_develop(t: &TestRepo, n: i64) -> (String, String, String, Vec<String>) {
    let a = t.commit_at("A", T + 1);
    t.git(&["checkout", "-q", "-b", "develop"]);
    let develop: Vec<String> = (1..=n)
        .map(|i| t.commit_at(&format!("D{i}"), T + 1 + i))
        .collect();
    t.git(&["checkout", "-q", "-b", "feature", &develop[0]]);
    let f = t.commit_at("F", T + 100);
    (a, develop[0].clone(), f, develop)
}

#[test]
fn a_line_whose_way_down_cannot_be_read_ends_there() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let (a, d1, f, develop) = passed_develop(&t, 3);
        make_unreadable(&t, &develop[1]);
        let store = prioritised(
            &t.repo(),
            GraphScope::CurrentBranch,
            None,
            &["main", "develop"],
            exact,
        );
        assert!(store.error().is_none(), "exact: {exact}");
        let rows = all_rows(&store);
        let shown: Vec<(&str, u16)> = rows.iter().map(|r| (r.oid.as_str(), r.lane)).collect();
        // D1 is not known to be on develop's line: an ordinary commit, under F.
        let expected = [(f.as_str(), 2), (d1.as_str(), 2), (a.as_str(), 0)];
        assert_eq!(shown, expected, "exact: {exact}");
    }
}

#[test]
fn a_commit_further_than_the_limit_below_its_tip_is_ordinary() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let (a, d1, f, _) = passed_develop(&t, 5);
        let options = GraphOptions {
            limit: 3,
            scope: GraphScope::CurrentBranch,
            email: None,
            priority: vec!["main".into(), "develop".into()],
        };
        let store = wait(if exact {
            GraphStore::start_exact(&t.repo(), options, |_| {})
        } else {
            GraphStore::start(&t.repo(), options, |_| {})
        });
        let rows = all_rows(&store);
        let shown: Vec<(&str, u16)> = rows.iter().map(|r| (r.oid.as_str(), r.lane)).collect();
        // D1 is four first-parent steps below develop's tip, past the limit of 3.
        let expected = [(f.as_str(), 2), (d1.as_str(), 2), (a.as_str(), 0)];
        assert_eq!(shown, expected, "exact: {exact}");
    }
}

#[test]
fn a_line_commit_placed_before_its_cursor_reaches_it_is_ordinary_in_the_streaming_walk_only() {
    // main: A0 ← A; develop: A ← D1 ← D2 ← D3, D2 dated older than D1 and A; feature:
    // D1 ← F, checked out. In `CurrentBranch` develop's cursor waits at D2 for the walk to
    // reach its time, and the walk places D1 (and takes A) first; the cursor then skips D1
    // and hands its line on to A. So the streaming walk shows D1 as ordinary, under F. The
    // exact walk follows every line before it places a row, so D1 is in develop's lane.
    // The walk's own commits are in time order, so the app shows the streaming rows.
    let t = TestRepo::new();
    let a0 = t.commit_at("A0", T + 1);
    let a = t.commit_at("A", T + 3);
    t.git(&["checkout", "-q", "-b", "develop"]);
    let d1 = t.commit_at("D1", T + 5);
    t.commit_at("D2", T + 2);
    t.commit_at("D3", T + 10);
    t.git(&["checkout", "-q", "-b", "feature", &d1]);
    let f = t.commit_at("F", T + 20);
    let names = &["main", "develop"];
    let streaming = prioritised(&t.repo(), GraphScope::CurrentBranch, None, names, false);
    assert!(!streaming.needs_exact());
    let exact = prioritised(&t.repo(), GraphScope::CurrentBranch, None, names, true);
    let shown = |store: &GraphStore| -> Vec<(String, u16)> {
        all_rows(store)
            .into_iter()
            .map(|r| (r.oid, r.lane))
            .collect()
    };
    let rows = |lane_of_d1: u16| {
        vec![
            (f.clone(), 2),
            (d1.clone(), lane_of_d1),
            (a.clone(), 0),
            (a0.clone(), 0),
        ]
    };
    assert_eq!(shown(&streaming), rows(2));
    assert_eq!(shown(&exact), rows(1));
}

#[test]
fn mine_carries_a_line_through_other_peoples_commits() {
    for exact in [false, true] {
        let t = TestRepo::new();
        let a = commit_by(&t, ADA, "A", T + 1);
        commit_by(&t, BOB, "B", T + 2);
        let c = commit_by(&t, ADA, "C", T + 3);
        // A newer branch of mine off A: without priority it would take lane 0.
        t.git(&["checkout", "-q", "-b", "feature", &a]);
        let g = commit_by(&t, ADA, "G", T + 4);
        let store = prioritised(&t.repo(), GraphScope::Mine, Some(ADA.1), &["main"], exact);
        let rows = all_rows(&store);
        let shown: Vec<(&str, u16)> = rows.iter().map(|r| (r.oid.as_str(), r.lane)).collect();
        let expected = [(g.as_str(), 1), (c.as_str(), 0), (a.as_str(), 0)];
        assert_eq!(shown, expected, "exact: {exact}");
    }
}

#[test]
fn mine_keeps_a_line_commit_in_its_lane_under_a_merge_whose_first_parent_is_hidden() {
    for exact in [false, true] {
        // main: A0 ← A ← B (Bob) ← M, M merging feature: A0 ← F. Only B is not Ada's.
        let t = TestRepo::new();
        let a0 = commit_by(&t, ADA, "A0", T + 1);
        t.git(&["checkout", "-q", "-b", "feature"]);
        let f = commit_by(&t, ADA, "F", T + 2);
        t.git(&["checkout", "-q", "main"]);
        let a = commit_by(&t, ADA, "A", T + 3);
        commit_by(&t, BOB, "B", T + 4);
        t.git(&["merge", "-q", "--no-ff", "--no-commit", "feature"]);
        let m = commit_by(&t, ADA, "M", T + 5);
        let store = prioritised(&t.repo(), GraphScope::Mine, Some(ADA.1), &["main"], exact);
        let rows = all_rows(&store);
        let lanes = [&m, &a, &a0].map(|oid| lane_of(&rows, oid));
        assert_eq!(lanes, [0, 0, 0], "exact: {exact}");
        assert!(lane_of(&rows, &f) >= 1, "exact: {exact}");
        assert_lines_join_only_parents(&store, t.path(), ADA.1);
    }
}

#[test]
fn the_exact_walk_gives_the_same_priority_rows() {
    let t = TestRepo::new();
    git_flow_history(&t);
    let names = ["main", "develop"];
    let streaming = all_rows(&prioritised(
        &t.repo(),
        GraphScope::All,
        None,
        &names,
        false,
    ));
    let exact = all_rows(&prioritised(&t.repo(), GraphScope::All, None, &names, true));
    assert_eq!(streaming.len(), 5);
    assert!(streaming == exact);
}

/// The two local branches of `dir` with the most first-parent commits, the most first.
fn longest_branches(dir: &Path) -> [String; 2] {
    let git = |args: &[&str]| {
        let out = crate::common::git_output(dir, args);
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let names = git(&["for-each-ref", "--format=%(refname:short)", "refs/heads"]);
    let mut counted: Vec<(u32, String)> = names
        .lines()
        .map(|name| {
            let count = git(&["rev-list", "--first-parent", "--count", name]);
            (count.trim().parse().unwrap(), name.to_string())
        })
        .collect();
    counted.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    [counted[0].1.clone(), counted[1].1.clone()]
}

#[test]
fn every_line_still_ends_at_its_parent_with_priority_branches() {
    let dir = history();
    let [first, second] = longest_branches(dir);
    let names = [first.as_str(), second.as_str()];
    for exact in [false, true] {
        let store = prioritised(
            &Repo::open_isolated(dir).unwrap(),
            GraphScope::All,
            None,
            &names,
            exact,
        );
        assert!(!store.needs_exact());
        assert!(store.error().is_none());
        assert_lines_reach_parents(&store, dir);
        let rows = all_rows(&store);
        let tip = git_rev(dir, &first);
        assert_eq!(lane_of(&rows, &tip), 0, "exact: {exact}");
    }
}

/// The commit `name` points at in `dir`.
fn git_rev(dir: &Path, name: &str) -> String {
    let out = crate::common::git_output(dir, &["rev-parse", name]);
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn a_capped_search_stops_at_its_most_matches_and_says_where() {
    let repo = TestRepo::new();
    for m in ["needle a", "hay", "needle b", "needle c"] {
        repo.git(&["commit", "-q", "--allow-empty", "-m", m]);
    }
    let store = complete(&repo.repo());
    let all = store.search("needle");
    assert_eq!(all.len(), 3);
    let capped = store.search_capped("needle", 2);
    assert_eq!(capped.rows, all[..2]);
    assert!(capped.capped);
    assert_eq!(capped.searched, all[1] + 1);
    let whole = store.search_capped("needle", 3);
    assert_eq!((whole.rows, whole.capped, whole.searched), (all, false, 4));
    assert!(
        !store.search_capped("", 1).capped,
        "an empty query matches nothing"
    );
}

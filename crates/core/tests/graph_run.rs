//! Which commits a run of the graph takes: first parents read from the repository, rows
//! from the graph store, on real repositories.

mod common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::TestRepo;
use memegit_core::Repo;
use memegit_core::graph::{GraphOptions, GraphScope, GraphStore, MAX_RUN, REACH, Run, RunTo, run};

/// A limit above every history these tests walk.
const ALL: u32 = 100_000;

/// A commit time Git takes as seconds since the Unix epoch: the tests add to it.
const T0: i64 = 1_700_000_000;

/// Waits until `store`'s walk is complete.
fn wait(store: GraphStore) -> GraphStore {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !store.len().complete {
        assert!(Instant::now() < deadline, "graph walk did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    store
}

/// A store on `repo` in scope `All`, once its walk is complete.
fn complete(repo: &Repo) -> GraphStore {
    wait(GraphStore::start(repo, GraphOptions::all(ALL), |_| {}))
}

/// A test repository, its commits by subject, and a complete store on it.
struct Graph {
    t: TestRepo,
    ids: HashMap<String, String>,
    store: GraphStore,
}

impl Graph {
    fn new(t: TestRepo, ids: HashMap<String, String>) -> Self {
        let store = complete(&t.repo());
        Graph { t, ids, store }
    }

    fn id(&self, subject: &str) -> String {
        self.ids[subject].clone()
    }

    fn run(&self, anchor: &str, to: RunTo) -> Run {
        run(&self.t.repo(), &self.store, &self.id(anchor), &to).unwrap()
    }

    fn row(&self, subject: &str) -> RunTo {
        RunTo::Row(self.id(subject))
    }

    /// The subjects of the rows, top to bottom.
    fn rows(&self) -> Vec<String> {
        let known = self.store.len().known;
        self.store
            .rows(0, known)
            .into_iter()
            .map(|r| r.summary)
            .collect()
    }
}

/// The subjects of a run's commits, newest first.
fn subjects(run: &Run) -> Vec<&str> {
    run.commits.iter().map(|c| c.summary.as_str()).collect()
}

/// Linear `a b c d e`, `e` the newest.
fn linear() -> Graph {
    let t = TestRepo::new();
    let mut ids = HashMap::new();
    for (i, s) in ["a", "b", "c", "d", "e"].into_iter().enumerate() {
        ids.insert(s.to_string(), t.commit_at(s, T0 + 1_000 + i as i64 * 1_000));
    }
    Graph::new(t, ids)
}

/// `main`: `a m1 m2`; `topic` from `a`: `t1 t2`; rows `m2 t2 m1 t1 a`.
fn two_lines() -> Graph {
    let t = TestRepo::new();
    let mut ids = HashMap::new();
    ids.insert("a".to_string(), t.commit_at("a", T0 + 1_000));
    t.git(&["checkout", "-q", "-b", "topic"]);
    ids.insert("t1".to_string(), t.commit_at("t1", T0 + 2_000));
    t.git(&["checkout", "-q", "main"]);
    ids.insert("m1".to_string(), t.commit_at("m1", T0 + 3_000));
    t.git(&["checkout", "-q", "topic"]);
    ids.insert("t2".to_string(), t.commit_at("t2", T0 + 4_000));
    t.git(&["checkout", "-q", "main"]);
    ids.insert("m2".to_string(), t.commit_at("m2", T0 + 5_000));
    let g = Graph::new(t, ids);
    assert_eq!(g.rows(), ["m2", "t2", "m1", "t1", "a"]);
    g
}

#[test]
fn a_run_down_takes_first_parents_to_the_target_row() {
    let g = linear();
    let run = g.run("d", g.row("b"));
    assert_eq!(subjects(&run), ["d", "c", "b"]);
    assert!(!run.capped);
    for c in &run.commits {
        assert_eq!(Some(c.row), g.store.index_of(&c.oid), "{}", c.summary);
        assert_eq!(c.oid, g.id(&c.summary));
        assert_eq!(c.author, "Test");
        assert!(!c.is_merge);
    }
    assert_eq!(run.commits[0].time, T0 + 4_000);
}

#[test]
fn rows_of_another_line_between_are_not_taken() {
    let g = two_lines();
    assert_eq!(subjects(&g.run("m2", g.row("a"))), ["m2", "m1", "a"]);
}

#[test]
fn a_run_down_stops_at_the_last_first_parent_above_the_target() {
    let g = two_lines();
    assert_eq!(subjects(&g.run("m2", g.row("t1"))), ["m2", "m1"]);
}

#[test]
fn a_run_up_to_a_descendant_follows_its_first_parents() {
    let g = two_lines();
    assert_eq!(subjects(&g.run("a", g.row("t2"))), ["t2", "t1", "a"]);
    assert_eq!(subjects(&g.run("a", g.row("m2"))), ["m2", "m1", "a"]);
}

#[test]
fn a_run_up_past_another_line_climbs_the_anchors_own_line() {
    let g = two_lines();
    assert_eq!(subjects(&g.run("t1", g.row("m2"))), ["t2", "t1"]);
    assert_eq!(subjects(&g.run("t1", g.row("m1"))), ["t1"]);
}

/// `a` with two children, `m1` on `main` and `t1` on `topic`, each with one child (`m2`,
/// `t2`), at the times given, and an unrelated root `u` newest of all; the graph with the
/// priority branches `priority`.
fn fork(t1: i64, m1: i64, t2: i64, m2: i64, priority: &[&str]) -> Graph {
    let t = TestRepo::new();
    let mut ids = HashMap::new();
    ids.insert("a".to_string(), t.commit_at("a", T0 + 1_000));
    t.git(&["checkout", "-q", "-b", "topic"]);
    ids.insert("t1".to_string(), t.commit_at("t1", T0 + t1));
    t.git(&["checkout", "-q", "main"]);
    ids.insert("m1".to_string(), t.commit_at("m1", T0 + m1));
    t.git(&["checkout", "-q", "topic"]);
    ids.insert("t2".to_string(), t.commit_at("t2", T0 + t2));
    t.git(&["checkout", "-q", "main"]);
    ids.insert("m2".to_string(), t.commit_at("m2", T0 + m2));
    t.git(&["checkout", "-q", "--orphan", "other"]);
    ids.insert("u".to_string(), t.commit_at("u", T0 + 6_000));
    let options = GraphOptions {
        limit: ALL,
        scope: GraphScope::All,
        email: None,
        priority: priority.iter().map(|p| p.to_string()).collect(),
    };
    let store = wait(GraphStore::start(&t.repo(), options, |_| {}));
    Graph { t, ids, store }
}

/// Each row's colour, by subject.
fn colours(g: &Graph) -> HashMap<String, u16> {
    g.store
        .rows(0, g.store.len().known)
        .into_iter()
        .map(|r| (r.summary, r.color))
        .collect()
}

/// The climb from `a` toward `u` (which `a`'s first parents never reach) takes the child
/// of `a`'s colour, `want`, and its child, each commit the first parent of the one above.
fn assert_climb_takes(g: &Graph, want: &str) {
    let colours = colours(g);
    assert_ne!(
        colours["m1"], colours["t1"],
        "the two children are on two lines"
    );
    assert_eq!(colours[want], colours["a"], "{want} has a's colour");
    let run = g.run("a", g.row("u"));
    let names = subjects(&run);
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!(&names[1..], [want, "a"], "{names:?}");
    for pair in run.commits.windows(2) {
        let parent = g.t.git(&["rev-parse", &format!("{}^", pair[0].oid)]);
        assert_eq!(
            parent, pair[1].oid,
            "{} has {} as first parent",
            pair[0].summary, pair[1].summary
        );
    }
}

#[test]
fn at_a_fork_the_climb_keeps_the_anchors_colour() {
    // The child of `a`'s colour (`m1`) is the farther one; the nearer (`t1`) is not.
    let g = fork(2_000, 3_000, 4_000, 5_000, &[]);
    assert_eq!(g.rows(), ["u", "m2", "t2", "m1", "t1", "a"]);
    assert_climb_takes(&g, "m1");
}

#[test]
fn at_a_fork_the_climb_keeps_the_anchors_colour_when_it_is_the_nearer_child() {
    // The child of `a`'s colour (`m1`) is the nearer one; the farther (`t1`) is not. With
    // no priority branch `a` takes its farther child's colour, whichever that is; `main` as
    // the priority branch keeps `main`'s line, `a` with it, in one lane and colour.
    let g = fork(3_000, 2_000, 4_000, 5_000, &["main"]);
    assert_eq!(g.rows(), ["u", "m2", "t2", "t1", "m1", "a"]);
    assert_climb_takes(&g, "m1");
}

#[test]
fn a_target_past_the_reach_is_taken_as_the_row_at_that_distance() {
    // `main` has a commit every 35th row among a long line of `other`, whose first commit
    // is `main`'s root: within `REACH` rows of `main`'s tip lie far fewer than 200 of
    // `main`'s commits, and its root lies beyond.
    const N: usize = REACH as usize + 300;
    let t = TestRepo::new();
    let mut stream = String::new();
    let (mut main, mut other) = (None::<usize>, None::<usize>);
    for i in 0..N {
        let on_main = i % 35 == 0;
        let (branch, prev) = if on_main {
            ("main", main)
        } else {
            ("other", other.or(main))
        };
        let mark = i + 1;
        let msg = format!("c{i}");
        stream += &format!(
            "commit refs/heads/{branch}\nmark :{mark}\ncommitter Test <test@example.com> {} +0000\ndata {}\n{msg}\n",
            T0 + i as i64,
            msg.len()
        );
        if let Some(prev) = prev {
            stream += &format!("from :{prev}\n");
        }
        stream += "\n";
        if on_main {
            main = Some(mark);
        } else {
            other = Some(mark);
        }
    }
    t.git_with_stdin(&["fast-import", "--quiet"], stream.as_bytes());
    let store = complete(&t.repo());
    assert_eq!(store.len().known as usize, N);
    let line: Vec<String> = t
        .git(&["rev-list", "main"])
        .lines()
        .map(String::from)
        .collect();
    let (tip, root) = (&line[0], &line[line.len() - 1]);
    let tip_row = store.index_of(tip).unwrap();
    let edge = tip_row + REACH;
    assert!(
        store.index_of(root).unwrap() > edge,
        "the root is beyond reach"
    );
    let within: Vec<&String> = line
        .iter()
        .take_while(|id| store.index_of(id).unwrap() <= edge)
        .collect();
    assert!(
        within.len() < MAX_RUN,
        "{} of main's commits within reach",
        within.len()
    );

    let got = run(&t.repo(), &store, tip, &RunTo::Row(root.clone())).unwrap();
    let ids: Vec<&String> = got.commits.iter().map(|c| &c.oid).collect();
    assert_eq!(ids, within, "main's commits up to the row at that distance");
    assert!(!got.capped, "a run stopped by the reach is not capped");
}

#[test]
fn a_merge_continues_by_its_first_parent() {
    let t = TestRepo::new();
    let mut ids = HashMap::new();
    ids.insert("a".to_string(), t.commit_at("a", T0 + 1_000));
    t.git(&["checkout", "-q", "-b", "topic"]);
    ids.insert("x".to_string(), t.commit_at("x", T0 + 3_000));
    t.git(&["checkout", "-q", "main"]);
    ids.insert("b".to_string(), t.commit_at("b", T0 + 2_000));
    t.git(&["merge", "-q", "--no-ff", "-m", "M", "topic"]);
    ids.insert("M".to_string(), t.git(&["rev-parse", "HEAD"]));
    let g = Graph::new(t, ids);
    assert_eq!(g.rows(), ["M", "x", "b", "a"]);

    let run = g.run("M", g.row("a"));
    assert_eq!(subjects(&run), ["M", "b", "a"]);
    assert!(run.commits[0].is_merge);
    assert!(!run.commits[1].is_merge);
}

#[test]
fn one_step_older_and_newer() {
    let g = linear();
    assert_eq!(subjects(&g.run("c", RunTo::Older(g.id("c")))), ["c", "b"]);
    assert_eq!(
        subjects(&g.run("c", RunTo::Older(g.id("b")))),
        ["c", "b", "a"]
    );
    assert_eq!(
        subjects(&g.run("c", RunTo::Older(g.id("a")))),
        ["c", "b", "a"]
    );
    assert_eq!(subjects(&g.run("c", RunTo::Newer(g.id("c")))), ["d", "c"]);
    assert_eq!(
        subjects(&g.run("c", RunTo::Newer(g.id("e")))),
        ["e", "d", "c"]
    );
}

#[test]
fn a_hidden_first_parent_ends_the_run() {
    const ADA: (&str, &str) = ("Ada", "ada@example.com");
    const BOB: (&str, &str) = ("Bob", "bob@example.com");
    let t = TestRepo::new();
    let commit_by = |who: (&str, &str), msg: &str, seconds: i64| {
        t.git(&["config", "user.name", who.0]);
        t.git(&["config", "user.email", who.1]);
        t.commit_at(msg, T0 + seconds)
    };
    let a = commit_by(ADA, "a", 1_000);
    commit_by(BOB, "b", 2_000);
    let c = commit_by(ADA, "c", 3_000);
    let options = GraphOptions {
        limit: ALL,
        scope: GraphScope::Mine,
        email: Some(ADA.1.into()),
        priority: Vec::new(),
    };
    let store = wait(GraphStore::start(&t.repo(), options, |_| {}));
    assert_eq!(store.len().known, 2);

    let got = run(&t.repo(), &store, &c, &RunTo::Row(a)).unwrap();
    assert_eq!(subjects(&got), ["c"]);
}

#[test]
fn the_run_is_capped_at_200_commits() {
    let t = TestRepo::new();
    let mut ids = HashMap::new();
    for i in 0..250 {
        let s = format!("c{i}");
        ids.insert(s.clone(), t.commit_at(&s, T0 + i * 10));
    }
    let g = Graph::new(t, ids);
    let run = g.run("c249", g.row("c0"));
    assert_eq!(run.commits.len(), MAX_RUN);
    assert_eq!(run.commits[0].summary, "c249");
    assert_eq!(run.commits[MAX_RUN - 1].summary, "c50");
    assert!(run.capped);
}

#[test]
fn ids_that_are_not_full_ids_are_refused_and_unknown_ones_give_no_run() {
    let g = linear();
    let repo = g.t.repo();
    let d = g.id("d");
    assert!(run(&repo, &g.store, "HEAD", &RunTo::Row(d.clone())).is_err());
    assert!(run(&repo, &g.store, &d, &RunTo::Row("HEAD".into())).is_err());
    assert!(run(&repo, &g.store, &d[..10], &RunTo::Older(d.clone())).is_err());

    let nothing = "0123456789abcdef0123456789abcdef01234567";
    let none = run(&repo, &g.store, nothing, &RunTo::Row(d.clone())).unwrap();
    assert!(none.commits.is_empty());
    assert!(!none.capped);

    let alone = run(&repo, &g.store, &d, &RunTo::Row(nothing.into())).unwrap();
    assert_eq!(subjects(&alone), ["d"]);
    // One step from an id with no row: the anchor alone, no run.
    assert_eq!(
        subjects(&run(&repo, &g.store, &d, &RunTo::Newer(nothing.into())).unwrap()),
        ["d"]
    );
    assert_eq!(
        subjects(&run(&repo, &g.store, &d, &RunTo::Older(nothing.into())).unwrap()),
        ["d"]
    );
}

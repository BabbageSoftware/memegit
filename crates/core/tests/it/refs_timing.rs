//! How long the references read takes: on the benchmark fixtures, and on a repository with
//! 200 branches and 20 linked worktrees. Ignored by default (it measures, it asserts
//! nothing); run with
//! `cargo test -p perseus-core --release --test it refs_timing -- --ignored --nocapture`.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::common::TestRepo;
use perseus_core::Repo;
use perseus_core::read::refs;

/// The median of `runs` reads of `repo`'s references, after one warm-up read.
fn median(repo: &Repo, runs: usize) -> Duration {
    refs::list(repo).expect("read refs");
    let mut times: Vec<Duration> = (0..runs)
        .map(|_| {
            let start = Instant::now();
            refs::list(repo).expect("read refs");
            start.elapsed()
        })
        .collect();
    times.sort();
    times[runs / 2]
}

#[test]
#[ignore = "measures; run on demand with --ignored --nocapture"]
fn references_read_timing() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures");
    for name in ["history", "tree"] {
        match Repo::open_isolated(&fixtures.join(name)) {
            Ok(repo) => println!("refs read {name}: median {:?}", median(&repo, 21)),
            Err(e) => println!("refs read {name}: not measured ({})", e.message),
        }
    }

    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    for i in 0..200 {
        t.git(&["branch", &format!("branch-{i:03}")]);
    }
    println!(
        "refs read 200 branches, no worktree: median {:?}",
        median(&t.repo(), 21)
    );
    let parent = t.path().parent().unwrap().to_path_buf();
    for i in 0..20 {
        let folder = parent.join(format!("wt-{i:02}"));
        t.git(&[
            "worktree",
            "add",
            "-q",
            "-b",
            &format!("wt-branch-{i:02}"),
            folder.to_str().unwrap(),
        ]);
    }
    println!(
        "refs read 200 branches, 20 worktrees: median {:?}",
        median(&t.repo(), 21)
    );
    for i in 0..10 {
        let name = format!("remote-{i:02}");
        t.git(&[
            "remote",
            "add",
            &name,
            &format!("https://github.com/owner/repo-{i}.git"),
        ]);
        if i % 2 == 0 {
            t.git(&[
                "config",
                &format!("remote.{name}.pushurl"),
                &format!("git@github.com:owner/repo-{i}.git"),
            ]);
        }
    }
    println!(
        "refs read 200 branches, 20 worktrees, 10 remotes: median {:?}",
        median(&t.repo(), 21)
    );
    // Half the branches track a remote's branch, a few a local one: each is validated.
    let mut upstreams = String::new();
    for i in 0..100 {
        let remote = if i % 10 == 9 {
            ".".to_string()
        } else {
            format!("remote-{:02}", i % 10)
        };
        upstreams.push_str(&format!(
            "[branch \"branch-{i:03}\"]\n\tremote = {remote}\n\tmerge = refs/heads/main\n"
        ));
    }
    let config = t.path().join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&upstreams);
    std::fs::write(&config, text).unwrap();
    println!(
        "refs read 200 branches, 20 worktrees, 10 remotes, 100 upstreams: median {:?}",
        median(&t.repo(), 21)
    );
}

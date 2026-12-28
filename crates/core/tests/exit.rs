//! The exit hook ends `git` children that are still running. A file of its own: the
//! hook's function ends every registered child of this test process.
//!
//! Unix only: the hook's process ids are a POSIX shell's, checked with `ps`.

#![cfg(unix)]

mod common;

use std::process::Command;
use std::time::{Duration, Instant};

use common::TestRepo;
use perseus_core::platform;

/// True while a process with `pid` exists and is not a zombie.
fn alive(pid: &str) -> bool {
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let stat = String::from_utf8_lossy(&out.stdout);
    out.status.success() && !stat.trim().is_empty() && !stat.trim().starts_with('Z')
}

#[tokio::test]
async fn the_exit_hook_ends_a_running_git_child_and_everything_it_started() {
    let repo = TestRepo::new();
    let pids = repo.path().join("pids");
    repo.hook(
        "pre-commit",
        &format!(
            "#!/bin/sh\nsleep 60 &\necho \"$$ $!\" > '{}'\nsleep 60\n",
            pids.display()
        ),
    );
    let (writer, _oplog) = repo.writer();
    let writer = std::sync::Arc::new(writer);
    let running = {
        let writer = writer.clone();
        tokio::spawn(async move { writer.commit("held", false).await })
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let hook_pids = loop {
        if let Ok(text) = std::fs::read_to_string(&pids)
            && text.ends_with('\n')
        {
            break text;
        }
        assert!(Instant::now() < deadline, "the hook never started");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };

    let ended_at = Instant::now();
    platform::end_children_at_exit();
    for pid in hook_pids.split_whitespace() {
        while alive(pid) && ended_at.elapsed() < Duration::from_secs(2) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!alive(pid), "process {pid} outlived the exit hook");
    }
    // The commit was ended, not finished.
    let result = tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("the commit returned")
        .unwrap();
    assert!(result.is_err(), "{result:?}");
    assert_eq!(repo.git(&["rev-list", "--all", "--count"]), "0");
}

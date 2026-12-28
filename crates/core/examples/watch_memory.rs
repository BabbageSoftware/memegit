//! Resident memory of watching the 50,000-file fixture: measured before and after
//! `watch::watch` on `target/fixtures/tree`, with no other work in the process.
//!
//! Run with `cargo run --release -p perseus-core --example watch_memory`.

use std::time::Duration;

use perseus_core::{Repo, watch};

/// This process's resident memory in KiB, as `ps` reports it.
fn resident_kib() -> u64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("run ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("ps prints a number")
}

fn main() {
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/fixtures/tree");
    let repo = Repo::open(&fixture).expect("open target/fixtures/tree (run `npm run fixtures`)");
    std::thread::sleep(Duration::from_millis(500));
    let before = resident_kib();
    let watcher = watch::watch(&repo, |scopes| println!("changed: {scopes:?}")).expect("watch");
    std::thread::sleep(Duration::from_secs(3));
    let after = resident_kib();
    drop(watcher);
    println!(
        "resident before watch: {before} KiB; while watching: {after} KiB; cost: {} KiB",
        after.saturating_sub(before)
    );
}

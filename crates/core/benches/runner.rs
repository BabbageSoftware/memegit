//! What `GitRunner::run` adds to one Git process: `git --version` through the runner
//! (environment, prompt set-up, the operation log and its redaction) against a bare
//! `Command::output()` of the same program with the same environment. The two are run in
//! turn, [`RUNS`] of each after [`WARMUP`] of each, so a change in the machine's load
//! falls on both; the medians and their difference are printed.
//!
//! Git runs with no configuration (`GIT_CONFIG_GLOBAL=/dev/null`, `GIT_CONFIG_NOSYSTEM=1`)
//! and a `HOME` of its own, in a temporary folder; `git --version` reads no repository.
//!
//! No threshold is decided for it yet: `--gate` is accepted and it exits 0.
//!
//! `cargo bench -p perseus-core --bench runner`

use std::collections::HashMap;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use perseus_core::oplog::OpLog;
use perseus_core::platform::locate_git;
use perseus_core::prompt::{PromptAsker, PromptContext, PromptOperation};
use perseus_core::write::{CancelToken, EnvSource, GitCmd, GitRunner};

const WARMUP: usize = 20;
const RUNS: usize = 301;

fn main() {
    // Accepted so `cargo bench -- --gate` runs this bench too; no threshold is decided.
    let _gate = std::env::args().any(|a| a == "--gate");

    let root = tempfile::tempdir().expect("make a temporary folder");
    let dir = root.path().canonicalize().expect("canonicalize it");
    let mut env: HashMap<String, String> = std::env::vars().collect();
    env.extend([
        ("HOME".to_string(), dir.to_string_lossy().into_owned()),
        ("GIT_CONFIG_NOSYSTEM".to_string(), "1".to_string()),
        ("GIT_CONFIG_GLOBAL".to_string(), "/dev/null".to_string()),
        ("GIT_ALLOW_PROTOCOL".to_string(), "file".to_string()),
    ]);
    let git = locate_git().expect("git");
    let program = git.path.clone();
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(git, EnvSource::fixed(env.clone()), oplog, None, None);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    let cancel = CancelToken::new();
    let context = PromptContext {
        op_id: None,
        operation: PromptOperation::OtherGitCommand,
        asker: PromptAsker::Repository {
            id: 1,
            name: "bench".to_string(),
        },
    };

    let through_runner = || {
        let start = Instant::now();
        let out = rt
            .block_on(runner.run(&dir, GitCmd::new(["--version"]), context.clone(), &cancel))
            .expect("git --version through the runner");
        let took = start.elapsed();
        assert!(out.stdout.starts_with(b"git version"));
        took
    };
    let bare = || {
        let start = Instant::now();
        let out = Command::new(&program)
            .arg("--version")
            .current_dir(&dir)
            .env_clear()
            .envs(&env)
            .output()
            .expect("bare git --version");
        let took = start.elapsed();
        assert!(out.status.success() && out.stdout.starts_with(b"git version"));
        took
    };

    for _ in 0..WARMUP {
        through_runner();
        bare();
    }
    let mut by_runner = Vec::with_capacity(RUNS);
    let mut by_bare = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        by_runner.push(through_runner());
        by_bare.push(bare());
    }
    let runner_median = report("git --version through GitRunner::run", by_runner);
    let bare_median = report("git --version by Command::output()", by_bare);
    println!(
        "runner overhead: median {:.3} ms more per process ({:.3} ms against {:.3} ms)",
        (runner_median.as_secs_f64() - bare_median.as_secs_f64()) * 1e3,
        runner_median.as_secs_f64() * 1e3,
        bare_median.as_secs_f64() * 1e3,
    );
}

/// Prints the median, the 10th and 90th percentiles, min and max of `times`; returns the
/// median.
fn report(name: &str, mut times: Vec<Duration>) -> Duration {
    times.sort();
    let ms = |t: Duration| t.as_secs_f64() * 1e3;
    let at = |p: usize| times[(times.len() - 1) * p / 100];
    let median = at(50);
    println!(
        "{name}: median {:.3} ms, p10 {:.3} ms, p90 {:.3} ms, min {:.3} ms, max {:.3} ms ({} runs)",
        ms(median),
        ms(at(10)),
        ms(at(90)),
        ms(times[0]),
        ms(times[times.len() - 1]),
        times.len(),
    );
    median
}

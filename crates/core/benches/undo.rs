//! What undo adds to writes on the 50,000-file fixture, on a private copy of
//! `target/fixtures/tree` (made with `cp -cR`, else `cp -R`, as `scripts/measure-stage.sh`
//! does, and removed at the end; the shared fixture is never written). Five
//! measurements, each a median of 15 runs after 2 warm-ups, every run printed:
//!
//! - `stage step record`: what a stage step's before and after records take
//!   (`last_record_cost`), gate `STAGE_RECORD_GATE`;
//! - `discard copy (one modified file)`: the same for a discard of one modified file,
//!   gate `DISCARD_COPY_GATE`;
//! - `undo of a stage step (core)`: `undo_run` of a stage step, gate `UNDO_STAGE_GATE`;
//! - `record and discard of a folder (2,000 files of 2 KB)`: the whole `discard` of an
//!   untracked folder of 2,000 new files of 2 KB, copy included, gate `FOLDER_DISCARD_GATE`;
//! - `undo of that folder discard (core)`: `undo_run` of that step, which writes the 2,000
//!   files back, gate `FOLDER_UNDO_GATE`.
//!
//! With `--gate` it exits 1 unless every median is under its gate.
//!
//! `cargo bench -p memegit-core --bench undo -- --gate`

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use memegit_core::Repo;
use memegit_core::oplog::OpLog;
use memegit_core::platform::locate_git;
use memegit_core::steps::UndoTarget;
use memegit_core::write::{EnvSource, GitRunner, RepoWriter};

const STAGE_RECORD_GATE: Duration = Duration::from_millis(10);
const DISCARD_COPY_GATE: Duration = Duration::from_millis(150);
const UNDO_STAGE_GATE: Duration = Duration::from_millis(150);
const FOLDER_DISCARD_GATE: Duration = Duration::from_millis(1_000);
const FOLDER_UNDO_GATE: Duration = Duration::from_millis(1_500);
/// The folder discarded and brought back, and how many files of how many bytes it holds.
const FOLDER: &str = "bench-undo-folder";
const FOLDER_FILES: usize = 2_000;
const FILE_BYTES: usize = 2_048;
const WARMUP: usize = 2;
const RUNS: usize = 15;

/// The private copy, removed when dropped (on a panic too).
struct Copy(PathBuf);

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    let fixture = target.join("fixtures/tree");
    assert!(
        fixture.join(".git").exists(),
        "no target/fixtures/tree (run `npm run fixtures`)"
    );
    let copy = Copy(target.join(format!("bench-undo-{}", std::process::id())));
    copy_fixture(&fixture, &copy.0);

    let git = locate_git().expect("git");
    let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
    env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(git, EnvSource::fixed(env), oplog, None, None);
    let repo = Repo::open(&copy.0).expect("open the copy");
    let writer = RepoWriter::new(repo, Arc::new(runner), 1);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");

    let file = first_tracked_file(&copy.0);
    let original = std::fs::read(copy.0.join(&file)).expect("read the file");
    let paths = vec![file.clone()];
    let mut n = 0u32;
    let mut change = || {
        n += 1;
        let mut bytes = original.clone();
        bytes.extend_from_slice(format!("bench change {n}\n").as_bytes());
        std::fs::write(copy.0.join(&file), bytes).expect("change the file");
    };
    println!("fixture copy: {} (file {file:?})", copy.0.display());

    let stage = measure("stage step record", || {
        change();
        rt.block_on(writer.stage(&paths)).expect("stage");
        writer.last_record_cost().expect("a record cost")
    });
    let discard = measure("discard copy (one modified file)", || {
        change();
        rt.block_on(writer.discard(&paths)).expect("discard");
        writer.last_record_cost().expect("a record cost")
    });
    let undo = measure("undo of a stage step (core)", || {
        change();
        rt.block_on(writer.stage(&paths)).expect("stage");
        let UndoTarget::Step { number, .. } = writer.steps().target else {
            panic!("the stage step is not the target");
        };
        let start = Instant::now();
        rt.block_on(writer.undo_run(number)).expect("undo");
        start.elapsed()
    });

    let mut round = 0u32;
    let (folder_discard, folder_undo) = measure_pair(
        "record and discard of a folder (2,000 files of 2 KB)",
        "undo of that folder discard (core)",
        || {
            round += 1;
            fill_folder(&copy.0.join(FOLDER), round);
            let folder = vec![format!("{FOLDER}/")];
            let start = Instant::now();
            rt.block_on(writer.discard(&folder))
                .expect("discard the folder");
            let discarded = start.elapsed();
            let UndoTarget::Step { number, .. } = writer.steps().target else {
                panic!("the folder discard is not the target");
            };
            let start = Instant::now();
            rt.block_on(writer.undo_run(number))
                .expect("undo the folder discard");
            let undone = start.elapsed();
            std::fs::remove_dir_all(copy.0.join(FOLDER)).expect("remove the folder");
            (discarded, undone)
        },
    );

    let gates = [
        ("stage step record", stage, STAGE_RECORD_GATE),
        (
            "discard copy (one modified file)",
            discard,
            DISCARD_COPY_GATE,
        ),
        ("undo of a stage step (core)", undo, UNDO_STAGE_GATE),
        (
            "record and discard of a folder (2,000 files of 2 KB)",
            folder_discard,
            FOLDER_DISCARD_GATE,
        ),
        (
            "undo of that folder discard (core)",
            folder_undo,
            FOLDER_UNDO_GATE,
        ),
    ];
    let mut passed = true;
    for (name, median, limit) in gates {
        let ok = median < limit;
        passed &= ok;
        println!(
            "gate {name}: median {median:?} < {limit:?}: {}",
            if ok { "pass" } else { "FAIL" }
        );
    }
    drop(writer);
    drop(copy);
    if gate && !passed {
        std::process::exit(1);
    }
}

/// Copies `fixture` to `to` as `scripts/measure-stage.sh` does, then refreshes the copy's
/// index so the first command does not re-read every file.
fn copy_fixture(fixture: &Path, to: &Path) {
    let cloned = Command::new("cp")
        .arg("-cR")
        .arg(fixture)
        .arg(to)
        .status()
        .is_ok_and(|s| s.success());
    if !cloned {
        let _ = std::fs::remove_dir_all(to);
        let copied = Command::new("cp")
            .arg("-R")
            .arg(fixture)
            .arg(to)
            .status()
            .is_ok_and(|s| s.success());
        assert!(copied, "copy {} to {}", fixture.display(), to.display());
    }
    let _ = Command::new("git")
        .args(["update-index", "-q", "--refresh"])
        .current_dir(to)
        .output();
}

/// The first file `git ls-files` lists in the copy.
fn first_tracked_file(dir: &Path) -> String {
    let out = Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(dir)
        .output()
        .expect("git ls-files");
    let first = out
        .stdout
        .split(|b| *b == 0)
        .next()
        .expect("a tracked file");
    String::from_utf8(first.to_vec()).expect("a UTF-8 path")
}

/// Writes `FOLDER_FILES` new files of `FILE_BYTES` under `folder`, in 100 subfolders, each
/// file's bytes different from every other's and from those of earlier rounds.
fn fill_folder(folder: &Path, round: u32) {
    for i in 0..FOLDER_FILES {
        let file = folder.join(format!("d{}/f{i}.txt", i % 100));
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("make the folder");
        let mut bytes = format!("round {round} file {i}\n").into_bytes();
        bytes.resize(FILE_BYTES, b'x');
        std::fs::write(file, bytes).expect("write a file");
    }
}

/// [`measure`] for calls that time two things each: returns both medians.
fn measure_pair(
    first: &str,
    second: &str,
    mut f: impl FnMut() -> (Duration, Duration),
) -> (Duration, Duration) {
    for _ in 0..WARMUP {
        f();
    }
    let (a, b): (Vec<Duration>, Vec<Duration>) = (0..RUNS).map(|_| f()).unzip();
    (report(first, a), report(second, b))
}

/// Times `RUNS` calls after `WARMUP` untimed ones (each call returns its own time),
/// prints every run, returns the median.
fn measure(name: &str, mut f: impl FnMut() -> Duration) -> Duration {
    for _ in 0..WARMUP {
        f();
    }
    report(name, (0..RUNS).map(|_| f()).collect())
}

/// Prints every run of `times` and its median, min and max; returns the median.
fn report(name: &str, mut times: Vec<Duration>) -> Duration {
    let runs: Vec<String> = times
        .iter()
        .map(|t| format!("{:.2}", t.as_secs_f64() * 1e3))
        .collect();
    times.sort();
    let median = times[RUNS / 2];
    println!(
        "{name}: median {:.2} ms, min {:.2} ms, max {:.2} ms",
        median.as_secs_f64() * 1e3,
        times[0].as_secs_f64() * 1e3,
        times[RUNS - 1].as_secs_f64() * 1e3,
    );
    println!("  runs (ms): {}", runs.join(" "));
    median
}

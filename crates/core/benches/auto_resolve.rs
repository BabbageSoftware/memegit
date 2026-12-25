//! Times `resolve::resolve` (the pure re-merge of one conflicted file, guards included) on a
//! TypeScript file of 200 lines and one of 3,000 lines, each side changing a different
//! function: ours adds one at the end, theirs changes one in the middle.
//!
//! The first call of the process is timed on its own (`first call`): it builds the
//! grammars' registry and the parsers, which no earlier code builds. Then each size is
//! the median of 21 calls after 2 warm-ups, the parse cache emptied before each call (a run
//! empties it when it ends).
//!
//! `cargo bench -p memegit-core --bench auto_resolve -- --gate` exits non-zero unless the
//! 200-line median is < 20 ms and the 3,000-line median is < 150 ms.

use std::time::Instant;

use memegit_core::resolve::{Verdict, resolve};

const RUNS: usize = 21;
const WARMUP: usize = 2;
const SMALL_MS: f64 = 20.0;
const LARGE_MS: f64 = 150.0;

/// A TypeScript file of about `lines` lines: functions of five lines each.
fn sides(lines: usize) -> (String, String, String) {
    let count = lines / 5;
    let function = |i: usize, body: &str| {
        format!(
            "export function f{i}(a: number): number {{\n  const b = a + {i};\n  {body}\n  return b;\n}}\n"
        )
    };
    let mut base = String::new();
    let mut theirs = String::new();
    for i in 0..count {
        base.push_str(&function(i, "void a;"));
        let body = if i == count / 2 {
            "console.log(a);"
        } else {
            "void a;"
        };
        theirs.push_str(&function(i, body));
    }
    let ours = format!("{base}{}", function(count, "void a;"));
    (base, ours, theirs)
}

fn once(sides: &(String, String, String)) -> f64 {
    let (base, ours, theirs) = sides;
    // As in a run, which empties the parse cache when it ends: no call reuses another's trees.
    sem_core::parser::cache::clear();
    let start = Instant::now();
    let verdict = resolve(
        base.as_bytes(),
        ours.as_bytes(),
        theirs.as_bytes(),
        "src/a.ts",
    );
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    assert!(matches!(verdict, Verdict::Resolved { .. }), "{verdict:?}");
    ms
}

fn measure(name: &str, sides: &(String, String, String)) -> f64 {
    for _ in 0..WARMUP {
        once(sides);
    }
    let mut samples: Vec<f64> = (0..RUNS).map(|_| once(sides)).collect();
    samples.sort_by(f64::total_cmp);
    let median = samples[RUNS / 2];
    println!(
        "{name}: median {median:.2} ms (min {:.2}, max {:.2})",
        samples[0],
        samples[RUNS - 1]
    );
    median
}

fn main() {
    let gate = std::env::args().any(|a| a == "--gate");
    let small = sides(200);
    let large = sides(3000);
    println!("first call (200 lines): {:.2} ms", once(&small));
    let small_ms = measure("auto resolve 200 lines", &small);
    let large_ms = measure("auto resolve 3000 lines", &large);
    let mut failed = false;
    for (name, value, limit) in [
        ("auto resolve 200 lines (median)", small_ms, SMALL_MS),
        ("auto resolve 3000 lines (median)", large_ms, LARGE_MS),
    ] {
        let pass = value < limit;
        failed |= !pass;
        println!(
            "{}: {name}: {value:.2} ms (limit < {limit} ms)",
            if pass { "PASS" } else { "FAIL" }
        );
    }
    if gate && failed {
        std::process::exit(1);
    }
}

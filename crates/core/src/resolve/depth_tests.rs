//! The depth guard's tests, and the measurements behind its numbers.
//!
//! Generated versions nest deep in every way the compiled-in grammars (TypeScript,
//! JavaScript, Python, Rust, Go, Java) and data formats (JSON, TOML) allow, and a
//! child-process probe runs the library on one of them, unguarded on a thread with a
//! chosen stack, or through the whole guarded `resolve`. An overflow ends only the child,
//! never the suite. The measurements (`measure`, `measure_wide`, `survey`, `guard_cost`)
//! are ignored and run by hand; the tests that guard the guard run always.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::super::pure;

/// The variable a child reads its case from: `family|levels|stack bytes|raw or guarded`.
pub(crate) const PROBE_VAR: &str = "MEMEGIT_DEPTH_PROBE";

/// One conflicted file: its path and three versions.
pub(crate) struct Case {
    /// The file's path (its extension picks the grammar).
    pub path: &'static str,
    /// The base version.
    pub base: String,
    /// Ours: the first innermost leaf changed.
    pub ours: String,
    /// Theirs: the second innermost leaf changed, on another line.
    pub theirs: String,
}

/// Every family: `parse-json` and `parse-toml` (rule 4's parsers alone), then
/// `language-construct-variant`. `both`: the construct sits in a function (or under a key)
/// in all three versions, and ours and theirs each change one of its two innermost
/// leaves, on two lines, so every level above holds both sides' edits (what makes the
/// element merge descend); `top`: the same at the top of the file; `added`: the base holds
/// a plain value where ours puts the construct.
pub(crate) fn families() -> Vec<String> {
    let mut all = vec!["parse-json".to_owned(), "parse-toml".to_owned()];
    for (lang, constructs) in [
        (
            "ts",
            &[
                "paren", "array", "object", "member", "binary", "unary", "ternary", "assign",
                "arrow", "void", "elseif", "generic",
            ][..],
        ),
        (
            "js",
            &[
                "paren", "array", "object", "member", "binary", "unary", "ternary", "assign",
                "arrow", "void", "elseif",
            ][..],
        ),
        (
            "py",
            &[
                "paren", "array", "object", "member", "binary", "unary", "ternary", "lambda",
            ][..],
        ),
        (
            "rs",
            &[
                "paren",
                "array",
                "member",
                "binary",
                "unary",
                "elseif",
                "generic",
                "reference",
            ][..],
        ),
        ("go", &["paren", "member", "binary", "unary", "elseif"][..]),
        (
            "java",
            &[
                "paren", "member", "binary", "unary", "ternary", "assign", "elseif", "generic",
            ][..],
        ),
        ("json", &["array", "object"][..]),
        ("toml", &["array", "object", "dotted", "header"][..]),
    ] {
        for construct in constructs {
            for variant in ["both", "top", "added"] {
                if case(&format!("{lang}-{construct}-{variant}"), 1).is_some() {
                    all.push(format!("{lang}-{construct}-{variant}"));
                }
            }
        }
    }
    all
}

/// The construct `construct` of `lang`, `n` levels deep, as `side` (0 base, 1 ours, 2
/// theirs) has it: innermost, two leaves on two lines, ours changing the first and
/// theirs the second, so that every level above holds both sides' edits. `None` when the
/// language has no such construct. The flag: it is a statement, not a value.
pub(super) fn construct(
    lang: &str,
    construct: &str,
    n: usize,
    side: usize,
) -> Option<(String, bool)> {
    let data = matches!(lang, "json" | "toml");
    let (x, y) = match (data, side) {
        (false, 0) => ("b", "c"),
        (false, 1) => ("d", "c"),
        (false, _) => ("b", "e"),
        (true, 0) => ("1", "2"),
        (true, 1) => ("3", "2"),
        (true, _) => ("1", "4"),
    };
    let wrap = |open: &str, leaf: &str, close: &str| {
        format!("{}{leaf}{}", open.repeat(n), close.repeat(n))
    };
    // Python reads a continuation line at any indent inside brackets; tree-sitter's
    // Python grammar wants it indented inside a function.
    let pair = format!("({x} +\n        {y})");
    let c_like = matches!(lang, "ts" | "js" | "java");
    let code = !data;
    let value = match (lang, construct) {
        (_, "paren") if code => wrap("(", &pair, ")"),
        ("ts" | "js" | "py" | "rs", "array") => wrap("[", &format!("{x},\n{y}"), "]"),
        ("json" | "toml", "array") => wrap("[", &format!("{x},\n{y}"), "]"),
        ("ts" | "js", "object") => wrap("{a: ", &format!("{x},\nz: {y}"), "}"),
        ("py", "object") => wrap("{1: ", &format!("{x},\n2: {y}"), "}"),
        ("json", "object") => wrap("{\"a\": ", &format!("{x},\n\"z\": {y}"), "}"),
        // An inline table holds no line break.
        ("toml", "object") => wrap("{a = ", &format!("{x}, z = {y}"), "}"),
        (_, "member") if code => format!("{pair}{}", ".a".repeat(n)),
        (_, "binary") if code => format!("{pair}{}", " + a".repeat(n)),
        ("py", "unary") => format!("{}{pair}", "not ".repeat(n)),
        (_, "unary") if code => format!("{}{pair}", "!".repeat(n)),
        ("rs", "reference") => format!("{}{pair}", "& ".repeat(n)),
        ("py", "ternary") => format!("{}{pair}", "a if a else ".repeat(n)),
        (_, "ternary") if c_like => format!("{}{pair}", "a ? a : ".repeat(n)),
        (_, "assign") if c_like => format!("{}{pair}", "a = ".repeat(n)),
        ("ts" | "js", "arrow") => format!("{}{pair}", "a => ".repeat(n)),
        ("py", "lambda") => format!("{}{pair}", "lambda: ".repeat(n)),
        ("ts" | "js", "void") => format!("{}{pair}", "void ".repeat(n)),
        (_, "elseif") if c_like => {
            let last = format!("if (q) {{\n{x};\n{y};\n}}");
            return Some((format!("{}{last}", "if (a) {} else ".repeat(n)), true));
        }
        ("rs" | "go", "elseif") => {
            let last = format!("if q {{\n{x};\n{y};\n}}");
            return Some((format!("{}{last}", "if a {} else ".repeat(n)), true));
        }
        ("ts" | "rs" | "java", "generic") => {
            let ty = wrap("A<", &format!("{x},\n{y}"), ">");
            let stmt = match lang {
                "ts" | "rs" => format!("let z: {ty} = 1;"),
                _ => format!("{ty} z = null;"),
            };
            return Some((stmt, true));
        }
        ("toml", "dotted") => {
            let path = "a.".repeat(n);
            return Some((format!("{path}x = {x}\n{path}y = {y}"), true));
        }
        ("toml", "header") => {
            let path = "a.".repeat(n);
            return Some((format!("[{path}t]\nx = {x}\ny = {y}"), true));
        }
        _ => return None,
    };
    Some((value, false))
}

/// The case `family` with its construct `n` levels deep: one of [`families`], a `wide-`
/// family (`n` siblings, for `measure_wide`), or `rs-comment-both` (block comments nested
/// `n` deep).
pub(crate) fn case(family: &str, n: usize) -> Option<Case> {
    // Rule 4's own parsers alone (`pure::parses`), on one version: `[` nested `n` deep.
    let nested = format!("{}{}", "[".repeat(n), "]".repeat(n));
    let alone = |path: &'static str, text: String| Case {
        path,
        base: text.clone(),
        ours: text.clone(),
        theirs: text,
    };
    // Wide, not deep: `n` siblings, ours changing the first and theirs the last.
    let wide =
        |path: &'static str, head: &str, item: &dyn Fn(usize, &str) -> String, tail: &str| {
            let side = |first: &str, last: &str| {
                let mut text = head.to_owned();
                for i in 0..n {
                    let v = if i == 0 {
                        first
                    } else if i + 1 == n {
                        last
                    } else {
                        "1"
                    };
                    text.push_str(&item(i, v));
                }
                text.push_str(tail);
                text
            };
            Case {
                path,
                base: side("1", "1"),
                ours: side("2", "1"),
                theirs: side("1", "3"),
            }
        };
    match family {
        "wide-ts-array" => {
            return Some(wide(
                "wide.ts",
                "export const x = [\n",
                &|_, v| format!("  {v},\n"),
                "];\n",
            ));
        }
        "wide-ts-functions" => {
            return Some(wide(
                "wide.ts",
                "",
                &|i, v| format!("export function f{i}() {{\n  return {v};\n}}\n\n"),
                "",
            ));
        }
        "wide-py-statements" => {
            return Some(wide(
                "wide.py",
                "def f():\n",
                &|i, v| format!("    x{i} = {v}\n"),
                "",
            ));
        }
        "wide-go-statements" => {
            return Some(wide(
                "wide.go",
                "package p\n\nfunc f() {\n",
                &|i, v| format!("\tx{i} := {v}\n\t_ = x{i}\n"),
                "}\n",
            ));
        }
        "wide-rs-statements" => {
            return Some(wide(
                "wide.rs",
                "fn f() {\n",
                &|i, v| format!("    let x{i} = {v};\n"),
                "}\n",
            ));
        }
        "wide-java-members" => {
            return Some(wide(
                "Wide.java",
                "class C {\n",
                &|i, v| format!("  int x{i} = {v};\n"),
                "}\n",
            ));
        }
        "wide-json-object" => {
            return Some(wide(
                "wide.json",
                "{\n",
                &|i, v| format!("  \"k{i}\": {v}{}\n", if i + 1 == n { "" } else { "," }),
                "}\n",
            ));
        }
        "wide-toml-keys" => {
            return Some(wide("wide.toml", "", &|i, v| format!("k{i} = {v}\n"), ""));
        }
        "parse-json" => return Some(alone("deep.json", nested)),
        "rs-comment-both" => {
            let comment = format!("{}x{}", "/*".repeat(n), "*/".repeat(n));
            let file = |leaf: &str| format!("fn f() -> i32 {{\n    {comment}\n    {leaf}\n}}\n");
            return Some(Case {
                path: "c.rs",
                base: file("1"),
                ours: file("2"),
                theirs: file("1 + 0"),
            });
        }
        "parse-toml" => return Some(alone("deep.toml", format!("a = {nested}\n"))),
        _ => {}
    }
    let mut parts = family.split('-');
    let (lang, kind, variant) = (parts.next()?, parts.next()?, parts.next()?);
    let path = match lang {
        "ts" => "deep.ts",
        "js" => "deep.js",
        "py" => "deep.py",
        "rs" => "deep.rs",
        "go" => "deep.go",
        "java" => "Deep.java",
        "json" => "deep.json",
        "toml" => "deep.toml",
        _ => return None,
    };
    let [deep_base, deep_ours, deep_theirs] =
        [0, 1, 2].map(|side| construct(lang, kind, n, side).map(|(text, _)| text));
    let (deep_base, deep_ours, deep_theirs) = (deep_base?, deep_ours?, deep_theirs?);
    let plain = match lang {
        "json" | "toml" => "0",
        _ => "c",
    };
    let stmt = construct(lang, kind, 0, 0)?.1;
    let file = |x: &str, y: &str| -> Option<String> {
        Some(match (lang, variant, stmt) {
            ("json", _, _) => format!("{{\n  \"x\": {x},\n  \"y\": {y}\n}}\n"),
            ("toml", _, false) => format!("x = {x}\ny = {y}\n"),
            ("toml", _, true) => format!("y = {y}\n{x}\n"),
            ("ts" | "js", "top", false) => {
                format!("export const x = {x};\nexport const y = {y};\n")
            }
            ("ts" | "js", "top", true) => format!("{x}\nexport const y = {y};\n"),
            ("ts" | "js", _, s) => {
                let line = if s {
                    x.to_owned()
                } else {
                    format!("const x = {x};")
                };
                format!(
                    "function f() {{\n  return 1;\n}}\n\nfunction g() {{\n  {line}\n  \
                     const y = {y};\n  return y;\n}}\n"
                )
            }
            ("py", "top", _) => format!("x = {x}\ny = {y}\n"),
            ("py", _, _) => format!(
                "def f():\n    return 1\n\n\ndef g():\n    x = {x}\n    y = {y}\n    return y\n"
            ),
            ("rs", "top", false) => format!("static X: T = {x};\nstatic Y: i32 = {y};\n"),
            ("rs", "top", true) => return None,
            ("rs", _, s) => {
                let line = if s {
                    x.to_owned()
                } else {
                    format!("let x = {x};")
                };
                format!(
                    "fn f() -> i32 {{\n    1\n}}\n\nfn g() {{\n    {line}\n    let y = {y};\n}}\n"
                )
            }
            ("go", "top", false) => format!("package p\n\nvar x = {x}\nvar y = {y}\n"),
            ("go", "top", true) => return None,
            ("go", _, s) => {
                let line = if s {
                    x.to_owned()
                } else {
                    format!("x := {x}\n\t_ = x")
                };
                format!(
                    "package p\n\nfunc f() int {{\n\treturn 1\n}}\n\nfunc g() {{\n\t{line}\n\t\
                     y := {y}\n\t_ = y\n}}\n"
                )
            }
            ("java", "top", false) => {
                format!("class C {{\n  Object x = {x};\n  int y = {y};\n}}\n")
            }
            ("java", "top", true) => return None,
            ("java", _, s) => {
                let line = if s {
                    x.to_owned()
                } else {
                    format!("var x = {x};")
                };
                format!(
                    "class C {{\n  int f() {{\n    return 1;\n  }}\n\n  void g() {{\n    {line}\n    \
                     var y = {y};\n  }}\n}}\n"
                )
            }
            _ => return None,
        })
    };
    if variant == "added" {
        if stmt {
            return None;
        }
        return Some(Case {
            path,
            base: file(plain, "1")?,
            ours: file(&deep_base, "1")?,
            theirs: file(plain, "2")?,
        });
    }
    Some(Case {
        path,
        base: file(&deep_base, "1")?,
        ours: file(&deep_ours, "1")?,
        theirs: file(&deep_theirs, "1")?,
    })
}

/// The most levels of `family` whose versions all stay within the size cap.
pub(crate) fn levels_at_size_cap(family: &str) -> usize {
    let size = |n: usize| {
        let c = case(family, n).expect("a family");
        c.base.len().max(c.ours.len()).max(c.theirs.len())
    };
    let per_level = (size(2000) - size(1000)).div_ceil(1000);
    (pure::MAX_SIDE_BYTES - size(0)) / per_level
}

/// What a child probe answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Probe {
    /// The library and the judge ran to their end.
    Survived(&'static str),
    /// The child overflowed its stack (its own message on standard error).
    Overflowed,
    /// The child ended otherwise, or ran past its time.
    Other,
}

/// Runs the library and the judge on `family` at `levels`, unguarded, on a thread with a
/// `stack`-byte stack, in a child copy of this test binary.
pub(crate) fn probe(family: &str, levels: usize, stack: usize) -> Probe {
    run_child(&format!("{family}|{levels}|{stack}|raw"))
}

/// Runs the whole of [`pure::resolve`] (the guards, then the library on its own thread
/// with the production stack) on `family` at `levels`, in a child copy of this test
/// binary.
pub(crate) fn probe_guarded(family: &str, levels: usize) -> Probe {
    run_child(&format!("{family}|{levels}|0|guarded"))
}

/// Runs [`child`] with `spec` in a child copy of this test binary; at most a minute.
fn run_child(spec: &str) -> Probe {
    let mut child = Command::new(std::env::current_exe().expect("the test binary"))
        .args([
            "--exact",
            "resolve::depth::tests::child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(PROBE_VAR, spec)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("a child");
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the child's state") {
            break Some(status);
        }
        if start.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = child.wait_with_output().expect("the child's output");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    match status {
        Some(s) if s.success() && stdout.contains("PROBE-SURVIVED") => {
            let shown = stdout
                .split("PROBE-SURVIVED ")
                .nth(1)
                .and_then(|r| r.split_whitespace().next())
                .unwrap_or("");
            Probe::Survived(Box::leak(shown.to_owned().into_boxed_str()))
        }
        Some(_) if stderr.contains("has overflowed its stack") => Probe::Overflowed,
        _ => Probe::Other,
    }
}

/// The child side of [`probe`]: runs only when the parent set [`PROBE_VAR`].
#[test]
#[ignore = "run by `probe` in a child process"]
fn child() {
    let Ok(spec) = std::env::var(PROBE_VAR) else {
        return;
    };
    let mut parts = spec.split('|');
    let family = parts.next().expect("a family");
    let levels: usize = parts.next().and_then(|s| s.parse().ok()).expect("levels");
    let stack: usize = parts.next().and_then(|s| s.parse().ok()).expect("a stack");
    let guarded = parts.next() == Some("guarded");
    let c = case(family, levels).expect("a case");
    let lang = pure::language(c.path).expect("a language");
    if guarded {
        let verdict = pure::resolve(
            c.base.as_bytes(),
            c.ours.as_bytes(),
            c.theirs.as_bytes(),
            c.path,
        );
        println!("PROBE-SURVIVED {}", shown(&verdict));
        return;
    }
    if family.starts_with("parse-") {
        let parsed = pure::on_own_thread_with(stack, || pure::parses(lang, c.path, &c.ours));
        println!("PROBE-SURVIVED parses={:?}", parsed.ok());
        return;
    }
    let verdict = pure::on_own_thread_with(stack, || {
        pure::merge(lang, c.path, [&c.base, &c.ours, &c.theirs])
    });
    match verdict {
        Ok(v) => println!("PROBE-SURVIVED {}", shown(&v)),
        Err(reason) => println!("PROBE-SURVIVED {reason:?}"),
    }
}

/// A verdict in one word: `Resolved`, or the reason it was left.
pub(super) fn shown(verdict: &pure::Verdict) -> String {
    match verdict {
        pure::Verdict::Resolved { .. } => "Resolved".to_owned(),
        pure::Verdict::Left { reason } => format!("{reason:?}"),
    }
}

/// What the guards measure for each version of `c`, the deepest of the three: the syntax
/// tree's depth for code, the bracket depth for data.
pub(crate) fn deepest(c: &Case) -> usize {
    let lang = pure::language(c.path).expect("a language");
    [&c.base, &c.ours, &c.theirs]
        .into_iter()
        .map(|t| match lang {
            pure::Lang::Code => super::tree_depth(c.path, t, usize::MAX),
            _ => brackets(t),
        })
        .max()
        .unwrap_or(0)
}

/// The deepest nesting of `(`, `[` and `{` in `text`.
fn brackets(text: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    for b in text.bytes() {
        match b {
            b'(' | b'[' | b'{' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// Measures, for every family, the stack the library and the judge use per level of the
/// guard's measure: the levels at which they first overflow a 512 KiB and a 1 MiB stack
/// (found by bisection, each probe in a child process), and the slope between the two,
/// which leaves out what the run uses before any nesting. A family that does not overflow
/// 512 KiB at [`PROBE_LEVELS`] levels (or the size cap, if lower) uses less than 512 KiB
/// over that many. Run by hand (minutes):
/// `MEMEGIT_DEPTH_MEASURE=1 cargo test -p memegit-core --lib resolve::depth::tests::measure --
/// --ignored --nocapture`, optionally with `MEMEGIT_DEPTH_ONLY=ts-paren,go-` to pick families.
#[test]
#[ignore = "a measurement, run by hand with MEMEGIT_DEPTH_MEASURE=1"]
fn measure() {
    if !measuring() {
        return;
    }
    const SMALL: usize = 512 << 10;
    let only = std::env::var("MEMEGIT_DEPTH_ONLY").unwrap_or_default();
    for family in families() {
        if !only.is_empty() && !only.split(',').any(|o| family.starts_with(o)) {
            continue;
        }
        let hi = levels_at_size_cap(&family).min(PROBE_LEVELS);
        let at_hi = probe(&family, hi, SMALL);
        if at_hi != Probe::Overflowed {
            let d = deepest(&case(&family, hi).expect("a case"));
            println!(
                "MEASURE {family}: {at_hi:?} at {hi} levels (measure {d}) on 512 KiB: under \
                 {} bytes per measured level",
                SMALL / d.max(1)
            );
            continue;
        }
        let first_overflow = |stack: usize| {
            let (mut lo, mut hi) = (0usize, hi);
            while hi - lo > (hi / 100).max(1) {
                let mid = lo + (hi - lo) / 2;
                if probe(&family, mid, stack) == Probe::Overflowed {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            hi
        };
        let n1 = first_overflow(SMALL);
        let n2 = first_overflow(2 * SMALL);
        let d1 = deepest(&case(&family, n1).expect("a case"));
        let d2 = deepest(&case(&family, n2).expect("a case"));
        let per_level = SMALL / d2.saturating_sub(d1).max(1);
        println!(
            "MEASURE {family}: overflows 512 KiB at {n1} levels (measure {d1}), 1 MiB at {n2} \
             (measure {d2}): {per_level} bytes per measured level"
        );
    }
}

/// Whether the measurements run: only with `MEMEGIT_DEPTH_MEASURE` set, so that
/// `-- --ignored`, which runs the slow guards of the guard, skips them (minutes each).
fn measuring() -> bool {
    std::env::var_os("MEMEGIT_DEPTH_MEASURE").is_some()
}

/// The most levels [`measure`] tries.
const PROBE_LEVELS: usize = 20_000;

/// Each family at 5 levels, in process: its verdict and measure (a sanity check of the
/// generated versions).
#[test]
#[ignore = "a measurement, run by hand with MEMEGIT_DEPTH_MEASURE=1"]
fn show() {
    if !measuring() {
        return;
    }
    for family in families() {
        let c = case(&family, 5).expect("a case");
        let v = pure::resolve(
            c.base.as_bytes(),
            c.ours.as_bytes(),
            c.theirs.as_bytes(),
            c.path,
        );
        println!(
            "SHOW {family}: {}, measure {}, cap {}",
            shown(&v),
            deepest(&c),
            levels_at_size_cap(&family)
        );
    }
}

#[test]
#[ignore = "a measurement, run by hand with MEMEGIT_DEPTH_MEASURE=1"]
fn measure_wide() {
    if !measuring() {
        return;
    }
    for family in [
        "wide-ts-array",
        "wide-ts-functions",
        "wide-py-statements",
        "wide-go-statements",
        "wide-rs-statements",
        "wide-java-members",
        "wide-json-object",
        "wide-toml-keys",
    ] {
        let only = std::env::var("MEMEGIT_DEPTH_ONLY").unwrap_or_default();
        if !only.is_empty() && !only.split(',').any(|o| family.starts_with(o)) {
            continue;
        }
        let cap = levels_at_size_cap(family);
        let t = Instant::now();
        let p = probe(family, cap, 2 << 20);
        println!(
            "WIDE {family}: {p:?} with {cap} siblings on 2 MiB in {:?}",
            t.elapsed()
        );
        if p == Probe::Other {
            // Past the child's minute: a quarter as many on a quarter of the stack.
            let t = Instant::now();
            let p = probe(family, cap / 4, 512 << 10);
            println!(
                "WIDE {family}: {p:?} with {} siblings on 512 KiB in {:?}",
                cap / 4,
                t.elapsed()
            );
        }
    }
}

/// The deep families the element merge descends, one per language it merges by element.
const DESCENDED: &[&str] = &[
    "ts-member-both",
    "js-ternary-both",
    "py-binary-both",
    "go-unary-both",
];

/// Every family, deeper than the guard allows (code: [`MAX_TREE_DEPTH`] levels of tree; data:
/// 256 brackets), comes back left as too deep, before the library, and the process lives.
/// TOML's dotted keys and table names are the exception: they nest no bracket and no
/// syntax tree is walked for TOML; past 80 parts `toml`'s parser refuses them, so the file
/// is left as not parsing (or not clean) instead.
#[test]
fn every_family_past_the_cap_is_left_as_too_deep() {
    for family in families() {
        if family.starts_with("parse-") {
            continue;
        }
        let levels = (super::MAX_TREE_DEPTH + 10).min(levels_at_size_cap(&family));
        let c = case(&family, levels).expect("a case");
        let before = pure::hooks::library_calls();
        let v = pure::resolve(
            c.base.as_bytes(),
            c.ours.as_bytes(),
            c.theirs.as_bytes(),
            c.path,
        );
        if family.starts_with("toml-dotted") || family.starts_with("toml-header") {
            assert!(matches!(v, pure::Verdict::Left { .. }), "{family}: {v:?}");
            continue;
        }
        assert_eq!(
            v,
            pure::Verdict::Left {
                reason: pure::LeftReason::TooDeep
            },
            "{family} at {levels} levels"
        );
        assert_eq!(
            pure::hooks::library_calls(),
            before,
            "{family}: the library was called"
        );
    }
}

/// The danger and what stops it, shown without risking the suite: a bracket-free chain
/// the element merge descends, as long as the size cap allows, passes the bracket and
/// indentation count. Given to the library alone (no walk first), on a 1 MiB stack, it
/// overflows (in a child process, which dies of it): the recursion is real. On the
/// production stack the library's own counter stops it and the file is left as too deep.
/// Through the guarded `resolve`, in this process, the walk leaves it first.
#[test]
#[ignore = "slow (about 48 s in a debug build): run with `-- --ignored` after any change to the \
            vendored crates or to `resolve/`"]
fn a_bracket_free_chain_is_stopped_by_the_librarys_counter() {
    for family in DESCENDED {
        let levels = levels_at_size_cap(family);
        let c = case(family, levels).expect("a case");
        assert!(
            ![&c.base, &c.ours, &c.theirs]
                .into_iter()
                .any(|t| pure::too_deep(t)),
            "{family}: the bracket count alone would leave it"
        );
        assert_eq!(
            probe(family, levels, 1 << 20),
            Probe::Overflowed,
            "{family} at {levels} levels on 1 MiB, the library alone"
        );
        assert_eq!(
            probe(family, levels, pure::STACK_BYTES),
            Probe::Survived("TooDeep"),
            "{family} at {levels} levels on the production stack, the library alone"
        );
        let before = pure::hooks::library_calls();
        let v = pure::resolve(
            c.base.as_bytes(),
            c.ours.as_bytes(),
            c.theirs.as_bytes(),
            c.path,
        );
        assert_eq!(
            v,
            pure::Verdict::Left {
                reason: pure::LeftReason::TooDeep
            },
            "{family}"
        );
        assert_eq!(pure::hooks::library_calls(), before, "{family}");
    }
}

/// A version written to drive the parser's error recovery (`"` up to the size cap, in a
/// `.js` file; seconds to parse) is left as too slow once the guard's parses pass
/// [`PARSE_BUDGET`](super::PARSE_BUDGET), before the library runs. The run's limit or
/// cancel, said while the guard parses, stops the parse at once.
#[test]
fn a_slow_parse_is_stopped_by_the_budget_and_by_the_run() {
    let side = |last: &str| format!("{}\nx = {last}\n", "\"".repeat(pure::MAX_SIDE_BYTES - 16));
    let (b, o, t) = (side("1"), side("2"), side("3"));
    let before = pure::hooks::library_calls();
    let start = Instant::now();
    let v = pure::resolve(b.as_bytes(), o.as_bytes(), t.as_bytes(), "slow.js");
    let took = start.elapsed();
    assert_eq!(
        v,
        pure::Verdict::Left {
            reason: pure::LeftReason::TooSlow
        }
    );
    assert!(
        took < super::PARSE_BUDGET + Duration::from_secs(1),
        "{took:?}"
    );
    assert_eq!(pure::hooks::library_calls(), before);
    // In time when asked on the caller's thread before the guard, out of time on the
    // resolver's thread, where the guard parses.
    let start = Instant::now();
    let v = pure::resolve_within(b.as_bytes(), o.as_bytes(), t.as_bytes(), "slow.js", &|| {
        std::thread::current().name() == Some("memegit-auto-resolve")
    });
    assert_eq!(
        v,
        pure::Verdict::Left {
            reason: pure::LeftReason::OutOfTime
        }
    );
    assert!(
        start.elapsed() < Duration::from_millis(500),
        "{:?}",
        start.elapsed()
    );
    assert_eq!(pure::hooks::library_calls(), before);
}

/// A thread that cannot be started (a stack no system reserves) is its own reason.
#[test]
fn a_thread_that_cannot_start_is_no_thread() {
    assert_eq!(
        pure::on_own_thread_with(1 << 50, || 1),
        Err(pure::LeftReason::NoThread)
    );
    assert_eq!(pure::on_own_thread_with(1 << 20, || 1), Ok(1));
}

/// The library's counter, cheaply, in this process: the library alone (no tree walk first)
/// merges a chain whose merge stays within [`MAX_TREE_DEPTH`](super::MAX_TREE_DEPTH) levels,
/// and leaves the chain one level deeper as too deep.
#[test]
fn the_librarys_counter_stops_one_level_past_the_cap() {
    let family = "ts-member-both";
    let alone = |n: usize| {
        let c = case(family, n).expect("a case");
        let lang = pure::language(c.path).expect("a language");
        pure::on_own_thread_with(pure::STACK_BYTES, || {
            pure::merge(lang, c.path, [&c.base, &c.ours, &c.theirs])
        })
        .expect("no panic")
    };
    let too_deep = pure::Verdict::Left {
        reason: pure::LeftReason::TooDeep,
    };
    // The first level count the counter stops, by bisection.
    let (mut lo, mut hi) = (super::MAX_TREE_DEPTH / 2, 2 * super::MAX_TREE_DEPTH);
    assert_ne!(alone(lo), too_deep);
    assert_eq!(alone(hi), too_deep);
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if alone(mid) == too_deep {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    assert!(
        matches!(alone(lo), pure::Verdict::Resolved { .. }),
        "{lo} levels"
    );
    // Within a few levels of the cap: the fragment's root sits a few levels below the file's.
    assert!(
        hi.abs_diff(super::MAX_TREE_DEPTH) < 16,
        "stops at {hi} levels"
    );
}

/// The library's bound and the app's are one constant.
#[test]
fn the_librarys_bound_is_the_tree_cap() {
    assert_eq!(weave_core::MAX_MERGE_DEPTH, super::MAX_TREE_DEPTH);
    assert_eq!(super::MAX_TREE_DEPTH, 1024);
}

/// Measures the stack the library and the judge need with the element merge held at its
/// counter: for each family the merge descends, chains and the bracketed ones, at 2,000
/// levels (past the counter), the smallest stack (to 64 KiB) on which the library alone
/// runs to its end, found by bisection in child processes, and that over the counter's
/// 1,024 levels. Run by hand (minutes, debug or `--release`):
/// `MEMEGIT_DEPTH_MEASURE=1 cargo test -p memegit-core --lib
/// resolve::depth::tests::measure_counted -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, run by hand with MEMEGIT_DEPTH_MEASURE=1"]
fn measure_counted() {
    if !measuring() {
        return;
    }
    for family in DESCENDED.iter().chain(&[
        "ts-array-both",
        "ts-object-both",
        "py-array-both",
        "py-object-both",
        "go-paren-both",
    ]) {
        let levels = 2_000;
        let (mut lo, mut hi) = (64usize << 10, pure::STACK_BYTES);
        let at_hi = probe(family, levels, hi);
        if !matches!(at_hi, Probe::Survived(_)) {
            println!("COUNTED {family}: {at_hi:?} on the production stack");
            continue;
        }
        while hi - lo > 64 << 10 {
            let mid = lo + (hi - lo) / 2;
            if matches!(probe(family, levels, mid), Probe::Survived(_)) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        println!(
            "COUNTED {family}: {at_hi:?}, needs {} KiB, {} bytes per counted level",
            hi >> 10,
            hi / super::MAX_TREE_DEPTH
        );
    }
}

/// The inputs named one by one: a 100,000-term `a+b+…` chain, a long `a.b.c…` chain, a
/// deep `else if` ladder, nested template strings and f-strings (their `${`/`{` count as
/// brackets), and deep brackets in JSON and TOML; each is left as too deep. YAML is not
/// tried at all.
#[test]
fn the_named_deep_inputs_are_left_as_too_deep() {
    let too_deep = pure::Verdict::Left {
        reason: pure::LeftReason::TooDeep,
    };
    let in_fn = |body: &str| format!("function g() {{\n  return {body};\n}}\n");
    let chain = format!("(b +\n    c){}", "+a".repeat(100_000));
    let cases: Vec<(&str, String, String, String)> = vec![
        (
            "chain.ts",
            in_fn(&chain),
            in_fn(&chain.replacen('b', "d", 1)),
            in_fn(&chain.replacen("c)", "e)", 1)),
        ),
        {
            let c = case("py-member-both", 100_000).expect("a case");
            ("member.py", c.base, c.ours, c.theirs)
        },
        {
            let c = case("ts-elseif-both", 2_000).expect("a case");
            ("ladder.ts", c.base, c.ours, c.theirs)
        },
        {
            let t = |leaf: &str| {
                format!(
                    "const t = {}{leaf}{};\n",
                    "`${".repeat(300),
                    "}`".repeat(300)
                )
            };
            ("template.ts", t("a"), t("b"), t("c"))
        },
        {
            let f = |leaf: &str| format!("x = {}{leaf}{}\n", "f\"{".repeat(300), "}\"".repeat(300));
            ("fstring.py", f("a"), f("b"), f("c"))
        },
        {
            let c = case("json-array-both", 300).expect("a case");
            ("deep.json", c.base, c.ours, c.theirs)
        },
        {
            let c = case("toml-array-both", 300).expect("a case");
            ("deep.toml", c.base, c.ours, c.theirs)
        },
    ];
    for (path, b, o, t) in &cases {
        let v = pure::resolve(b.as_bytes(), o.as_bytes(), t.as_bytes(), path);
        assert_eq!(&v, &too_deep, "{path}");
    }
    let y = |leaf: &str| format!("a: {}{leaf}{}\n", "[".repeat(10_000), "]".repeat(10_000));
    let v = pure::resolve(
        y("1").as_bytes(),
        y("2").as_bytes(),
        y("3").as_bytes(),
        "deep.yaml",
    );
    assert!(matches!(v, pure::Verdict::Left { .. }), "{v:?}");
}

/// Rust's nested block comments nest only in the comment's token, never in the tree:
/// 100,000 deep is no deeper a tree than one, and the whole guarded `resolve` runs on
/// it to its end (in a child, in case it did not).
#[test]
fn nested_comments_are_not_a_deep_tree_and_do_not_overflow() {
    let comment = format!("{}x{}", "/*".repeat(100_000), "*/".repeat(100_000));
    let file = |leaf: &str| format!("fn f() -> i32 {{\n    {comment}\n    {leaf}\n}}\n");
    assert!(super::tree_depth("c.rs", &file("1"), usize::MAX) < 10);
    assert!(matches!(
        probe_guarded("rs-comment-both", 100_000),
        Probe::Survived(_)
    ));
}

/// The stack fits the cap: a chain exactly [`MAX_TREE_DEPTH`] levels deep, which the
/// element merge descends level by level, resolves through the guarded `resolve` on the
/// production thread (a debug build, whose frames are the largest; in a child, so that a
/// stack too small fails this test and not the suite); one level more is left. The worst
/// cost per level, arrays and objects, cannot reach the tree cap past the bracket count:
/// at the bracket count's limit they resolve too.
#[test]
fn a_version_exactly_at_the_cap_resolves_on_the_resolvers_thread() {
    for family in DESCENDED {
        let at_cap = (1..=super::MAX_TREE_DEPTH)
            .rev()
            .find(|&n| deepest(&case(family, n).expect("a case")) <= super::MAX_TREE_DEPTH)
            .expect("a level count");
        assert_eq!(
            deepest(&case(family, at_cap).expect("a case")),
            super::MAX_TREE_DEPTH
        );
        assert_eq!(
            probe_guarded(family, at_cap),
            Probe::Survived("Resolved"),
            "{family}"
        );
        let c = case(family, at_cap + 1).expect("a case");
        let v = pure::resolve(
            c.base.as_bytes(),
            c.ours.as_bytes(),
            c.theirs.as_bytes(),
            c.path,
        );
        assert_eq!(
            v,
            pure::Verdict::Left {
                reason: pure::LeftReason::TooDeep
            },
            "{family}"
        );
    }
    // 255 levels and the pair's own bracket: 256, the bracket count's limit.
    for family in [
        "ts-array-both",
        "ts-object-both",
        "py-array-both",
        "py-object-both",
    ] {
        assert_eq!(
            probe_guarded(family, pure::MAX_DEPTH - 1),
            Probe::Survived("Resolved"),
            "{family}"
        );
    }
}

/// Every file the app's own repository holds, its vendored crates and its JavaScript
/// dependencies: the deepest syntax trees, against [`MAX_TREE_DEPTH`]. Run by hand with
/// `MEMEGIT_DEPTH_ROOTS` naming the folders, comma-separated.
#[test]
#[ignore = "a measurement, run by hand"]
fn survey() {
    let roots = std::env::var("MEMEGIT_DEPTH_ROOTS").unwrap_or_default();
    let mut all: Vec<(usize, String)> = Vec::new();
    let mut dirs: Vec<std::path::PathBuf> = roots.split(',').map(Into::into).collect();
    let start = Instant::now();
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                dirs.push(p);
                continue;
            }
            let name = p.to_string_lossy().to_string();
            if !kind.is_file() || pure::language(&name) != Ok(pure::Lang::Code) {
                continue;
            }
            if e.metadata()
                .map_or(true, |m| m.len() as usize > pure::MAX_SIDE_BYTES)
            {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&p) else {
                continue;
            };
            all.push((super::tree_depth(&name, &text, usize::MAX), name));
        }
    }
    all.sort();
    println!("SURVEY {} files in {:?}", all.len(), start.elapsed());
    for (d, name) in all.iter().rev().take(15) {
        println!("SURVEY {d} {name}");
    }
}

/// What the guard costs against the whole `resolve`, on the files `MEMEGIT_DEPTH_FILES`
/// names (comma-separated paths): each file is the base, ours inserts a comment line a
/// third of the way down and theirs one two thirds down; best of 3 each. Prints each
/// file's times, then the medians and the slowest guard. Run by hand, debug or
/// `--release`.
#[test]
#[ignore = "a measurement, run by hand"]
fn guard_cost() {
    let files = std::env::var("MEMEGIT_DEPTH_FILES").unwrap_or_default();
    let (mut guards, mut wholes) = (Vec::new(), Vec::new());
    for file in files.split(',').filter(|f| !f.is_empty()) {
        let Ok(base) = std::fs::read_to_string(file) else {
            continue;
        };
        let lines: Vec<&str> = base.split_inclusive('\n').collect();
        let mark = if file.ends_with(".py") { "#" } else { "//" };
        let insert = |at: usize, word: &str| {
            let mut out = String::new();
            for (i, line) in lines.iter().enumerate() {
                if i == at {
                    out.push_str(&format!("{mark} {word}\n"));
                }
                out.push_str(line);
            }
            out
        };
        let ours = insert(lines.len() / 3, "ours");
        let theirs = insert(2 * lines.len() / 3, "theirs");
        let path = file.rsplit('/').next().unwrap_or(file);
        let Ok(lang) = pure::language(path) else {
            continue;
        };
        let best = |work: &dyn Fn()| {
            (0..3)
                .map(|_| {
                    let start = Instant::now();
                    work();
                    start.elapsed()
                })
                .min()
                .unwrap_or_default()
        };
        let guard = best(&|| {
            std::hint::black_box(super::refusal(lang, path, [&base, &ours, &theirs], &|| {
                false
            }));
        });
        let whole = best(&|| {
            std::hint::black_box(pure::resolve(
                base.as_bytes(),
                ours.as_bytes(),
                theirs.as_bytes(),
                path,
            ));
        });
        println!(
            "COST {file} ({} bytes): guard {guard:?}, whole resolve {whole:?}",
            base.len()
        );
        guards.push(guard);
        wholes.push(whole);
    }
    let total_guard: Duration = guards.iter().sum();
    let total_whole: Duration = wholes.iter().sum();
    guards.sort();
    wholes.sort();
    if let (Some(g), Some(w)) = (guards.get(guards.len() / 2), wholes.get(wholes.len() / 2)) {
        println!(
            "COST {} files: guard median {g:?}, slowest {:?}; whole median {w:?}; guard \
             {total_guard:?} of {total_whole:?} in all",
            guards.len(),
            guards.last().copied().unwrap_or_default()
        );
    }
}

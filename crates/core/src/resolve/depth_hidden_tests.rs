//! Depth hidden from the guard's tree walk: nesting written inside a string or a comment,
//! which the whole file's syntax tree holds as one token, but which the library reads as
//! code once it cuts a member out by its lines and parses the member on its own (the
//! member's lines start inside the string or comment). The element merge then descends
//! the re-parsed chain one call per level; its own depth counter
//! (`weave_core::MAX_MERGE_DEPTH`) is what stops it, and the file is left as too deep.
//!
//! Every input runs in a child copy of this test binary, a batch per child, so that an
//! overflow ends the child and fails the test, never the suite.

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::super::pure;
use super::tests::{Case, construct, shown};

/// The variable a child reads its batch from: `test name|first|end`.
const BATCH_VAR: &str = "MEMEGIT_DEPTH_HIDDEN";

/// Every ending the element merge takes (`elements.rs` `lang`): JavaScript and TypeScript,
/// Python and Go.
const MERGED_BY_ELEMENT: &[&str] = &[
    "ts", "mts", "cts", "tsx", "js", "jsx", "mjs", "cjs", "py", "pyi", "go",
];

/// One ending per compiled-in grammar, for the sweep.
const GRAMMARS: &[&str] = &["ts", "tsx", "js", "py", "go", "rs", "java"];

/// The string and comment forms of the language of `ending`.
fn forms(ending: &str) -> &'static [&'static str] {
    match ending {
        "py" | "pyi" => &["single-quoted", "double-quoted"],
        "go" => &["raw-string", "comment"],
        "rs" => &["raw-string", "comment"],
        "java" => &["text-block", "comment"],
        _ => &["template", "comment"],
    }
}

/// A file of `ending` whose second member hides `hidden` (lines after the first carry
/// their own indentation) inside the string or comment `form`, written so that the line
/// `hidden` starts on reads, at the members' indentation, as a member of its own.
fn file(ending: &str, form: &str, hidden: &str) -> String {
    match (ending, form) {
        ("py" | "pyi", "single-quoted") => {
            format!("class K:\n    a = '''\n    q = {hidden}\n    '''\n    z = 1\n")
        }
        ("py" | "pyi", _) => {
            format!("class K:\n    a = \"\"\"\n    q = {hidden}\n    \"\"\"\n    z = 1\n")
        }
        ("go", "raw-string") => format!(
            "package p\n\nvar X = map[string]string{{\n\t\"a\": `\n\tq := {hidden}\n\t`,\n\t\
             \"z\": \"1\",\n}}\n"
        ),
        ("go", _) => format!(
            "package p\n\nvar X = map[string]string{{\n\t\"a\": \"1\", /*\n\tq := {hidden}\n\t\
             */\n\t\"z\": \"1\",\n}}\n"
        ),
        ("rs", "raw-string") => format!(
            "fn f() {{\n    let a = r#\"\n    q = {hidden};\n    \"#;\n    let z = 1;\n}}\n"
        ),
        ("rs", _) => {
            format!("fn f() {{\n    let a = 1; /*\n    q = {hidden};\n    */\n    let z = 1;\n}}\n")
        }
        ("java", "text-block") => format!(
            "class C {{\n  String a = \"\"\"\n  q = {hidden};\n  \"\"\";\n  int z = 1;\n}}\n"
        ),
        ("java", _) => {
            format!("class C {{\n  int a = 1; /*\n  q = {hidden};\n  */\n  int z = 1;\n}}\n")
        }
        (_, "template") => format!("const X = {{\n  a: `\n  q: {hidden};\n  `,\n  z: 1,\n}};\n"),
        _ => format!("const X = {{\n  a: 1, /*\n  q: {hidden};\n  */\n  z: 1,\n}};\n"),
    }
}

/// Three versions of a file hiding `chain(x, y)`: ours changes the first leaf, theirs the
/// second, on two lines (what makes the element merge descend).
fn three(ending: &str, form: &str, chain: &dyn Fn(&str, &str) -> String) -> Case {
    let path: &'static str = Box::leak(format!("hidden.{ending}").into_boxed_str());
    Case {
        path,
        base: file(ending, form, &chain("b", "c")),
        ours: file(ending, form, &chain("d", "c")),
        theirs: file(ending, form, &chain("b", "e")),
    }
}

/// The innermost pair, on two lines, its second line indented past every member.
fn pair(x: &str, y: &str) -> String {
    format!("({x} +\n        {y})")
}

/// The most `unit`s a hidden chain of `ending` and `form` takes within the size cap.
fn units_at_size_cap(ending: &str, form: &str, unit: &str, before: bool) -> usize {
    let size = |n: usize| {
        let c = three(ending, form, &|x, y| chain(unit, n, before, x, y));
        c.base.len().max(c.ours.len()).max(c.theirs.len())
    };
    (pure::MAX_SIDE_BYTES - size(0)) / unit.len()
}

/// `n` `unit`s before the pair (a prefix operator) or after it (`+a`, `.a`).
fn chain(unit: &str, n: usize, before: bool, x: &str, y: &str) -> String {
    if before {
        format!("{}{}", unit.repeat(n), pair(x, y))
    } else {
        format!("{}{}", pair(x, y), unit.repeat(n))
    }
}

/// The review's inputs, named: in every ending the element merge takes and each of its
/// string and comment forms, an `+a` chain of 80,000 levels (which overflowed the
/// resolver's stack in a debug build), and at the size cap, one byte a level, `!` (`-` in
/// Python, which has no `!`) and two bytes a level, `+a`, each in the first form.
fn named() -> Vec<(String, Case)> {
    let mut all = Vec::new();
    for ending in MERGED_BY_ELEMENT {
        for form in forms(ending) {
            all.push((
                format!("{ending} {form} +a x 80000"),
                three(ending, form, &|x, y| chain("+a", 80_000, false, x, y)),
            ));
        }
    }
    all
}

/// The size-cap inputs of [`named`]'s comment.
fn at_size_cap() -> Vec<(String, Case)> {
    let mut all = Vec::new();
    for ending in MERGED_BY_ELEMENT {
        let form = forms(ending)[0];
        let bang = if ending.starts_with("py") { "-" } else { "!" };
        for (unit, before) in [(bang, true), ("+a", false)] {
            let n = units_at_size_cap(ending, form, unit, before);
            all.push((
                format!("{ending} {form} {unit} x {n}"),
                three(ending, form, &|x, y| chain(unit, n, before, x, y)),
            ));
        }
    }
    all
}

/// How deep the sweep nests each family: well past the counter's cap, short of the size
/// cap for every family.
const SWEEP_LEVELS: usize = 5_000;

/// The sweep: for each compiled-in grammar, every deep family of that language (the
/// constructs of `depth_tests.rs`, both sides editing the innermost pair) hidden in each of
/// its string and comment forms.
fn sweep() -> Vec<(String, Case)> {
    let mut all = Vec::new();
    for ending in GRAMMARS {
        let lang = if *ending == "tsx" { "ts" } else { ending };
        for kind in [
            "paren",
            "array",
            "object",
            "member",
            "binary",
            "unary",
            "ternary",
            "assign",
            "arrow",
            "void",
            "lambda",
            "elseif",
            "generic",
            "reference",
        ] {
            if construct(lang, kind, 1, 0).is_none() {
                continue;
            }
            let side = |v: usize| {
                construct(lang, kind, SWEEP_LEVELS, v)
                    .expect("a construct")
                    .0
            };
            let [b, o, t] = [side(0), side(1), side(2)];
            for form in forms(ending) {
                let path: &'static str = Box::leak(format!("hidden.{ending}").into_boxed_str());
                all.push((
                    format!("{ending} {form} {kind} x {SWEEP_LEVELS}"),
                    Case {
                        path,
                        base: file(ending, form, &b),
                        ours: file(ending, form, &o),
                        theirs: file(ending, form, &t),
                    },
                ));
            }
        }
    }
    all
}

/// The inputs of the test `test`.
fn inputs(test: &str) -> Vec<(String, Case)> {
    match test {
        "named" => named(),
        "at_size_cap" => at_size_cap(),
        // The cheapest of them (about 4 s in a debug build), `!` in a TypeScript template
        // literal, which overflowed the resolver's stack before the library's counter.
        "one_at_size_cap" => at_size_cap().into_iter().take(1).collect(),
        _ => sweep(),
    }
}

/// What became of each input: its verdict in one word, or how its child ended.
fn run(test: &str) -> Vec<(String, String)> {
    let all = inputs(test);
    let mut out = Vec::new();
    let batch = 6;
    let mut first = 0;
    while first < all.len() {
        let end = (first + batch).min(all.len());
        let mut child = Command::new(std::env::current_exe().expect("the test binary"))
            .args([
                "--exact",
                "resolve::depth::hidden_tests::child",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(BATCH_VAR, format!("{test}|{first}|{end}"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("a child");
        let start = Instant::now();
        let ended = loop {
            if child.try_wait().expect("the child's state").is_some() {
                break true;
            }
            if start.elapsed() > Duration::from_secs(150) {
                let _ = child.kill();
                break false;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let output = child.wait_with_output().expect("the child's output");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let mut done = 0;
        for line in stdout.lines() {
            // The first verdict shares its line with the harness's `test … ` line.
            if let Some((_, word)) = line.split_once("HIDDEN-VERDICT ") {
                out.push((all[first + done].0.clone(), word.to_owned()));
                done += 1;
            }
        }
        if first + done < end {
            let how = if !ended {
                "TimedOut"
            } else if stderr.contains("has overflowed its stack") {
                "Overflowed"
            } else {
                "Died"
            };
            out.push((all[first + done].0.clone(), how.to_owned()));
            done += 1;
        }
        first += done;
    }
    out
}

/// The child side of [`run`]: runs only when the parent set [`BATCH_VAR`].
#[test]
#[ignore = "run by `run` in a child process"]
fn child() {
    let Ok(spec) = std::env::var(BATCH_VAR) else {
        return;
    };
    let mut parts = spec.split('|');
    let test = parts.next().expect("a test");
    let first: usize = parts.next().and_then(|s| s.parse().ok()).expect("first");
    let end: usize = parts.next().and_then(|s| s.parse().ok()).expect("end");
    for (_, c) in inputs(test).into_iter().take(end).skip(first) {
        let v = pure::resolve(
            c.base.as_bytes(),
            c.ours.as_bytes(),
            c.theirs.as_bytes(),
            c.path,
        );
        println!("HIDDEN-VERDICT {}", shown(&v));
    }
}

/// Every input of `test` is left as too deep, with the process alive. Left at all, for
/// what nothing descends: an ending the element merge does not take, and a Go `if`
/// ladder (a statement, which a fragment cut out of a map literal cannot parse as).
fn assert_left_too_deep(test: &str) {
    let results = run(test);
    assert_eq!(results.len(), inputs(test).len());
    let wrong: Vec<_> = results
        .iter()
        .filter(|(name, word)| {
            let ending = name.split(' ').next().unwrap_or("");
            let statement = ending == "go" && name.contains(" elseif ");
            if MERGED_BY_ELEMENT.contains(&ending) && !statement {
                word != "TooDeep"
            } else {
                matches!(
                    word.as_str(),
                    "Resolved" | "Overflowed" | "Died" | "TimedOut"
                )
            }
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "{} of {}: {wrong:#?}",
        wrong.len(),
        results.len()
    );
}

/// The guard's walk sees none of this depth: the whole file's tree is shallow.
#[test]
fn the_tree_walk_does_not_see_hidden_depth() {
    for (name, c) in named().into_iter().step_by(3) {
        assert!(
            super::tree_depth(c.path, &c.base, usize::MAX) < 16,
            "{name}"
        );
    }
}

#[test]
#[ignore = "slow (about a minute in a debug build): run with `-- --ignored` after any change to \
            the vendored crates or to `resolve/`"]
fn a_hidden_chain_in_every_ending_and_form_is_left_as_too_deep() {
    assert_left_too_deep("named");
}

#[test]
#[ignore = "slow (about a minute in a debug build): run with `-- --ignored` after any change to \
            the vendored crates or to `resolve/`"]
fn a_hidden_chain_at_the_size_cap_is_left_as_too_deep() {
    assert_left_too_deep("at_size_cap");
}

/// The end-to-end proof in the default run: one hidden chain at the size cap, which
/// overflowed the stack before the library's counter, is left and the process lives.
#[test]
fn one_hidden_chain_at_the_size_cap_is_left_as_too_deep() {
    assert_left_too_deep("one_at_size_cap");
}

#[test]
fn every_deep_family_hidden_in_a_string_or_comment_is_left() {
    assert_left_too_deep("sweep");
}

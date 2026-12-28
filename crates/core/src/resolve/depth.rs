//! How deep a version nests, and how long its parse may take: the early refusal that
//! leaves a file too deep for the resolver's stack before the library is called.
//!
//! What keeps file content from overflowing the stack is not this measure but a bound in
//! the library itself. The vendored library's one recursion that file content can drive
//! without limit, `weave-core`'s element merge (`merge_node` and `merge_collection`, for Go,
//! JavaScript, TypeScript and Python), goes one call further down for every level of a
//! tree where both sides changed something below. It runs not only on the versions'
//! trees but on fragments it cuts out by line ranges and parses on their own, and a range
//! that starts inside a string or a comment parses as code the whole file's tree holds as
//! one token: no measure of the versions can see that depth. So the library counts its own
//! depth (`weave_core::MAX_MERGE_DEPTH`, a `GitPerseus:` change listed in
//! `vendor/README.md`), refuses past [`MAX_TREE_DEPTH`], and says so
//! (`weave_core::merge_went_too_deep`); the file is then left as
//! [`LeftReason::TooDeep`](super::pure::LeftReason::TooDeep). The other recursions the
//! merge reaches are bounded by what is named in `docs/architecture/auto-resolve.md` ("The
//! depth guard"): parser limits for JSON and TOML, the bracket count (`pure::MAX_DEPTH`),
//! and fixed small depths.
//!
//! This walk is the cheap, early refusal for depth the versions show: each version is
//! parsed with the function and grammar the library uses (`sem_core`'s
//! `language_config_for_content`, and its parse; tree-sitter keeps its own stacks on the
//! heap) and its tree walked with a cursor, which keeps its path on the heap too. A version
//! deeper than [`MAX_TREE_DEPTH`] is left before the library runs. It can under-count what
//! the library will descend (the hidden depth above); the counter is the guarantee.
//!
//! The parses are bounded in time: [`PARSE_BUDGET`] for the three together, and the run's
//! own limit and cancel, asked as the parse goes (tree-sitter's progress callback). A file
//! whose parses run past the budget is left as
//! [`LeftReason::TooSlow`](super::pure::LeftReason::TooSlow) before the library runs.
//!
//! JSON and TOML are not walked: their parsers refuse deep documents before any value is
//! built (`serde_json` at 128 levels, `toml`'s parser at 80 levels of arrays, inline
//! tables or dotted key parts), and `pure`'s bracket count (`MAX_DEPTH`) leaves deeper
//! brackets first anyway.

use std::time::{Duration, Instant};

use sem_core::parser::plugins::code::{language_config_for_content, parse_tree_until};

use super::pure::{Lang, LeftReason};

/// The deepest the library's element merge descends, and the deepest syntax tree tried:
/// the library's own bound, `weave_core::MAX_MERGE_DEPTH` (1,024). 2.8 times the deepest
/// real file found: of 23,496 files (the app's own sources, its vendored crates, its
/// JavaScript dependencies and the Rust crates of a local Cargo registry), lightningcss's
/// `ast.d.ts`, a union of some 360 types, is 361 levels deep, and every other file is
/// within 220 (`survey`).
///
/// The stack it needs: every recursion the merge can drive by file content, each bound
/// times its worst measured cost, all on the resolver's own thread (the library cuts and
/// re-parses its fragments on the thread that called it and starts none of its own),
/// against that thread's [`STACK_BYTES`](super::pure::STACK_BYTES) = 96 MiB:
///
/// - the element merge held at this cap (`depth_tests.rs`, `measure_counted`: the smallest
///   stack on which the library alone runs to its end at 2,000 levels): 14,166 KiB in a
///   debug build for nested arrays, the worst kind of level (objects 8,842 KiB, any chain
///   3,469 KiB), so at most 13.9 MiB, a safety factor of 6.9; 2,654 KiB with `cargo test
///   --release`;
/// - `toml`'s parser: at most 80 levels (its own limit) × 20,164 bytes (inline tables,
///   debug) = 1.6 MiB;
/// - `serde_json`: at most 128 levels × under 26 bytes;
/// - the element merge's `terminates` (JavaScript `case` blocks): at most 256 levels, the
///   bracket count over the whole text, of a small frame.
///
/// Not measured: the app's own release build (it uses the same profile as `cargo test
/// --release`, fat LTO and one codegen unit, but is another binary), and anything on
/// Windows.
pub const MAX_TREE_DEPTH: usize = weave_core::MAX_MERGE_DEPTH;

/// How long the guard's three parses may take together. Of nine real files of 213 to
/// 294 KB, the slowest (Tailwind's `dist/lib.js`) takes 98 ms for the three with `cargo test
/// --release` and 395 ms in a debug build (`depth_tests.rs`, `guard_cost`); the median of
/// a hundred of this repository's own files is 1.2 ms. A version written to drive the
/// parser's error recovery (300 KiB of `"` in a `.js` file) took 4.2 s, and the whole
/// resolve 13 s. Two seconds clears the real files 20 times over in release and 5 times in
/// debug.
pub const PARSE_BUDGET: Duration = Duration::from_secs(2);

/// Why the guard leaves the file at `path`, checked as `lang`, or `None` to go on: one of
/// `texts` (base, ours, theirs) is deeper than [`MAX_TREE_DEPTH`] (`TooDeep`), its parses
/// ran past [`PARSE_BUDGET`] (`TooSlow`), or `expired` (the run's limit or cancel) said
/// yes while they ran (`OutOfTime`). Code only; see the module's comment for data.
pub(super) fn refusal(
    lang: Lang,
    path: &str,
    texts: [&str; 3],
    expired: &dyn Fn() -> bool,
) -> Option<LeftReason> {
    if lang != Lang::Code {
        return None;
    }
    let budget = Instant::now() + PARSE_BUDGET;
    let mut why = None;
    let mut stop = || {
        if expired() {
            why = Some(LeftReason::OutOfTime);
        } else if Instant::now() >= budget {
            why = Some(LeftReason::TooSlow);
        }
        why.is_some()
    };
    for text in texts {
        match tree_depth_until(path, text, MAX_TREE_DEPTH, &mut stop) {
            Some(depth) if depth > MAX_TREE_DEPTH => return Some(LeftReason::TooDeep),
            Some(_) => {}
            None => return Some(why.unwrap_or(LeftReason::TooSlow)),
        }
    }
    None
}

/// The depth of the syntax tree the library's parser gives `text` for `path`: the root is
/// 1, each child (named or not) one more than its parent. The walk stops once past
/// `stop_above`, answering `stop_above + 1`. 0 when no tree is made (no grammar for the
/// path); `None` when `stop` stopped the parse.
pub(super) fn tree_depth_until(
    path: &str,
    text: &str,
    stop_above: usize,
    stop: &mut dyn FnMut() -> bool,
) -> Option<usize> {
    let Some(config) = language_config_for_content(text, path) else {
        return Some(0);
    };
    let mut stopped = false;
    let tree = parse_tree_until(config, text, &mut || {
        stopped = stop();
        stopped
    });
    let Some(tree) = tree else {
        return (!stopped).then_some(0);
    };
    let mut cursor = tree.walk();
    let (mut depth, mut deepest) = (1usize, 1usize);
    loop {
        if cursor.goto_first_child() {
            depth += 1;
            if depth > deepest {
                deepest = depth;
                if deepest > stop_above {
                    return Some(deepest);
                }
            }
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return Some(deepest);
            }
            depth -= 1;
        }
    }
}

/// [`tree_depth_until`] with no stop (tests and measurements).
#[cfg(test)]
pub(super) fn tree_depth(path: &str, text: &str, stop_above: usize) -> usize {
    tree_depth_until(path, text, stop_above, &mut || false).unwrap_or(0)
}

#[cfg(test)]
#[path = "depth_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "depth_hidden_tests.rs"]
mod hidden_tests;

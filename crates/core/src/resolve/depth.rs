//! How deep a version nests, measured without recursing: the guard that keeps a file's
//! content from overflowing the stack of the thread the library runs on.
//!
//! The vendored library recurses over the syntax tree of the conflicted files, with no
//! cap of its own. The deepest of those recursions, `weave-core`'s element merge
//! (`merge_node` and `merge_collection`, for Go, JavaScript, TypeScript and Python), goes
//! one call further down for every level of the tree where both sides changed something
//! below, and any nesting makes such a level: brackets, but also `a + b + …`, `a.b.c…`,
//! `!!!a`, `a ? b : c ? …`, `a => b => …`, `A<A<…>>`, `not not …`, `lambda: lambda: …`,
//! which nest in the tree with at most one bracket in the text. A stack overflow cannot
//! be caught: the whole app would quit. So each version's tree depth is measured first,
//! and a version deeper than [`MAX_TREE_DEPTH`] is left for the person
//! ([`LeftReason::TooDeep`](super::pure::LeftReason::TooDeep)) before the library sees it.
//!
//! The measure parses the version with the same function and grammar the library uses
//! (`sem_core`'s `language_config_for_content` and `parse_tree`; tree-sitter's parser
//! keeps its own stacks on the heap) and walks the tree with a cursor, which keeps its path
//! on the heap too: nothing here uses stack per level. It counts every node the library
//! can visit (named or not), so a level the library recurses through is a level counted:
//! the measure cannot be lower than the library's tree recursion.
//!
//! JSON and TOML are not walked: their parsers refuse deep documents before any value is
//! built (`serde_json` at 128 levels, `toml`'s parser at 80 levels of arrays, inline
//! tables or dotted key parts), and `pure`'s bracket count (`MAX_DEPTH`) leaves deeper
//! brackets first anyway.
//!
//! What the stack must hold, measured (`depth_tests.rs`, `measure`, in a debug build,
//! whose frames are the largest): at most 20,164 bytes per level (TOML inline tables, in
//! `toml`'s own parser; arrays in the element merge take 13,797, objects 8,456, every
//! bracket-free chain 3,158). The arithmetic is at [`MAX_TREE_DEPTH`].

use sem_core::parser::plugins::code::{language_config_for_content, parse_tree};

use super::pure::Lang;

/// The deepest syntax tree tried. 2.8 times the deepest real file found: of 23,496 files
/// (the app's own sources, its vendored crates, its JavaScript dependencies and the Rust
/// crates of a local Cargo registry), lightningcss's `ast.d.ts`, a union of some 360
/// types, is 361 levels deep, and every other file is within 220 (`survey`).
///
/// The stack it needs, with the worst measured cost per level rounded up to 20 KiB:
/// `1,024 levels × 20 KiB = 20 MiB`. The library's thread has
/// [`STACK_BYTES`](super::pure::STACK_BYTES) = 96 MiB, a safety factor of 4.8: enough for
/// the merged output (which can join the nesting of both sides, so at most twice as deep)
/// with room left over, and for the frames of a release build, which are smaller.
pub const MAX_TREE_DEPTH: usize = 1024;

/// Whether `text`, a version of the file at `path` checked as `lang`, nests deeper than
/// [`MAX_TREE_DEPTH`] in its syntax tree (code only; see the module's comment for data).
pub(super) fn too_deep(lang: Lang, path: &str, text: &str) -> bool {
    lang == Lang::Code && tree_depth(path, text, MAX_TREE_DEPTH) > MAX_TREE_DEPTH
}

/// The depth of the syntax tree the library's parser gives `text` for `path`: the root is
/// 1, each child (named or not) one more than its parent. The walk stops once past
/// `stop_above`, answering `stop_above + 1`. 0 when no tree is made (no grammar for the
/// path, or a file the library does not parse either).
pub(super) fn tree_depth(path: &str, text: &str, stop_above: usize) -> usize {
    let Some(config) = language_config_for_content(text, path) else {
        return 0;
    };
    let Some(tree) = parse_tree(config, text) else {
        return 0;
    };
    let mut cursor = tree.walk();
    let (mut depth, mut deepest) = (1usize, 1usize);
    loop {
        if cursor.goto_first_child() {
            depth += 1;
            if depth > deepest {
                deepest = depth;
                if deepest > stop_above {
                    return deepest;
                }
            }
            continue;
        }
        loop {
            if cursor.goto_next_sibling() {
                break;
            }
            if !cursor.goto_parent() {
                return deepest;
            }
            depth -= 1;
        }
    }
}

#[cfg(test)]
#[path = "depth_tests.rs"]
mod tests;

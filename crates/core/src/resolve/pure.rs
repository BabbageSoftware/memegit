//! The merge and its guards: three texts and a path in, a [`Verdict`] out. No file
//! system, no Git, no environment, no thread: what runs is the vendored library's
//! `entity_merge_fmt` with plain Git-style markers and a host that grants nothing (never
//! `validate_merge`, which reads files), and the checks around it.
//!
//! A result is taken only when every rule below holds; otherwise the file is left exactly
//! as Git wrote it, with the first rule that failed as the reason:
//!
//! 1. the library reports no conflict and no warning, and did not fall back to a line
//!    merge ([`LeftReason::NotClean`]);
//! 2. no input and no output holds a line that reads as a conflict marker, read as the
//!    interface's conflict editor reads one ([`LeftReason::MarkerLine`]);
//! 3. the output's line endings and final-newline state are those of Git's `ours` side
//!    (the working tree's side); an added final newline is taken off again
//!    ([`LeftReason::LineEndings`]);
//! 4. both sides parse without a syntax error, and so does the output
//!    ([`LeftReason::DoesNotParse`]);
//! 5. neither side's change is whitespace only ([`LeftReason::WhitespaceOnly`]);
//! 6. no enum was changed differently on both sides, and no struct, union, enum or class in a file
//!    with a layout attribute (`#[repr(...)]`) ([`LeftReason::EnumOrLayout`]);
//! 7. the merge did not panic ([`LeftReason::Panicked`], caught) and stayed within the
//!    time limit ([`LeftReason::OutOfTime`]);
//! 8. no two members added to one parent by different sides assign the same literal
//!    value ([`LeftReason::SameValue`]);
//! 9. counted line by line, without trusting the library, the result keeps every change
//!    of both sides ([`LeftReason::LinesLost`]; [`lines_kept`]).
//!
//! The library and every parse of the sides and the result run on one thread of their
//! own with a [`STACK_BYTES`] stack, a panic caught ([`LeftReason::NoThread`] when it
//! cannot be started). A stack overflow cannot be caught, so nesting is bounded: the
//! library's element merge counts its own depth and refuses past
//! [`MAX_TREE_DEPTH`](super::depth::MAX_TREE_DEPTH) (`depth` explains the bound and the
//! stack's size), and a version nested deeper than [`MAX_DEPTH`] in brackets or
//! indentation, or deeper than that in its syntax tree, is left before the library sees
//! it; either way the file is left as [`LeftReason::TooDeep`]. The guard's parses are
//! bounded in time ([`LeftReason::TooSlow`]).
//!
//! Before any of those, a file is tried only when each version is at most
//! [`MAX_SIDE_BYTES`] ([`LeftReason::TooLarge`]), is UTF-8 text ([`LeftReason::NotText`]),
//! is not a lock file or a generated file ([`LeftReason::Generated`]), and its extension
//! is one the library merges and the app can check for rule 4 ([`LeftReason::NoGrammar`])
//! and not one the library declines ([`LeftReason::Declined`]).
//!
//! On rule 1: the library's `SiblingCoChange` finding (a class, object or enum both
//! sides changed at different members) is, in the library's own words, "advisory, never
//! a warning"; it does not leave a file, but the file carries it ([`Verdict::Resolved`]'s
//! `check`) and the person is told to check those parents. Rules 6 and 8 leave the enums,
//! layout types and same-valued members among those; the members it names become
//! [`Kept`] lines. When the library settles a file by its own rules (`RuleSettled`), only
//! the rules that keep both sides' text count as clean ([`KEEPS_BOTH`]).

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use sem_core::model::entity::SemanticEntity;
use sem_core::parser::plugins::create_default_registry;
use sem_core::parser::registry::ParserRegistry;
use serde::{Deserialize, Serialize};
use weave_core::host::Host;
use weave_core::validate::WarningKind;
use weave_core::{MarkerFormat, MergeResult, ResolutionStrategy};

/// The largest version of a file (base, ours or theirs) that is tried, in bytes. A
/// 900 KB file costs the library about a second and 0.4 GB; 300 KiB stays near a
/// tenth of a second.
pub const MAX_SIDE_BYTES: usize = 300 * 1024;

/// The deepest bracket nesting (`(`, `[`, `{`) tried; a version nested deeper is left
/// before the library sees it. Indentation counts too: more than `2 * MAX_DEPTH` leading
/// whitespace characters on a line (256 levels of two spaces).
pub const MAX_DEPTH: usize = 256;

/// The stack of the thread the guard and the library run on: stated here, not the blocking
/// pool's. Fits [`MAX_TREE_DEPTH`](super::depth::MAX_TREE_DEPTH) levels of the library's
/// deepest recursion at the worst measured cost per level several times over (the
/// arithmetic is at that constant). Only touched pages are ever committed: a merge that
/// nests little uses little.
pub const STACK_BYTES: usize = 96 << 20;

/// The library's own rules (`RuleSettled`) whose answer keeps both sides' text: the two
/// sides agree (`D0`), one side's text carries the other's edit (`D1`), or a union of
/// both sides' lines, keys or members (`D3`). The rest drop one side's layout (`D4`, `D6`)
/// and leave the file.
pub const KEEPS_BOTH: &[&str] = &[
    "D0 agreement",
    "D1 both carry the same edit",
    "D1 ours carries theirs",
    "D1 theirs carries ours",
    "D3 set union",
    "D3 changelog union",
    "D3 data key union",
    "D3 container insertion union",
];

/// What became of one conflicted file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// Every rule held: `text` is the whole file to write, `kept` what was kept from
    /// which side.
    Resolved {
        /// The whole file to write.
        text: String,
        /// What was kept, and from which side.
        kept: Vec<Kept>,
        /// The parents (a class, an object) where both sides changed members that sit side
        /// by side, which the library merged under its advisory: the person checks that
        /// they still fit together. Empty when there is none.
        check: Vec<String>,
    },
    /// The file is left as Git wrote it, for the first of these reasons.
    Left {
        /// The first rule that failed, or why the file was not tried.
        reason: LeftReason,
    },
}

/// Why a file was left as Git wrote it: a value for each rule in this file's header (two
/// for rule 7), and the reasons a file is not tried at all. Some are given only by the run
/// on the repository (`ops`), which sees Git's attributes, the working file and Git's
/// version; some by both.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum LeftReason {
    /// A version is larger than [`MAX_SIDE_BYTES`]; the library was not called.
    TooLarge,
    /// A version is binary or not valid UTF-8.
    NotText,
    /// The file's kind has no grammar the app merges and checks with.
    NoGrammar,
    /// The library declines the file's kind (it merges worse than Git's line merge).
    Declined,
    /// Rule 1: the library found a conflict, warned, or fell back to a line merge.
    NotClean,
    /// Rule 2: an input or the output has a line that reads as a conflict marker.
    MarkerLine,
    /// Rule 3: the output's line endings or final newline cannot be made those of the
    /// working tree's side, or (seen by the run on the repository) its byte-order mark or
    /// final line break is not the working file's.
    LineEndings,
    /// Rule 4: a side or the output does not parse.
    DoesNotParse,
    /// Rule 5: a side changed only whitespace.
    WhitespaceOnly,
    /// Rule 6: an enum changed differently on both sides, or, in a file with a layout
    /// attribute, a struct, union, enum or class so changed.
    EnumOrLayout,
    /// Rule 7: the library, or a check run on its thread, panicked (caught).
    Panicked,
    /// Rule 7: the run's time limit was reached, or the run was cancelled, before or during
    /// the merge.
    OutOfTime,
    /// Git converts the file when it writes it to the working tree (line endings, an
    /// encoding, a filter): the merged text cannot be written as it is.
    Converted,
    /// Git does not merge the file as text (`-merge`, a merge driver, `binary`, `-text`,
    /// `-diff`).
    NotTextMerge,
    /// The working file is not what Git's own merge of the three versions left (changed
    /// after the conflict, by hand or another tool).
    ChangedAfterConflict,
    /// Rule 9: the result would not keep every line change of both sides (counted line
    /// by line, without trusting the library).
    LinesLost,
    /// Both sides added a member to the same parent with the same literal value.
    SameValue,
    /// A lock file or a generated file.
    Generated,
    /// A version nests brackets or indentation deeper than [`MAX_DEPTH`], or its syntax
    /// tree deeper than `MAX_TREE_DEPTH` (1,024 levels; `a + b + …`, `a.b.c…` and other
    /// chains nest there without brackets), or the library's merge went deeper than that
    /// (text in a string or a comment it read as code).
    TooDeep,
    /// The versions' parses took longer than the guard allows (`PARSE_BUDGET`, two seconds
    /// for the three).
    TooSlow,
    /// The thread the merge runs on could not be started.
    NoThread,
    /// A `.gitattributes` file is among the conflicted files: the attributes that decide
    /// how Git converts and merges each file cannot be trusted while it holds markers, so
    /// no file is tried.
    AttributesConflicted,
    /// The Git found does not know `merge-file --object-id` or `--diff-algorithm` (older
    /// than 2.43), which the check that a file still holds Git's merge needs.
    GitTooOld,
}

/// One thing a resolution kept, in the app's own terms: what kind of thing, its name as
/// the file has it, and from which side (Git's meaning, as
/// [`ConflictSide`](crate::write::ConflictSide); the interface words it).
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct Kept {
    /// What kind of thing it is, from the library's name for it.
    pub kind: KeptKind,
    /// The name from the file (repository text: shown only through the interface's rule
    /// for names). Empty for [`KeptKind::File`].
    pub name: String,
    /// The side it came from (for a removal, the side that removed it), or `Both`.
    pub side: KeptSide,
    /// The side removed it.
    pub removed: bool,
    /// The side renamed it from this name.
    pub renamed_from: Option<String>,
}

/// The kind of a `Kept` thing: the first of these whose word appears in the library's kind
/// name, in this order (file, matched exactly; method, constructor, getter, setter; function,
/// fn; interface; class; struct; enum; trait; impl; import, use; module, namespace, mod;
/// type; property, key, field, pair, section, table, entry; variable, const, static, let,
/// var), else `Item`; `Member` is given instead to the members the library's sibling
/// advisory names. So `struct_field` is a `Struct`, and the variants below are the usual
/// case.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeptKind {
    /// What the library calls a function (`fn` included) and not a method.
    Function,
    /// What the library calls a method, a constructor, a getter or a setter.
    Method,
    /// What the library calls a class (and not an interface).
    Class,
    /// What the library calls a struct.
    Struct,
    /// What the library calls an enum.
    Enum,
    /// What the library calls an interface.
    Interface,
    /// What the library calls a trait.
    Trait,
    /// What the library calls an `impl` block.
    Impl,
    /// What the library calls a type (a type alias, say) and none of the above.
    Type,
    /// A key of a data file or a property of an object.
    Key,
    /// What the library calls a variable, a constant, a static or a `let`.
    Variable,
    /// What the library calls an import or a `use`.
    Import,
    /// What the library calls a module or a namespace.
    Module,
    /// A member of a class, object or enum both sides changed elsewhere.
    Member,
    /// The file's keys as a whole (a data file merged by its keys).
    File,
    /// Anything else the library names.
    Item,
}

/// Which side a [`Kept`] thing came from.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeptSide {
    /// Git's `ours`.
    Ours,
    /// Git's `theirs`.
    Theirs,
    /// Both sides' changes, merged.
    Both,
}

/// [`resolve_within`] with no time limit.
pub fn resolve(base: &[u8], ours: &[u8], theirs: &[u8], path: &str) -> Verdict {
    resolve_within(base, ours, theirs, path, &|| false)
}

/// Merges `ours` and `theirs` from `base` for the repository-relative `path` (its
/// extension picks the grammar; nothing is read from it). `base` is empty for a file
/// added on both sides. `expired` says whether the run's time limit is reached or the run
/// was cancelled: asked before the guard, as the guard parses, before the library is called
/// and again after it returns.
pub fn resolve_within(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    path: &str,
    expired: &(dyn Fn() -> bool + Sync),
) -> Verdict {
    let left = |reason| Verdict::Left { reason };
    if [base, ours, theirs]
        .iter()
        .any(|t| t.len() > MAX_SIDE_BYTES)
    {
        return left(LeftReason::TooLarge);
    }
    let (Some(b), Some(o), Some(t)) = (text(base), text(ours), text(theirs)) else {
        return left(LeftReason::NotText);
    };
    if generated(path, [b, o, t]) {
        return left(LeftReason::Generated);
    }
    let lang = match language(path) {
        Ok(lang) => lang,
        Err(reason) => return left(reason),
    };
    // Rule 2, the inputs.
    if [b, o, t].into_iter().any(has_marker_line) {
        return left(LeftReason::MarkerLine);
    }
    // Rule 5.
    if whitespace_only(b, o) || whitespace_only(b, t) {
        return left(LeftReason::WhitespaceOnly);
    }
    if [b, o, t].into_iter().any(too_deep) {
        return left(LeftReason::TooDeep);
    }
    // Rule 7.
    if expired() {
        return left(LeftReason::OutOfTime);
    }
    let called = AtomicBool::new(false);
    let verdict = on_own_thread(|| {
        // The syntax tree's depth and the parses' time (the parse is the library's).
        if let Some(reason) = super::depth::refusal(lang, path, [b, o, t], expired) {
            return left(reason);
        }
        // Rule 7.
        if expired() {
            return left(LeftReason::OutOfTime);
        }
        called.store(true, Ordering::Relaxed);
        merge(lang, path, [b, o, t])
    });
    #[cfg(any(test, feature = "test-support"))]
    if called.load(Ordering::Relaxed) {
        hooks::called();
    }
    let verdict = match verdict {
        Ok(verdict) => verdict,
        Err(reason) => return left(reason),
    };
    if expired() {
        return left(LeftReason::OutOfTime);
    }
    verdict
}

/// The library's merge of `[b, o, t]`, judged; on the library's thread.
pub(super) fn merge(lang: Lang, path: &str, [b, o, t]: [&str; 3]) -> Verdict {
    // Clear a refusal an earlier merge on this thread left.
    weave_core::merge_went_too_deep();
    let outcome = call_library(b, o, t, path);
    // The element merge stopped at its depth bound: whatever else the library answered,
    // the file nests too deeply.
    if weave_core::merge_went_too_deep() {
        return Verdict::Left {
            reason: LeftReason::TooDeep,
        };
    }
    judge(lang, path, [b, o, t], outcome)
}

/// Runs `work` on a thread of its own with a [`STACK_BYTES`] stack, a panic caught.
fn on_own_thread<T: Send>(work: impl FnOnce() -> T + Send) -> Result<T, LeftReason> {
    on_own_thread_with(STACK_BYTES, work)
}

/// [`on_own_thread`] with a stack of `stack` bytes (a test measures the margin):
/// `Panicked` when `work` panicked, `NoThread` when the thread could not be started.
pub(super) fn on_own_thread_with<T: Send>(
    stack: usize,
    work: impl FnOnce() -> T + Send,
) -> Result<T, LeftReason> {
    std::thread::scope(|scope| {
        let Ok(thread) = std::thread::Builder::new()
            .name("perseus-auto-resolve".into())
            .stack_size(stack)
            .spawn_scoped(scope, || catch_unwind(AssertUnwindSafe(work)).ok())
        else {
            return Err(LeftReason::NoThread);
        };
        thread.join().ok().flatten().ok_or(LeftReason::Panicked)
    })
}

/// The rules that look at the library's answer, in order.
pub(super) fn judge(lang: Lang, path: &str, [b, o, t]: [&str; 3], outcome: Outcome) -> Verdict {
    let left = |reason| Verdict::Left { reason };
    // Rule 1.
    if !outcome.clean {
        return left(LeftReason::NotClean);
    }
    // Rule 4, the sides (checked after the merge, so the rule stands alone: a side
    // that does not parse leaves the file even when the merged text parses).
    if !parses(lang, path, o) || !parses(lang, path, t) {
        return left(LeftReason::DoesNotParse);
    }
    // Rule 2, the output.
    if has_marker_line(&outcome.content) {
        return left(LeftReason::MarkerLine);
    }
    // Rule 3.
    let Some(text) = line_endings([b, o, t], &outcome.content) else {
        return left(LeftReason::LineEndings);
    };
    // Rule 4, the output.
    if !parses(lang, path, &text) {
        return left(LeftReason::DoesNotParse);
    }
    // Rule 6.
    let entities = [b, o, t].map(|text| entities_of(path, text));
    if enum_or_layout([b, o, t], &entities) {
        return left(LeftReason::EnumOrLayout);
    }
    // Rule 8.
    if same_value([b, o, t], &text) {
        return left(LeftReason::SameValue);
    }
    // Rule 9, last: it trusts nothing the library said.
    if !lines_kept([b, o, t], &text) {
        return left(LeftReason::LinesLost);
    }
    let kept = kept(&outcome, &entities[1]);
    let mut check: Vec<String> = outcome.siblings.iter().map(|s| s.name.clone()).collect();
    check.dedup();
    Verdict::Resolved { text, kept, check }
}

/// `bytes` as text, when it is text: no NUL byte where Git looks for one, and UTF-8.
fn text(bytes: &[u8]) -> Option<&str> {
    if crate::read::diff::is_binary(bytes) {
        return None;
    }
    std::str::from_utf8(bytes).ok()
}

/// How rule 4 checks a file's kind.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Lang {
    /// A tree-sitter grammar the library carries: the tree has no error node.
    Code,
    /// JSON: `serde_json` reads it without an error.
    Json,
    /// TOML: the `toml` crate reads it as a table without an error.
    Toml,
}

/// The extensions tried, each with the check rule 4 makes: the core grammars the
/// vendored library is built with (TypeScript, TSX, JavaScript, Python, Go, Rust, Java)
/// and the data formats with a parser already in the build. Anything else (Markdown,
/// CSV and the like, which the library reads but nothing here can check) is left. YAML
/// is not tried: its indentation is meaning. It was also dropped to take `ryu` (which
/// `serde_yaml` needs; Apache-2.0 OR BSL-1.0, no MIT) out of the build, but the vendored
/// library uses `serde_yaml` itself, so both still ship: see `vendor/README.md`.
const EXTENSIONS: &[(&str, Lang)] = &[
    (".ts", Lang::Code),
    (".mts", Lang::Code),
    (".cts", Lang::Code),
    (".tsx", Lang::Code),
    (".js", Lang::Code),
    (".jsx", Lang::Code),
    (".mjs", Lang::Code),
    (".cjs", Lang::Code),
    (".py", Lang::Code),
    (".pyi", Lang::Code),
    (".go", Lang::Code),
    (".rs", Lang::Code),
    (".java", Lang::Code),
    (".json", Lang::Json),
    (".toml", Lang::Toml),
];

/// Whether a file at `path` is tried at all, by its name alone: not a lock file or a
/// generated file by name, and of a kind the library merges and the app checks.
pub fn kind_tried(path: &str) -> Result<(), LeftReason> {
    if generated(path, ["", "", ""]) {
        return Err(LeftReason::Generated);
    }
    language(path).map(|_| ())
}

/// How `path` is checked, or why it is not tried.
pub(super) fn language(path: &str) -> Result<Lang, LeftReason> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if weave_core::DECLINED_EXTENSIONS
        .iter()
        .any(|ext| name.ends_with(ext))
    {
        return Err(LeftReason::Declined);
    }
    EXTENSIONS
        .iter()
        .find(|(ext, _)| name.len() > ext.len() && name.ends_with(ext))
        .map(|(_, lang)| *lang)
        .ok_or(LeftReason::NoGrammar)
}

/// The parser registry for rule 4 and for naming what was kept: built on the first
/// resolve, never at launch.
static REGISTRY: LazyLock<ParserRegistry> = LazyLock::new(create_default_registry);

/// Whether `text` parses as `lang` without a syntax error.
pub(super) fn parses(lang: Lang, path: &str, text: &str) -> bool {
    match lang {
        Lang::Code => match REGISTRY.extract_entities_with_tree(path, text) {
            Some((_, Some(tree))) => !tree.root_node().has_error(),
            // No tree (a file the grammar declines to parse): nothing shows it parses.
            _ => false,
        },
        Lang::Json => serde_json::from_str::<serde_json::Value>(text).is_ok(),
        Lang::Toml => text.parse::<toml::Table>().is_ok(),
    }
}

/// Whether `text` has a line that reads as a conflict marker, as the interface's
/// conflict editor reads one (`src/features/conflicts/blocks.ts`, `hasMarkerLine`): a run
/// of seven or more of one of `<`, `|`, `=`, `>` alone on its line or followed by a space
/// or a tab, holding no line break (a single `\r` closing the line is allowed). Lines are
/// split on `\r\n` when the text has one, otherwise on `\n`, as the editor splits them.
pub fn has_marker_line(text: &str) -> bool {
    let separator = if text.contains("\r\n") { "\r\n" } else { "\n" };
    text.split(separator).any(|line| is_marker(line.as_bytes()))
}

/// `markerOf` of `blocks.ts`, on one line's bytes (every byte it looks for is ASCII,
/// which no byte of a longer UTF-8 character can be).
fn is_marker(line: &[u8]) -> bool {
    let Some(&first) = line.first() else {
        return false;
    };
    if !matches!(first, b'<' | b'=' | b'>' | b'|') {
        return false;
    }
    let size = line.iter().take_while(|&&c| c == first).count();
    if size < 7 {
        return false;
    }
    match line.get(size) {
        None | Some(b' ' | b'\t') => {}
        Some(b'\r') if size == line.len() - 1 => {}
        Some(_) => return false,
    }
    let last = line.len() - 1;
    !line
        .iter()
        .enumerate()
        .skip(size + 1)
        .any(|(i, &c)| c == b'\n' || (c == b'\r' && i != last))
}

/// Lock files and generated files, by name.
const GENERATED_NAMES: &[&str] = &[
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "Cargo.lock",
    "Gemfile.lock",
    "poetry.lock",
    "composer.lock",
    "go.sum",
];
/// Generated files, by the end of their name: minified scripts and styles, and code
/// generated from protocol buffer definitions.
const GENERATED_ENDINGS: &[&str] = &[".min.js", ".min.css", ".pb.go", "_pb2.py"];

/// Whether `path` is a lock file or a generated file: by its name, or by `@generated` or
/// `DO NOT EDIT` in the first five lines of a version. (The `linguist-generated`
/// attribute is asked of Git by the run.)
fn generated(path: &str, texts: [&str; 3]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    GENERATED_NAMES.contains(&name)
        || GENERATED_ENDINGS.iter().any(|end| name.ends_with(end))
        || texts.iter().any(|t| {
            t.lines()
                .take(5)
                .any(|l| l.contains("@generated") || l.contains("DO NOT EDIT"))
        })
}

/// Whether `text` nests brackets deeper than [`MAX_DEPTH`], or indents a line by more
/// than `2 * MAX_DEPTH` whitespace characters.
pub(super) fn too_deep(text: &str) -> bool {
    let mut depth = 0usize;
    for c in text.chars() {
        match c {
            '(' | '[' | '{' => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return true;
                }
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    text.lines()
        .any(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count() > 2 * MAX_DEPTH)
}

/// A line as the line counts see it: trailing whitespace and one trailing `,` taken off
/// (leading whitespace kept: indentation is meaning in Python).
fn counted(line: &str) -> &str {
    let line = line.trim_end();
    line.strip_suffix(',').map_or(line, str::trim_end)
}

/// How many times each non-blank line (as [`counted`]) is in `text`.
fn line_counts(text: &str) -> HashMap<&str, i64> {
    let mut counts = HashMap::new();
    for line in text
        .split('\n')
        .map(counted)
        .filter(|l| !l.trim().is_empty())
    {
        *counts.entry(line).or_insert(0) += 1;
    }
    counts
}

/// Rule 9: for every distinct non-blank line, the result holds it
/// `ours + theirs - base` times; where both sides made the same change to its count,
/// once or twice that change. A side's change dropped, a re-indent dropped, text
/// invented or doubled all fail it. Blank lines are not counted: a merge may lay out
/// the space between what it joins differently, and a blank line carries no meaning.
pub fn lines_kept([b, o, t]: [&str; 3], result: &str) -> bool {
    let [cb, co, ct, cr] = [b, o, t, result].map(line_counts);
    let lines: std::collections::HashSet<&str> = [&cb, &co, &ct, &cr]
        .iter()
        .flat_map(|c| c.keys().copied())
        .collect();
    let n = |c: &HashMap<&str, i64>, l: &str| c.get(l).copied().unwrap_or(0);
    lines.into_iter().all(|l| {
        let (base, ours, theirs, got) = (n(&cb, l), n(&co, l), n(&ct, l), n(&cr, l));
        let (d_ours, d_theirs) = (ours - base, theirs - base);
        got == base + d_ours + d_theirs
            || (d_ours == d_theirs && d_ours != 0 && got == base + d_ours)
    })
}

/// A member's value as rule 8 compares it.
#[derive(Clone, PartialEq, Eq, Debug)]
enum Value {
    /// An integer in any base, `_` separators aside.
    Number(i128),
    /// A quoted string's contents, whatever the quote.
    Text(String),
    /// Anything else (a call, an expression), whitespace collapsed.
    Other(String),
}

/// `line` up to a comment that starts outside quotes (`#`, `//`, `/*`).
fn without_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut chars = line.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        let next = chars.peek().map(|&(_, n)| n);
        match c {
            '"' | '\'' | '`' => quote = Some(c),
            '#' => return &line[..i],
            '/' if matches!(next, Some('/' | '*')) => return &line[..i],
            _ => {}
        }
    }
    line
}

/// The first byte offset of one of `targets` outside quotes in `text`.
fn find_unquoted(text: &str, targets: &[char]) -> Option<usize> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in text.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else if matches!(c, '"' | '\'' | '`') {
            quote = Some(c);
        } else if targets.contains(&c) {
            return Some(i);
        }
    }
    None
}

/// `value` reduced for comparison: an integer by its number, a string by its contents,
/// anything else by its text with whitespace collapsed; `None` when empty.
fn reduce_value(value: &str) -> Option<Value> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let (negative, digits) = match value.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, value),
    };
    let plain: String = digits.chars().filter(|&c| c != '_').collect();
    let lower = plain.to_ascii_lowercase();
    let parsed = if let Some(hex) = lower.strip_prefix("0x") {
        i128::from_str_radix(hex, 16).ok()
    } else if let Some(oct) = lower.strip_prefix("0o") {
        i128::from_str_radix(oct, 8).ok()
    } else if let Some(bin) = lower.strip_prefix("0b") {
        i128::from_str_radix(bin, 2).ok()
    } else if lower.len() > 1 && lower.starts_with('0') {
        // `0755`: octal in some languages, an error in others; compared as written.
        None
    } else if !lower.is_empty() && lower.bytes().all(|b| b.is_ascii_digit()) {
        lower.parse::<i128>().ok()
    } else {
        None
    };
    if let Some(n) = parsed {
        return Some(Value::Number(if negative { -n } else { n }));
    }
    for q in ['"', '\'', '`'] {
        if value.len() >= 2
            && value.starts_with(q)
            && value.ends_with(q)
            && !value[1..value.len() - 1].contains(q)
        {
            return Some(Value::Text(value[1..value.len() - 1].to_owned()));
        }
    }
    Some(Value::Other(
        value.split_whitespace().collect::<Vec<_>>().join(" "),
    ))
}

/// `name = value`, `name: value` or `name: Type = value` on one line, a trailing comment
/// (`#`, `//`, `/* … */`) and one trailing `,` or `;` aside: the name and the value as
/// rule 8 compares it (after a `:` alone, only a number or a string).
fn literal_member(line: &str) -> Option<(&str, Value)> {
    let line = without_comment(line).trim();
    let line = line
        .strip_suffix(',')
        .or_else(|| line.strip_suffix(';'))
        .unwrap_or(line)
        .trim_end();
    let at = find_unquoted(line, &['=', ':'])?;
    let (name, rest) = (line[..at].trim(), &line[at + 1..]);
    if rest.starts_with(['=', ':', '>']) || name.is_empty() || name.ends_with(['!', '<', '>']) {
        return None;
    }
    // `name: Type = value`: the value is after the `=`. After a `:` alone the text may be
    // a type (a struct's field, an interface's member), so only a number or a string
    // counts there; after a `=` any value does.
    let (rest, assigned) = if line[at..].starts_with(':') {
        match find_unquoted(rest, &['=']) {
            Some(eq) if !rest[eq + 1..].starts_with(['=', '>']) => (&rest[eq + 1..], true),
            _ => (rest, false),
        }
    } else {
        (rest, true)
    };
    match reduce_value(rest)? {
        Value::Other(_) if !assigned => None,
        value => Some((name, value)),
    }
}

/// The leading whitespace of `line`, in characters.
fn indent(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).count()
}

/// Rule 8: in `result`, a line ours added and a line theirs added under the same parent
/// (the nearest line above with less indentation; lines at the top of the file have none
/// and are not looked at) assign the same literal value to different names.
fn same_value([b, o, t]: [&str; 3], result: &str) -> bool {
    let [cb, co, ct] = [b, o, t].map(line_counts);
    let n = |c: &HashMap<&str, i64>, l: &str| c.get(l).copied().unwrap_or(0);
    let lines: Vec<&str> = result.split('\n').collect();
    // Per parent line: the members each side added, as (name, value).
    let mut added: HashMap<usize, [Vec<(&str, Value)>; 2]> = HashMap::new();
    for (i, line) in lines.iter().enumerate() {
        let key = counted(line);
        let side = match (n(&co, key) > n(&cb, key), n(&ct, key) > n(&cb, key)) {
            (true, false) => 0,
            (false, true) => 1,
            _ => continue,
        };
        let Some(member) = literal_member(line) else {
            continue;
        };
        let depth = indent(line);
        let parent = (0..i)
            .rev()
            .find(|&j| !lines[j].trim().is_empty() && indent(lines[j]) < depth);
        if let Some(parent) = parent {
            added.entry(parent).or_default()[side].push(member);
        }
    }
    added.values().any(|[ours, theirs]| {
        ours.iter()
            .any(|(name, value)| theirs.iter().any(|(n2, v2)| v2 == value && n2 != name))
    })
}

/// Rule 5: `side` differs from `base` only in whitespace.
fn whitespace_only(base: &str, side: &str) -> bool {
    let squash = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    side != base && squash(side) == squash(base)
}

/// The line endings a text uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Eol {
    /// No line break at all.
    None,
    /// Only `\n` line breaks.
    Lf,
    /// Only `\r\n` line breaks.
    Crlf,
    /// Both kinds.
    Mixed,
}

/// The line endings `text` uses.
fn eol(text: &str) -> Eol {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    match (lf, crlf) {
        (0, 0) => Eol::None,
        (_, 0) => Eol::Lf,
        (0, _) => Eol::Crlf,
        _ => Eol::Mixed,
    }
}

/// Rule 3: `out` with the line endings and the final-newline state of `ours` (the
/// first of ours, theirs and base that has a line break sets the line endings), or
/// `None` when that cannot be made so. A final newline `ours` lacks is taken off; one
/// it has and `out` lacks is not added (no result).
fn line_endings([b, o, t]: [&str; 3], out: &str) -> Option<String> {
    let reference = [o, t, b]
        .into_iter()
        .map(eol)
        .find(|e| *e != Eol::None)
        .unwrap_or(Eol::None);
    if reference == Eol::Mixed {
        return None;
    }
    let mut out = out.to_owned();
    if !o.ends_with('\n') {
        if out.ends_with("\r\n") {
            out.truncate(out.len() - 2);
        } else if out.ends_with('\n') {
            out.truncate(out.len() - 1);
        }
    } else if !out.ends_with('\n') {
        return None;
    }
    let now = eol(&out);
    (now == Eol::None || now == reference).then_some(out)
}

/// Rule 6, on each version's entities (`entities` in the order base, ours, theirs):
/// an enum whose text both sides changed (differently), or, in a file with a layout
/// attribute, a struct, union, enum or class both sides changed.
fn enum_or_layout(texts: [&str; 3], entities: &[Vec<SemanticEntity>; 3]) -> bool {
    let layout = texts.iter().any(|t| t.contains("#[repr("));
    let watched = |kind: &str| {
        let kind = kind.to_ascii_lowercase();
        kind.contains("enum")
            || (layout
                && (kind.contains("struct") || kind.contains("union") || kind.contains("class")))
    };
    // Each watched thing's texts, per (kind, name), per version.
    let index = |list: &[SemanticEntity]| {
        let mut map: HashMap<(String, String), Vec<String>> = HashMap::new();
        for e in list.iter().filter(|e| watched(&e.entity_type)) {
            map.entry((e.entity_type.clone(), e.name.clone()))
                .or_default()
                .push(e.content.clone());
        }
        for texts in map.values_mut() {
            texts.sort();
        }
        map
    };
    let [base, ours, theirs] = [
        index(&entities[0]),
        index(&entities[1]),
        index(&entities[2]),
    ];
    let none = Vec::new();
    ours.iter().any(|(key, o)| {
        let b = base.get(key).unwrap_or(&none);
        let t = theirs.get(key).unwrap_or(&none);
        o != b && t != b && o != t
    })
}

/// Every entity of `text`, nested ones included; none when the file's kind has none.
fn entities_of(path: &str, text: &str) -> Vec<SemanticEntity> {
    REGISTRY.extract_entities(path, text)
}

/// The library's answer, in the terms the rules use.
pub(super) struct Outcome {
    /// The merged text as the library wrote it (rule 3 may still take off a final newline).
    content: String,
    /// No conflict, no warning (the advisory `SiblingCoChange` aside), no line merge.
    clean: bool,
    /// How each entity was resolved: what `kept` names.
    audit: Vec<Row>,
    /// The library's `SiblingCoChange` findings: the parents the person is told to check.
    siblings: Vec<Siblings>,
}

/// One row of the library's audit: how one entity was resolved.
struct Row {
    /// The library's name for the entity's kind.
    entity_type: String,
    /// The entity's name as the file has it (repository text).
    name: String,
    /// How the library resolved it.
    how: How,
}

/// How the library resolved one entity, in the terms rule 1 and `kept` use.
enum How {
    /// Neither side changed it.
    Unchanged,
    /// Taken from ours: changed or added there only.
    Ours,
    /// Taken from theirs: changed or added there only.
    Theirs,
    /// Both sides' text kept: merged, or the same on both.
    Both,
    /// Removed: `kept` names the side that no longer has it.
    Deleted,
    /// Renamed: `kept` names the side that has the new name.
    Renamed {
        /// The name before.
        from: String,
        /// The name after.
        to: String,
    },
    /// A conflict the library could not settle: the file is not clean.
    Conflict,
    /// Settled by the library's own rules; `keeps_both` when every rule is one of
    /// [`KEEPS_BOTH`].
    Settled {
        /// At least one rule was applied, and each is one of `KEEPS_BOTH`.
        keeps_both: bool,
    },
}

/// A container both sides changed at different members, and those members.
struct Siblings {
    /// The library's name for the container's kind.
    entity_type: String,
    /// The container's name as the file has it (repository text).
    name: String,
    /// The members ours added or changed.
    ours: Vec<String>,
    /// The members theirs added or changed.
    theirs: Vec<String>,
}

impl From<MergeResult> for Outcome {
    fn from(result: MergeResult) -> Outcome {
        let audit: Vec<Row> = result
            .audit
            .into_iter()
            .map(|a| Row {
                how: how(a.resolution),
                entity_type: a.entity_type,
                name: a.name,
            })
            .collect();
        let mut siblings = Vec::new();
        let mut warned = false;
        for w in result.warnings {
            match w.kind {
                WarningKind::SiblingCoChange {
                    ours_added,
                    ours_changed,
                    theirs_added,
                    theirs_changed,
                } => siblings.push(Siblings {
                    entity_type: w.entity_type,
                    name: w.entity_name,
                    ours: ours_added.into_iter().chain(ours_changed).collect(),
                    theirs: theirs_added.into_iter().chain(theirs_changed).collect(),
                }),
                _ => warned = true,
            }
        }
        let clean = result.conflicts.is_empty()
            && !result.stats.used_fallback
            && !warned
            && !audit
                .iter()
                .any(|r| matches!(r.how, How::Conflict | How::Settled { keeps_both: false }));
        Outcome {
            content: result.content,
            clean,
            audit,
            siblings,
        }
    }
}

/// The app's `How` for one of the library's resolution strategies.
fn how(resolution: ResolutionStrategy) -> How {
    use ResolutionStrategy as R;
    match resolution {
        R::Unchanged => How::Unchanged,
        R::OursOnly | R::AddedOurs => How::Ours,
        R::TheirsOnly | R::AddedTheirs => How::Theirs,
        R::ContentEqual
        | R::DiffyMerged
        | R::DecoratorMerged
        | R::InnerMerged
        | R::StatementMerged
        | R::ElementUnion
        | R::FootprintLicensed => How::Both,
        R::RuleSettled { rules } => How::Settled {
            keeps_both: !rules.is_empty() && rules.iter().all(|r| KEEPS_BOTH.contains(&r.as_str())),
        },
        R::Deleted => How::Deleted,
        R::Renamed { from, to } => How::Renamed { from, to },
        R::ConflictBothModified
        | R::ConflictStatementScoped
        | R::ConflictModifyDelete
        | R::ConflictBothAdded
        | R::ConflictRenameRename
        | R::ConflictRenameModify => How::Conflict,
    }
}

/// What the library's audit says was kept, in the app's terms. `ours`: the entities of
/// the `ours` side, to tell which side removed or renamed something.
fn kept(outcome: &Outcome, ours: &[SemanticEntity]) -> Vec<Kept> {
    let in_ours = |name: &str| ours.iter().any(|e| e.name == name);
    let mut list = Vec::new();
    for row in &outcome.audit {
        let kind = kind_of(&row.entity_type);
        let name = if kind == KeptKind::File {
            String::new()
        } else {
            row.name.clone()
        };
        let one = |side, removed, renamed_from| Kept {
            kind,
            name: name.clone(),
            side,
            removed,
            renamed_from,
        };
        match &row.how {
            How::Unchanged | How::Conflict => {}
            How::Settled { .. } => list.push(one(KeptSide::Both, false, None)),
            How::Ours => list.push(one(KeptSide::Ours, false, None)),
            How::Theirs => list.push(one(KeptSide::Theirs, false, None)),
            How::Both => {
                list.push(one(KeptSide::Both, false, None));
                let members = outcome
                    .siblings
                    .iter()
                    .filter(|s| s.name == row.name && s.entity_type == row.entity_type);
                for s in members {
                    for (names, side) in [(&s.ours, KeptSide::Ours), (&s.theirs, KeptSide::Theirs)]
                    {
                        list.extend(names.iter().map(|n| Kept {
                            kind: KeptKind::Member,
                            name: n.clone(),
                            side,
                            removed: false,
                            renamed_from: None,
                        }));
                    }
                }
            }
            How::Deleted => {
                // Removed by the side that no longer has it.
                let side = if in_ours(&row.name) {
                    KeptSide::Theirs
                } else {
                    KeptSide::Ours
                };
                list.push(one(side, true, None));
            }
            How::Renamed { from, to } => {
                let side = if in_ours(to) {
                    KeptSide::Ours
                } else {
                    KeptSide::Theirs
                };
                list.push(Kept {
                    kind,
                    name: to.clone(),
                    side,
                    removed: false,
                    renamed_from: Some(from.clone()),
                });
            }
        }
    }
    list
}

/// The app's kind for one of the library's entity types.
fn kind_of(entity_type: &str) -> KeptKind {
    let t = entity_type.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if t == "file" {
        KeptKind::File
    } else if has(&["method", "constructor", "getter", "setter"]) {
        KeptKind::Method
    } else if has(&["function", "fn"]) {
        KeptKind::Function
    } else if has(&["interface"]) {
        KeptKind::Interface
    } else if has(&["class"]) {
        KeptKind::Class
    } else if has(&["struct"]) {
        KeptKind::Struct
    } else if has(&["enum"]) {
        KeptKind::Enum
    } else if has(&["trait"]) {
        KeptKind::Trait
    } else if has(&["impl"]) {
        KeptKind::Impl
    } else if has(&["import", "use"]) {
        KeptKind::Import
    } else if has(&["module", "namespace", "mod"]) {
        KeptKind::Module
    } else if has(&["type"]) {
        KeptKind::Type
    } else if has(&[
        "property", "key", "field", "pair", "section", "table", "entry",
    ]) {
        KeptKind::Key
    } else if has(&["variable", "const", "static", "let", "var"]) {
        KeptKind::Variable
    } else {
        KeptKind::Item
    }
}

/// Runs the library on the three texts (on [`on_own_thread`]'s thread, which catches a
/// panic).
pub(super) fn call_library(base: &str, ours: &str, theirs: &str, path: &str) -> Outcome {
    let format = MarkerFormat {
        marker_length: 7,
        enhanced: false,
        ..MarkerFormat::default()
    };
    // Grants nothing: no line merge (a process), no attribute reader.
    let host = Host::default();
    #[cfg(any(test, feature = "test-support"))]
    hooks::maybe_panic(path);
    Outcome::from(weave_core::entity_merge_fmt(
        base, ours, theirs, path, &format, &host,
    ))
}

/// Empties the library's parse cache (it keeps the entities of every file merged,
/// source text included); after each run.
pub(crate) fn clear_cache() {
    sem_core::parser::cache::clear();
}

/// Test-only hooks: how many times this thread called the library, and a path whose
/// merge panics.
#[cfg(any(test, feature = "test-support"))]
pub mod hooks {
    use std::cell::Cell;
    use std::sync::Mutex;

    thread_local! {
        /// How many times this thread has called the library.
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }
    /// The paths whose merge panics, as `panic_on` added them, for every thread.
    static PANIC_ON: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// Counts one call of the library on this thread.
    pub(super) fn called() {
        CALLS.with(|c| c.set(c.get() + 1));
    }

    /// How many times this thread has called the library (counted on the caller's
    /// thread, before the library's own thread starts).
    pub fn library_calls() -> usize {
        CALLS.with(Cell::get)
    }

    /// From now on, the merge of a file at `path` panics inside the library call.
    pub fn panic_on(path: &str) {
        PANIC_ON
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(path.to_owned());
    }

    /// Panics when `path` is one `panic_on` was given.
    pub(super) fn maybe_panic(path: &str) {
        let hit = PANIC_ON
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p == path);
        if hit {
            panic!("test hook: the merge of this file panics");
        }
    }

    /// The number of entries in the library's parse cache.
    pub fn cache_entries() -> usize {
        sem_core::parser::cache::stats().entries
    }
}

#[cfg(test)]
mod tests {
    //! Each rule that looks at the library's answer, alone, on answers made by hand
    //! (the trial's cases, run through the library, are in `tests/auto_resolve.rs`).
    use super::*;

    const BASE: &str = "fn a() -> i32 {\n    1\n}\n";
    const OURS: &str = "fn a() -> i32 {\n    1\n}\n\nfn b() -> i32 {\n    2\n}\n";
    const THEIRS: &str = "fn c() -> i32 {\n    3\n}\n\nfn a() -> i32 {\n    1\n}\n";
    const MERGED: &str =
        "fn c() -> i32 {\n    3\n}\n\nfn a() -> i32 {\n    1\n}\n\nfn b() -> i32 {\n    2\n}\n";

    fn answer(content: &str) -> Outcome {
        Outcome {
            content: content.to_owned(),
            clean: true,
            audit: vec![
                Row {
                    entity_type: "function".into(),
                    name: "b".into(),
                    how: How::Ours,
                },
                Row {
                    entity_type: "function".into(),
                    name: "c".into(),
                    how: How::Theirs,
                },
            ],
            siblings: Vec::new(),
        }
    }

    fn judged(outcome: Outcome) -> Verdict {
        judge(Lang::Code, "src/lib.rs", [BASE, OURS, THEIRS], outcome)
    }

    fn left(reason: LeftReason) -> Verdict {
        Verdict::Left { reason }
    }

    #[test]
    fn a_clean_answer_is_taken_with_what_it_kept() {
        let Verdict::Resolved { text, kept, .. } = judged(answer(MERGED)) else {
            panic!("not resolved");
        };
        assert_eq!(text, MERGED);
        let names: Vec<_> = kept
            .iter()
            .map(|k| (k.kind, k.name.as_str(), k.side))
            .collect();
        assert_eq!(
            names,
            [
                (KeptKind::Function, "b", KeptSide::Ours),
                (KeptKind::Function, "c", KeptSide::Theirs)
            ]
        );
    }

    #[test]
    fn rule_1_an_answer_that_is_not_clean_is_left() {
        let mut outcome = answer(MERGED);
        outcome.clean = false;
        assert_eq!(judged(outcome), left(LeftReason::NotClean));
    }

    fn library_answer(conflict: bool, fallback: bool, warning: Option<WarningKind>) -> Outcome {
        let mut result = weave_core::entity_merge_fmt(
            BASE,
            OURS,
            THEIRS,
            "src/lib.rs",
            &MarkerFormat {
                marker_length: 7,
                enhanced: false,
                ..MarkerFormat::default()
            },
            &Host::default(),
        );
        assert!(result.is_clean());
        if conflict {
            result.conflicts.push(weave_core::conflict::EntityConflict {
                entity_name: "a".into(),
                entity_type: "function".into(),
                kind: weave_core::conflict::ConflictKind::BothModified,
                complexity: weave_core::conflict::ConflictComplexity::Text,
                ours_content: None,
                theirs_content: None,
                base_content: None,
            });
        }
        result.stats.used_fallback = fallback;
        if let Some(kind) = warning {
            result.warnings.push(weave_core::SemanticWarning {
                entity_name: "a".into(),
                entity_type: "function".into(),
                file_path: "src/lib.rs".into(),
                kind,
                related: Vec::new(),
            });
        }
        Outcome::from(result)
    }

    #[test]
    fn rule_1_a_conflict_a_line_merge_or_a_warning_makes_an_answer_not_clean() {
        assert!(library_answer(false, false, None).clean);
        assert!(!library_answer(true, false, None).clean);
        assert!(!library_answer(false, true, None).clean);
        assert!(!library_answer(false, false, Some(WarningKind::ParseFailedAfterMerge)).clean);
        assert!(!library_answer(false, false, Some(WarningKind::DependencyAlsoModified)).clean);
        // The library's advisory (different members of one container) is not a warning.
        let advisory = WarningKind::SiblingCoChange {
            ours_added: vec!["b".into()],
            ours_changed: Vec::new(),
            theirs_added: vec!["c".into()],
            theirs_changed: Vec::new(),
        };
        assert!(library_answer(false, false, Some(advisory)).clean);
    }

    #[test]
    fn rule_2_an_answer_with_a_marker_line_is_left() {
        let content = format!("{MERGED}// =======\n=======\n");
        assert_eq!(judged(answer(&content)), left(LeftReason::MarkerLine));
    }

    #[test]
    fn rule_3_an_answer_with_other_line_endings_is_left() {
        let crlf = MERGED.replace('\n', "\r\n");
        assert_eq!(judged(answer(&crlf)), left(LeftReason::LineEndings));
        // Ours ends with a newline: an answer without one is not mended.
        let cut = MERGED.trim_end_matches('\n');
        assert_eq!(judged(answer(cut)), left(LeftReason::LineEndings));
    }

    #[test]
    fn rule_3_a_final_newline_ours_lacks_is_taken_off() {
        let [b, o, t] = [BASE, OURS, THEIRS].map(|s| s.trim_end_matches('\n'));
        let verdict = judge(Lang::Code, "src/lib.rs", [b, o, t], answer(MERGED));
        let Verdict::Resolved { text, .. } = verdict else {
            panic!("not resolved: {verdict:?}");
        };
        assert_eq!(text, MERGED.trim_end_matches('\n'));
    }

    #[test]
    fn rule_3_crlf_sides_keep_crlf() {
        let [b, o, t] = [BASE, OURS, THEIRS].map(|s| s.replace('\n', "\r\n"));
        let merged = MERGED.replace('\n', "\r\n");
        let verdict = judge(Lang::Code, "src/lib.rs", [&b, &o, &t], answer(&merged));
        assert!(matches!(verdict, Verdict::Resolved { text, .. } if text == merged));
        // An answer that went back to LF is left.
        let verdict = judge(Lang::Code, "src/lib.rs", [&b, &o, &t], answer(MERGED));
        assert_eq!(verdict, left(LeftReason::LineEndings));
    }

    #[test]
    fn rule_4_an_answer_that_does_not_parse_is_left() {
        let broken = format!("{MERGED}fn d( {{\n");
        assert_eq!(judged(answer(&broken)), left(LeftReason::DoesNotParse));
        let json = judge(
            Lang::Json,
            "a.json",
            ["{}\n", "{\"a\": 1}\n", "{\"b\": 2}\n"],
            answer("{\"a\": 1,, \"b\": 2}\n"),
        );
        assert_eq!(json, left(LeftReason::DoesNotParse));
        let toml = judge(
            Lang::Toml,
            "a.toml",
            ["", "a = 1\n", "b = 2\n"],
            answer("a = 1\na = 2\n"),
        );
        assert_eq!(toml, left(LeftReason::DoesNotParse));
    }

    #[test]
    fn rule_4_a_side_that_does_not_parse_leaves_the_file_even_when_the_answer_parses() {
        let broken = format!("{OURS}fn d( {{\n");
        let verdict = judge(
            Lang::Code,
            "src/lib.rs",
            [BASE, &broken, THEIRS],
            answer(MERGED),
        );
        assert_eq!(verdict, left(LeftReason::DoesNotParse));
        let verdict = judge(
            Lang::Code,
            "src/lib.rs",
            [BASE, OURS, &broken],
            answer(MERGED),
        );
        assert_eq!(verdict, left(LeftReason::DoesNotParse));
    }

    #[test]
    fn rule_6_an_enum_changed_on_both_sides_is_left() {
        let b = "enum E {\n    A,\n}\n";
        let o = "enum E {\n    A,\n    B,\n}\n";
        let t = "enum E {\n    A,\n    C,\n}\n";
        let merged = "enum E {\n    A,\n    B,\n    C,\n}\n";
        let verdict = judge(Lang::Code, "src/e.rs", [b, o, t], answer(merged));
        assert_eq!(verdict, left(LeftReason::EnumOrLayout));
        // One side alone may change an enum.
        let verdict = judge(Lang::Code, "src/e.rs", [b, o, b], answer(o));
        assert!(matches!(verdict, Verdict::Resolved { .. }), "{verdict:?}");
    }

    #[test]
    fn rule_6_a_struct_in_a_file_with_a_layout_attribute_is_left() {
        let b = "#[repr(C)]\nstruct S {\n    a: u8,\n}\n";
        let o = "#[repr(C)]\nstruct S {\n    a: u8,\n    b: u8,\n}\n";
        let t = "#[repr(C)]\nstruct S {\n    c: u8,\n    a: u8,\n}\n";
        let merged = "#[repr(C)]\nstruct S {\n    c: u8,\n    a: u8,\n    b: u8,\n}\n";
        let verdict = judge(Lang::Code, "src/s.rs", [b, o, t], answer(merged));
        assert_eq!(verdict, left(LeftReason::EnumOrLayout));
        // Without the attribute, a struct both sides changed is merged.
        let [b, o, t, merged] = [b, o, t, merged].map(|s| s.replace("#[repr(C)]\n", ""));
        let verdict = judge(Lang::Code, "src/s.rs", [&b, &o, &t], answer(&merged));
        assert!(matches!(verdict, Verdict::Resolved { .. }), "{verdict:?}");
    }

    #[test]
    fn rule_8_same_values_are_seen_in_every_language_alone() {
        let cases = [
            (
                "enum E {\n    A = 1,\n}\n",
                "enum E {\n    A = 1,\n    B = 2,\n}\n",
                "enum E {\n    A = 1,\n    C = 2,\n}\n",
                "enum E {\n    A = 1,\n    B = 2,\n    C = 2,\n}\n",
            ),
            (
                "enum K {\n  A = 1,\n}\n",
                "enum K {\n  A = 1,\n  B = 'x',\n}\n",
                "enum K {\n  A = 1,\n  C = 'x',\n}\n",
                "enum K {\n  A = 1,\n  B = 'x',\n  C = 'x',\n}\n",
            ),
            (
                "class C(IntEnum):\n    A = 1\n",
                "class C(IntEnum):\n    A = 1\n    B = 2\n",
                "class C(IntEnum):\n    A = 1\n    D = 2\n",
                "class C(IntEnum):\n    A = 1\n    D = 2\n    B = 2\n",
            ),
            (
                "const (\n\tA = 1\n)\n",
                "const (\n\tA = 1\n\tB = 2\n)\n",
                "const (\n\tA = 1\n\tC = 2\n)\n",
                "const (\n\tA = 1\n\tB = 2\n\tC = 2\n)\n",
            ),
            (
                "x = {\n  a: 1,\n}\n",
                "x = {\n  a: 1,\n  b: \"v\",\n}\n",
                "x = {\n  a: 1,\n  c: \"v\",\n}\n",
                "x = {\n  a: 1,\n  b: \"v\",\n  c: \"v\",\n}\n",
            ),
        ];
        for (b, o, t, r) in cases {
            assert!(same_value([b, o, t], r), "{r}");
            // Different values, or one side alone, are not this rule's.
            assert!(!same_value([b, o, b], o), "{o}");
        }
        let (b, o, t) = (
            "enum E {\n    A = 1,\n}\n",
            "enum E {\n    A = 1,\n    B = 2,\n}\n",
            "enum E {\n    A = 1,\n    C = 3,\n}\n",
        );
        assert!(!same_value(
            [b, o, t],
            "enum E {\n    A = 1,\n    B = 2,\n    C = 3,\n}\n"
        ));
        // At the top of a file there is no parent: two constants may share a value.
        assert!(!same_value(["", "A = 1\n", "B = 1\n"], "A = 1\nB = 1\n"));
    }

    #[test]
    fn rule_9_every_change_of_both_sides_must_be_kept() {
        assert!(lines_kept([BASE, OURS, THEIRS], MERGED));
        // A side's function dropped.
        assert!(!lines_kept([BASE, OURS, THEIRS], THEIRS));
        // Text doubled.
        assert!(!lines_kept(
            [BASE, OURS, THEIRS],
            &format!("{MERGED}fn b() -> i32 {{\n    2\n}}\n")
        ));
        // A re-indent dropped: leading whitespace counts.
        let b = "def f():\n    x = 1\n";
        let o = "def f():\n        x = 1\n\ndef g():\n    pass\n";
        let t = "def f():\n    x = 2\n";
        assert!(!lines_kept(
            [b, o, t],
            "def f():\n    x = 2\n\ndef g():\n    pass\n"
        ));
        // Text invented.
        assert!(!lines_kept(
            [BASE, OURS, THEIRS],
            &format!("{MERGED}// note\n")
        ));
        // The same change on both sides may be kept once or twice; a trailing comma and
        // blank lines do not count.
        assert!(lines_kept(["a\n", "a\nb\n", "a\nb\n"], "a\nb\n"));
        assert!(lines_kept(["a\n", "a\nb\n", "a\nb\n"], "a\nb\nb\n"));
        assert!(lines_kept(
            [
                "{\n  \"a\": 1\n}\n",
                "{\n  \"a\": 1,\n  \"b\": 2\n}\n",
                "{\n  \"a\": 1\n}\n"
            ],
            "{\n  \"a\": 1,\n\n  \"b\": 2\n}\n"
        ));
    }

    #[test]
    fn rule_9_leaves_an_answer_that_lost_a_change() {
        // The library's answer, trusted by every other rule, misses theirs' function.
        let lost = "fn a() -> i32 {\n    1\n}\n\nfn b() -> i32 {\n    2\n}\n";
        assert_eq!(judged(answer(lost)), left(LeftReason::LinesLost));
    }

    #[test]
    fn rule_1_only_the_settling_rules_that_keep_both_sides_are_clean() {
        let settled = |rules: &[&str]| {
            let mut result = weave_core::entity_merge_fmt(
                BASE,
                OURS,
                THEIRS,
                "src/lib.rs",
                &MarkerFormat::default(),
                &Host::default(),
            );
            result.audit = vec![weave_core::EntityAudit {
                name: "(file)".into(),
                entity_type: "file".into(),
                resolution: ResolutionStrategy::RuleSettled {
                    rules: rules.iter().map(|r| r.to_string()).collect(),
                },
            }];
            Outcome::from(result).clean
        };
        assert!(settled(&["D3 data key union"]));
        assert!(settled(&[
            "D0 agreement",
            "D1 ours carries theirs",
            "D3 set union"
        ]));
        assert!(!settled(&["D6 ours is layout only here"]));
        assert!(!settled(&[
            "D3 set union",
            "D6 the sides differ only in layout here"
        ]));
        assert!(!settled(&["D4 layout-equal creations"]));
        assert!(!settled(&[]));
    }

    #[test]
    fn the_sibling_advisory_names_the_parent_to_check() {
        let mut outcome = answer(MERGED);
        outcome.siblings.push(Siblings {
            entity_type: "class".into(),
            name: "Counter".into(),
            ours: vec!["b".into()],
            theirs: vec!["c".into()],
        });
        let Verdict::Resolved { check, .. } = judged(outcome) else {
            panic!("not resolved");
        };
        assert_eq!(check, ["Counter"]);
    }

    #[test]
    fn kinds_are_the_apps_own() {
        assert_eq!(kind_of("function"), KeptKind::Function);
        assert_eq!(kind_of("method"), KeptKind::Method);
        assert_eq!(kind_of("class"), KeptKind::Class);
        assert_eq!(kind_of("property"), KeptKind::Key);
        assert_eq!(kind_of("file"), KeptKind::File);
        assert_eq!(kind_of("something_else"), KeptKind::Item);
    }

    /// A side of `path` holding `head`, then `line_start` and a bracket-free chain
    /// `a + a + …` as long as the size cap allows, then `line_end`.
    fn chained(head: &str, line_start: &str, line_end: &str) -> String {
        let room = MAX_SIDE_BYTES - head.len() - line_start.len() - line_end.len() - 8;
        let chain = "a + ".repeat(room / 4);
        format!("{head}{line_start}{chain}a{line_end}")
    }

    /// R-5: both sides add one operator chain with no bracket, as long as the size cap
    /// allows; the library and the judge run on the production thread ([`STACK_BYTES`])
    /// and on a quarter of it, and the process lives. (Only one side's function holds
    /// the chain, so the library does not descend it; `depth_tests.rs` has the chains it
    /// does descend.)
    #[test]
    fn a_bracket_free_operator_chain_at_the_size_cap_fits_the_stack() {
        let cases = [
            (
                "chain.ts",
                "export function f() {\n  return 1;\n}\n",
                ["export function g() {\n  return ", ";\n}\n"],
                ["export function h() {\n  return ", ";\n}\n"],
            ),
            (
                "chain.py",
                "def f():\n    return 1\n",
                ["\n\ndef g():\n    return ", "\n"],
                ["\n\ndef h():\n    return ", "\n"],
            ),
        ];
        for (path, base, [os, oe], [ts, te]) in cases {
            let ours = chained(base, os, oe);
            let theirs = chained(base, ts, te);
            assert!(ours.len() <= MAX_SIDE_BYTES && theirs.len() <= MAX_SIDE_BYTES);
            let lang = language(path).unwrap();
            assert!(!too_deep(&ours), "{path}: the chain has no bracket");
            for stack in [STACK_BYTES, STACK_BYTES / 4] {
                let verdict =
                    on_own_thread_with(stack, || merge(lang, path, [base, &ours, &theirs]));
                println!(
                    "CHAIN {path} {} MiB, {} operators: {verdict:?}",
                    stack >> 20,
                    ours.matches(" + ").count()
                );
                assert!(verdict.is_ok(), "{path} at {} MiB panicked", stack >> 20);
            }
        }
    }
}

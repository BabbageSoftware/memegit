//! The merge and its guards: three texts and a path in, a [`Verdict`] out. No file
//! system, no Git, no environment, no thread: what runs is the vendored library's
//! `entity_merge_fmt` with plain Git-style markers and a host that grants nothing (never
//! `validate_merge`, which reads files), and the checks around it.
//!
//! A result is taken only when every rule of the design's "When a result is taken"
//! holds; otherwise the file is left exactly as Git wrote it, with the first rule that
//! failed as the reason:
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
//! 6. no enum was changed on both sides, and no struct, union, enum or class in a file
//!    with a layout attribute (`#[repr(...)]`) ([`LeftReason::EnumOrLayout`]);
//! 7. the merge did not panic ([`LeftReason::Panicked`], caught) and stayed within the
//!    time limit ([`LeftReason::OutOfTime`]).
//!
//! Before any of those, a file is tried only when each version is at most
//! [`MAX_SIDE_BYTES`] ([`LeftReason::TooLarge`]), is UTF-8 text ([`LeftReason::NotText`]),
//! and its extension is one the library merges and the app can check for rule 4
//! ([`LeftReason::NoGrammar`]) and not one the library declines
//! ([`LeftReason::Declined`]).
//!
//! On rule 1: the library's `SiblingCoChange` finding (a class, object or enum both
//! sides changed at different members) is, in the library's own words, "advisory, never
//! a warning"; it does not leave a file. Rule 6 is what leaves the enums and layout
//! types among those; the members it names become [`Kept`] lines.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::LazyLock;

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

/// What became of one conflicted file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// Every rule held: `text` is the whole file to write, `kept` what was kept from
    /// which side.
    Resolved { text: String, kept: Vec<Kept> },
    /// The file is left as Git wrote it, for the first of these reasons.
    Left { reason: LeftReason },
}

/// Why a file was left as Git wrote it: one value per rule of the design's "When a
/// result is taken", and the reasons a file is not tried at all.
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
    /// working tree's side.
    LineEndings,
    /// Rule 4: a side or the output does not parse.
    DoesNotParse,
    /// Rule 5: a side changed only whitespace.
    WhitespaceOnly,
    /// Rule 6: an enum changed on both sides, or a type with a layout attribute.
    EnumOrLayout,
    /// Rule 7: the library panicked (caught).
    Panicked,
    /// Rule 7: the run's time limit was reached before or during the merge.
    OutOfTime,
}

/// One thing a resolution kept, in the app's own terms: what kind of thing, its name as
/// the file has it, and from which side (Git's meaning, as
/// [`ConflictSide`](crate::write::ConflictSide); the interface words it).
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct Kept {
    pub kind: KeptKind,
    /// The name from the file (repository text: shown only through the interface's rule
    /// for names). Empty for [`KeptKind::File`].
    pub name: String,
    pub side: KeptSide,
    /// The side removed it.
    pub removed: bool,
    /// The side renamed it from this name.
    pub renamed_from: Option<String>,
}

/// The kind of a [`Kept`] thing.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeptKind {
    Function,
    Method,
    Class,
    Struct,
    Enum,
    Interface,
    Trait,
    Impl,
    Type,
    /// A key of a data file or a property of an object.
    Key,
    Variable,
    Import,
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
/// added on both sides. `expired` says whether the run's time limit is reached: asked
/// before the library is called and again after it returns.
pub fn resolve_within(
    base: &[u8],
    ours: &[u8],
    theirs: &[u8],
    path: &str,
    expired: &dyn Fn() -> bool,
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
    // Rule 7.
    if expired() {
        return left(LeftReason::OutOfTime);
    }
    let Some(outcome) = call_library(b, o, t, path) else {
        return left(LeftReason::Panicked);
    };
    if expired() {
        return left(LeftReason::OutOfTime);
    }
    judge(lang, path, [b, o, t], outcome)
}

/// The rules that look at the library's answer, in order.
fn judge(lang: Lang, path: &str, [b, o, t]: [&str; 3], outcome: Outcome) -> Verdict {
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
    let kept = kept(&outcome, &entities[1]);
    Verdict::Resolved { text, kept }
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
enum Lang {
    /// A tree-sitter grammar the library carries: the tree has no error node.
    Code,
    Json,
    Toml,
    Yaml,
}

/// The extensions tried, each with the check rule 4 makes: the core grammars the
/// vendored library is built with (TypeScript, TSX, JavaScript, Python, Go, Rust, Java)
/// and the data formats with a parser already in the build. Anything else (Markdown,
/// CSV and the like, which the library reads but nothing here can check) is left.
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
    (".yml", Lang::Yaml),
    (".yaml", Lang::Yaml),
];

/// How `path` is checked, or why it is not tried.
fn language(path: &str) -> Result<Lang, LeftReason> {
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
fn parses(lang: Lang, path: &str, text: &str) -> bool {
    match lang {
        Lang::Code => match REGISTRY.extract_entities_with_tree(path, text) {
            Some((_, Some(tree))) => !tree.root_node().has_error(),
            // No tree (a file the grammar declines to parse): nothing shows it parses.
            _ => false,
        },
        Lang::Json => serde_json::from_str::<serde_json::Value>(text).is_ok(),
        Lang::Toml => text.parse::<toml::Table>().is_ok(),
        Lang::Yaml => serde_yaml::Deserializer::from_str(text)
            .all(|doc| <serde_yaml::Value as Deserialize>::deserialize(doc).is_ok()),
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

/// Rule 5: `side` differs from `base` only in whitespace.
fn whitespace_only(base: &str, side: &str) -> bool {
    let squash = |t: &str| t.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    side != base && squash(side) == squash(base)
}

/// The line endings a text uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Eol {
    None,
    Lf,
    Crlf,
    Mixed,
}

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
struct Outcome {
    content: String,
    /// No conflict, no warning (the advisory `SiblingCoChange` aside), no line merge.
    clean: bool,
    audit: Vec<Row>,
    siblings: Vec<Siblings>,
}

/// One row of the library's audit: how one entity was resolved.
struct Row {
    entity_type: String,
    name: String,
    how: How,
}

enum How {
    Unchanged,
    Ours,
    Theirs,
    Both,
    Deleted,
    Renamed { from: String, to: String },
    Conflict,
}

/// A container both sides changed at different members, and those members.
struct Siblings {
    entity_type: String,
    name: String,
    ours: Vec<String>,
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
            && !audit.iter().any(|r| matches!(r.how, How::Conflict));
        Outcome {
            content: result.content,
            clean,
            audit,
            siblings,
        }
    }
}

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
        | R::FootprintLicensed
        | R::RuleSettled { .. } => How::Both,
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

/// Runs the library on the three texts, a panic caught; `None` when it panicked.
fn call_library(base: &str, ours: &str, theirs: &str, path: &str) -> Option<Outcome> {
    #[cfg(any(test, feature = "test-support"))]
    hooks::called();
    let format = MarkerFormat {
        marker_length: 7,
        enhanced: false,
        ..MarkerFormat::default()
    };
    // Grants nothing: no line merge (a process), no attribute reader.
    let host = Host::default();
    catch_unwind(AssertUnwindSafe(|| {
        #[cfg(any(test, feature = "test-support"))]
        hooks::maybe_panic(path);
        weave_core::entity_merge_fmt(base, ours, theirs, path, &format, &host)
    }))
    .ok()
    .map(Outcome::from)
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
        static CALLS: Cell<usize> = const { Cell::new(0) };
    }
    static PANIC_ON: Mutex<Vec<String>> = Mutex::new(Vec::new());

    pub(super) fn called() {
        CALLS.with(|c| c.set(c.get() + 1));
    }

    /// How many times this thread has called the library.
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
        let Verdict::Resolved { text, kept } = judged(answer(MERGED)) else {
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
        let yaml = judge(
            Lang::Yaml,
            "a.yml",
            ["", "a: 1\n", "b: 2\n"],
            answer("a: 1\n b: [\n"),
        );
        assert_eq!(yaml, left(LeftReason::DoesNotParse));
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
    fn kinds_are_the_apps_own() {
        assert_eq!(kind_of("function"), KeptKind::Function);
        assert_eq!(kind_of("method"), KeptKind::Method);
        assert_eq!(kind_of("class"), KeptKind::Class);
        assert_eq!(kind_of("property"), KeptKind::Key);
        assert_eq!(kind_of("file"), KeptKind::File);
        assert_eq!(kind_of("something_else"), KeptKind::Item);
    }
}

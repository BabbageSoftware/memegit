//! The automatic resolver's pure function on the trial's cases
//! (`tests/fixtures/auto_resolve/<case>/`: `base`, `ours`, `theirs`, the library's own
//! answer `weave`, and the file's `path`), and the guards that need no repository.

use std::path::PathBuf;

use memegit_core::resolve::pure::hooks;
use memegit_core::resolve::{
    Kept, KeptKind, KeptSide, LeftReason, MAX_SIDE_BYTES, Verdict, has_marker_line, resolve,
    resolve_within,
};

struct Case {
    base: Vec<u8>,
    ours: Vec<u8>,
    theirs: Vec<u8>,
    weave: Vec<u8>,
    path: String,
}

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/auto_resolve")
}

fn case(name: &str) -> Case {
    let dir = fixtures().join(name);
    let read = |f: &str| std::fs::read(dir.join(f)).unwrap_or_else(|e| panic!("{name}/{f}: {e}"));
    Case {
        base: read("base"),
        ours: read("ours"),
        theirs: read("theirs"),
        weave: read("weave"),
        path: String::from_utf8(read("path")).unwrap().trim().to_owned(),
    }
}

fn run(c: &Case) -> Verdict {
    resolve(&c.base, &c.ours, &c.theirs, &c.path)
}

fn left(reason: LeftReason) -> Verdict {
    Verdict::Left { reason }
}

/// The cases the library merges cleanly and every rule accepts: the library's own answer
/// is written, byte for byte.
const RESOLVED: &[&str] = &[
    "a_rust_add_fns",
    "b_ts_imports",
    "b_tsx_imports",
    "b_ts_class_methods",
    "b_tsx_class_methods",
    "b_ts_obj_adjacent",
    "b_tsx_obj_adjacent",
    "c_json_keys_end",
    "c_json_keys_middle",
    "c_package_json_deps",
    "c_cargo_toml_deps",
    "e_identical_change",
    "f_crlf",
    "f_crlf_both_add",
    "f_empty_base_same",
    "f_python_methods",
    "f_unicode",
    "g_rust_use_lines",
    "g_ts_both_modify_diff_lines_fn",
];

#[test]
fn the_clean_cases_are_resolved_with_the_librarys_text() {
    for name in RESOLVED {
        let c = case(name);
        match run(&c) {
            Verdict::Resolved { text, .. } => {
                assert_eq!(text.as_bytes(), c.weave.as_slice(), "{name}")
            }
            other => panic!("{name}: {other:?}"),
        }
    }
}

/// Every case where the trial says a conflict must stay, and why each is left.
const LEFT: &[(&str, LeftReason)] = &[
    ("d_rust_real_conflict", LeftReason::NotClean),
    ("d_ts_real_conflict", LeftReason::NotClean),
    ("f_array_elem", LeftReason::NotClean),
    ("f_delete_vs_modify", LeftReason::NotClean),
    ("f_empty_base_diff", LeftReason::NotClean),
    ("f_match_overlap", LeftReason::NotClean),
    ("f_match_same_pattern", LeftReason::NotClean),
    ("f_python_indent", LeftReason::NotClean),
    ("f_rename_vs_modify", LeftReason::NotClean),
    ("f_same_name_diff_body", LeftReason::NotClean),
    ("f_same_name_diff_place", LeftReason::NotClean),
    ("f_stmts_same_place", LeftReason::NotClean),
    ("f_ts_stmts_same_place", LeftReason::NotClean),
    ("g_json_same_key_diff_value", LeftReason::NotClean),
    ("g_rust_both_add_impl_methods", LeftReason::NotClean),
    ("g_rust_fn_params", LeftReason::NotClean),
    ("g_ts_obj_same_key", LeftReason::NotClean),
    ("g_ts_switch_fallthrough", LeftReason::NotClean),
    ("g_ts_ts_overload_same_name_method", LeftReason::NotClean),
    ("g_yaml_list", LeftReason::NoGrammar),
    // The library's one wrong clean answer (two variants with the same value).
    ("f_enum_discriminant", LeftReason::EnumOrLayout),
    ("f_enum_variant", LeftReason::EnumOrLayout),
    ("g_rust_struct_repr_c", LeftReason::EnumOrLayout),
    ("e_whitespace_vs_content", LeftReason::WhitespaceOnly),
    ("f_marker_literals", LeftReason::MarkerLine),
    ("f_syntax_error_one_side", LeftReason::DoesNotParse),
    ("f_ext_xyz", LeftReason::NoGrammar),
    ("f_ext_xyz_clean", LeftReason::NoGrammar),
    ("f_no_ext", LeftReason::NoGrammar),
];

#[test]
fn the_cases_that_must_stay_conflicted_are_left() {
    for (name, reason) in LEFT {
        assert_eq!(run(&case(name)), left(*reason), "{name}");
    }
}

/// Rule 3: no version ends with a newline; the library adds one, which is taken off.
#[test]
fn a_final_newline_no_side_had_is_taken_off() {
    let c = case("f_no_final_newline");
    let Verdict::Resolved { text, .. } = run(&c) else {
        panic!("not resolved");
    };
    assert!(c.weave.ends_with(b"\n"));
    assert!(!text.ends_with('\n'));
    assert_eq!(text.as_bytes(), &c.weave[..c.weave.len() - 1]);
}

#[test]
fn crlf_is_kept_byte_for_byte() {
    for name in ["f_crlf", "f_crlf_both_add"] {
        let c = case(name);
        assert!(c.ours.windows(2).any(|w| w == b"\r\n"), "{name} is CRLF");
        let Verdict::Resolved { text, .. } = run(&c) else {
            panic!("{name} not resolved");
        };
        let bytes = text.as_bytes();
        let lone_lf = bytes
            .iter()
            .enumerate()
            .any(|(i, &b)| b == b'\n' && (i == 0 || bytes[i - 1] != b'\r'));
        assert!(!lone_lf, "{name}: every line ends in CRLF");
        assert_eq!(bytes, c.weave.as_slice(), "{name}");
    }
}

#[test]
fn what_was_kept_is_said_in_the_apps_terms() {
    let kept = |name: &str| match run(&case(name)) {
        Verdict::Resolved { kept, .. } => kept,
        other => panic!("{name}: {other:?}"),
    };
    let short = |list: Vec<Kept>| {
        list.into_iter()
            .map(|k| (k.kind, k.name, k.side))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        short(kept("a_rust_add_fns")),
        [
            (KeptKind::Function, "b".to_owned(), KeptSide::Ours),
            (KeptKind::Function, "c".to_owned(), KeptSide::Theirs),
        ]
    );
    assert_eq!(
        short(kept("b_ts_class_methods")),
        [
            (KeptKind::Class, "Store".to_owned(), KeptSide::Both),
            (KeptKind::Member, "put".to_owned(), KeptSide::Ours),
            (KeptKind::Member, "clear".to_owned(), KeptSide::Theirs),
        ]
    );
    assert_eq!(
        short(kept("c_json_keys_middle")),
        [
            (KeptKind::Key, "b".to_owned(), KeptSide::Ours),
            (KeptKind::Key, "c".to_owned(), KeptSide::Theirs),
        ]
    );
    assert_eq!(
        short(kept("c_cargo_toml_deps")),
        [(KeptKind::File, String::new(), KeptSide::Both)]
    );
}

#[test]
fn the_same_inputs_give_the_same_bytes() {
    for name in [
        "a_rust_add_fns",
        "b_ts_class_methods",
        "c_package_json_deps",
        "f_crlf",
    ] {
        let c = case(name);
        let first = run(&c);
        for _ in 0..4 {
            assert_eq!(run(&c), first, "{name}");
        }
    }
}

/// Rule 2, the inputs: the library is not asked when a version has a marker line.
#[test]
fn a_marker_line_in_an_input_leaves_the_file_without_calling_the_library() {
    let c = case("f_marker_literals");
    let before = hooks::library_calls();
    assert_eq!(run(&c), left(LeftReason::MarkerLine));
    assert_eq!(hooks::library_calls(), before);
}

#[test]
fn a_version_over_the_size_limit_is_left_without_calling_the_library() {
    let small = case("a_rust_add_fns");
    // A 900 KB and a 5 MB version, made here rather than kept as fixtures.
    let mut big = small.ours.clone();
    while big.len() <= 900 * 1024 {
        big.extend_from_slice(b"fn filler() -> i32 {\n    0\n}\n");
    }
    let huge = big.repeat(6);
    let before = hooks::library_calls();
    for side in [&big, &huge] {
        assert_eq!(
            resolve(&small.base, side, &small.theirs, &small.path),
            left(LeftReason::TooLarge)
        );
        assert_eq!(
            resolve(side, &small.ours, &small.theirs, &small.path),
            left(LeftReason::TooLarge)
        );
    }
    // Just over the limit is too large; at the limit is tried.
    let over = vec![b' '; MAX_SIDE_BYTES + 1];
    assert_eq!(
        resolve(&small.base, &small.ours, &over, &small.path),
        left(LeftReason::TooLarge)
    );
    assert_eq!(hooks::library_calls(), before);
}

#[test]
fn binary_or_non_utf8_versions_are_not_text() {
    let c = case("a_rust_add_fns");
    let mut nul = c.ours.clone();
    nul.extend_from_slice(b"\0");
    assert_eq!(
        resolve(&c.base, &nul, &c.theirs, &c.path),
        left(LeftReason::NotText)
    );
    let mut latin1 = c.theirs.clone();
    latin1.extend_from_slice(b"// caf\xe9\n");
    assert_eq!(
        resolve(&c.base, &c.ours, &latin1, &c.path),
        left(LeftReason::NotText)
    );
}

#[test]
fn extensions_without_a_checked_grammar_or_declined_are_left() {
    let c = case("a_rust_add_fns");
    for (path, reason) in [
        ("Cargo.lock", LeftReason::Generated),
        ("config.yml", LeftReason::NoGrammar),
        ("README.md", LeftReason::NoGrammar),
        ("data.csv", LeftReason::NoGrammar),
        ("src/main.c", LeftReason::NoGrammar),
        (".rs", LeftReason::NoGrammar),
        ("ui/App.vue", LeftReason::Declined),
        ("ui/App.svelte.ts", LeftReason::Declined),
    ] {
        assert_eq!(
            resolve(&c.base, &c.ours, &c.theirs, path),
            left(reason),
            "{path}"
        );
    }
}

/// Rule 7: the merge's panic is caught and the file left.
#[test]
fn a_panic_in_the_library_leaves_the_file() {
    let c = case("a_rust_add_fns");
    let path = "src/panics_here.rs";
    hooks::panic_on(path);
    assert_eq!(
        resolve(&c.base, &c.ours, &c.theirs, path),
        left(LeftReason::Panicked)
    );
    // Other files still merge.
    assert!(matches!(run(&c), Verdict::Resolved { .. }));
}

/// Rule 7: the time limit, as a clock the test controls (no waiting).
#[test]
fn the_time_limit_leaves_the_file_before_or_after_the_merge() {
    let c = case("a_rust_add_fns");
    let before = hooks::library_calls();
    let verdict = resolve_within(&c.base, &c.ours, &c.theirs, &c.path, &|| true);
    assert_eq!(verdict, left(LeftReason::OutOfTime));
    assert_eq!(
        hooks::library_calls(),
        before,
        "not called once out of time"
    );
    // In time when asked first, out of time when the merge returns. The resolver's own
    // thread (the guard's parses, the ask before the library) is always in time here.
    let asked = std::sync::atomic::AtomicUsize::new(0);
    let expired = || {
        if std::thread::current().name() == Some("memegit-auto-resolve") {
            return false;
        }
        asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1
    };
    let verdict = resolve_within(&c.base, &c.ours, &c.theirs, &c.path, &expired);
    assert_eq!(verdict, left(LeftReason::OutOfTime));
    assert_eq!(hooks::library_calls(), before + 1);
}

/// The samples both readings of "a line that reads as a conflict marker" are pinned to:
/// this test and `src/features/conflicts/markerSamples.test.ts` (the interface's
/// `hasMarkerLine`) read the same file.
#[test]
fn marker_lines_read_as_the_conflict_editor_reads_them() {
    let raw = std::fs::read_to_string(fixtures().join("marker_samples.json")).unwrap();
    let samples: Vec<(String, bool)> = serde_json::from_str::<Vec<serde_json::Value>>(&raw)
        .unwrap()
        .into_iter()
        .map(|v| {
            (
                v["text"].as_str().unwrap().to_owned(),
                v["marker"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(samples.len() > 10);
    for (text, marker) in samples {
        assert_eq!(has_marker_line(&text), marker, "{text:?}");
    }
}

/// The cases checked by a test of their own and in neither list: `f_no_final_newline` is
/// resolved, but not with the library's text byte for byte (its added final newline is
/// taken off), so it is not in [`RESOLVED`].
const OWN_TEST: &[&str] = &["f_no_final_newline"];

/// Every trial case and what becomes of it, printed (`--nocapture`) for the report's table.
/// It fails when a case folder is in none of [`RESOLVED`], [`LEFT`] and [`OWN_TEST`], or in
/// more than one, or when a name in them has no folder: so every case's verdict is checked
/// by the list's test (or its own).
#[test]
fn the_table_of_every_case() {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut resolved = 0;
    for name in &names {
        let verdict = run(&case(name));
        let what = match &verdict {
            Verdict::Resolved { .. } => {
                resolved += 1;
                "Resolved".to_owned()
            }
            Verdict::Left { reason } => format!("Left {reason:?}"),
        };
        println!("TABLE {name}: {what}");
    }
    println!("TABLE resolved {resolved} of {}", names.len());

    let listed: Vec<&str> = RESOLVED
        .iter()
        .copied()
        .chain(LEFT.iter().map(|(name, _)| *name))
        .chain(OWN_TEST.iter().copied())
        .collect();
    for name in &names {
        let count = listed.iter().filter(|l| **l == name.as_str()).count();
        assert!(
            count != 0,
            "{name}: a case in none of RESOLVED, LEFT and OWN_TEST"
        );
        assert!(count == 1, "{name}: a case in more than one list");
    }
    for name in &listed {
        assert!(
            names.iter().any(|n| n == name),
            "{name}: listed, but there is no case folder"
        );
    }
}

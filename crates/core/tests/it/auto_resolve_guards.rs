//! The guards of fix round 1 that need no repository, on the pure function with the real
//! library: a member added by each side with the same value, lock and generated files,
//! deep nesting, YAML no longer tried, and the sibling advisory carried on a resolved file.

use memegit_core::resolve::{LeftReason, Verdict, resolve};

fn left(reason: LeftReason) -> Verdict {
    Verdict::Left { reason }
}

fn verdict(path: &str, base: &str, ours: &str, theirs: &str) -> Verdict {
    resolve(base.as_bytes(), ours.as_bytes(), theirs.as_bytes(), path)
}

/// Base, ours and theirs where each side adds one member with the value `1` (ours) and the
/// same value (theirs) to one parent; the file is left, whatever the language.
const SAME_VALUE: &[(&str, &str, &str, &str)] = &[
    (
        "colors.py",
        "from enum import Enum\n\n\nclass Color(Enum):\n    RED = 1\n",
        "from enum import Enum\n\n\nclass Color(Enum):\n    RED = 1\n    GREEN = 2\n",
        "from enum import Enum\n\n\nclass Color(Enum):\n    RED = 1\n    BLUE = 2\n",
    ),
    (
        "levels.py",
        "from enum import IntEnum\n\n\nclass Level(IntEnum):\n    LOW = 1\n\n    def describe(self):\n        return self.name\n",
        "from enum import IntEnum\n\n\nclass Level(IntEnum):\n    LOW = 1\n    MID = 2\n\n    def describe(self):\n        return self.name\n",
        "from enum import IntEnum\n\n\nclass Level(IntEnum):\n    LOW = 1\n    HIGH = 2\n\n    def describe(self):\n        return self.name\n",
    ),
    (
        "kind.ts",
        "export enum Kind {\n  A = 1,\n}\n",
        "export enum Kind {\n  A = 1,\n  B = 2,\n}\n",
        "export enum Kind {\n  A = 1,\n  C = 2,\n}\n",
    ),
    (
        "src/kind.rs",
        "pub enum Kind {\n    A = 1,\n}\n",
        "pub enum Kind {\n    A = 1,\n    B = 2,\n}\n",
        "pub enum Kind {\n    A = 1,\n    C = 2,\n}\n",
    ),
    (
        "kind.go",
        "package kind\n\nconst (\n\tA = 1\n)\n",
        "package kind\n\nconst (\n\tA = 1\n\tB = 2\n)\n",
        "package kind\n\nconst (\n\tA = 1\n\tC = 2\n)\n",
    ),
    (
        "codes.ts",
        "export const Codes = {\n  ok: \"ok\",\n};\n",
        "export const Codes = {\n  ok: \"ok\",\n  gone: \"x\",\n};\n",
        "export const Codes = {\n  ok: \"ok\",\n  lost: \"x\",\n};\n",
    ),
];

#[test]
fn members_added_on_both_sides_with_the_same_value_leave_the_file() {
    for (path, base, ours, theirs) in SAME_VALUE {
        let v = verdict(path, base, ours, theirs);
        assert!(matches!(v, Verdict::Left { .. }), "{path}: {v:?}");
        // Where the library merges it and no earlier rule (rule 6 for an enum type)
        // leaves it, it is this guard that does.
        println!("SAMEVALUE {path}: {v:?}");
        if !matches!(
            v,
            Verdict::Left {
                reason: LeftReason::NotClean | LeftReason::EnumOrLayout
            }
        ) {
            assert_eq!(v, left(LeftReason::SameValue), "{path}");
        }
    }
    // Different values are merged.
    let (path, base, ours, theirs) = SAME_VALUE[0];
    let v = verdict(path, base, ours, &theirs.replace("BLUE = 2", "BLUE = 3"));
    assert!(matches!(v, Verdict::Resolved { .. }), "{v:?}");
}

/// One parent, ours adding `ours`, theirs adding `theirs` after `first`, in `path`'s
/// language: (path, base, ours, theirs).
fn one_member_each(
    path: &str,
    head: &str,
    first: &str,
    ours: &str,
    theirs: &str,
    tail: &str,
) -> [String; 4] {
    [
        path.to_owned(),
        format!("{head}{first}{tail}"),
        format!("{head}{first}{ours}{tail}"),
        format!("{head}{first}{theirs}{tail}"),
    ]
}

const PY_ENUM: &str = "from enum import Enum\n\n\nclass Color(Enum):\n";
const GO_CONST: &str = "package kind\n\nconst (\n";
const TS_OBJECT: &str = "export const Codes = {\n";

/// The same value written with a comment, a type annotation or another spelling.
fn same_value_spelled_otherwise() -> Vec<[String; 4]> {
    vec![
        one_member_each(
            "colors.py",
            PY_ENUM,
            "    RED = 1\n",
            "    GREEN = 2  # green\n",
            "    BLUE = 2  # blue\n",
            "",
        ),
        one_member_each(
            "colors.py",
            PY_ENUM,
            "    RED = 1\n",
            "    GREEN: int = 2\n",
            "    BLUE: int = 2\n",
            "",
        ),
        one_member_each(
            "colors.py",
            PY_ENUM,
            "    RED = 1\n",
            "    GREEN = 0x2\n",
            "    BLUE = 2\n",
            "",
        ),
        one_member_each(
            "colors.py",
            PY_ENUM,
            "    RED = 1\n",
            "    GREEN = 1_000\n",
            "    BLUE = 0o1750  # also a thousand\n",
            "",
        ),
        one_member_each(
            "colors.py",
            PY_ENUM,
            "    RED = 'r'\n",
            "    GREEN = 'g'\n",
            "    BLUE = \"g\"\n",
            "",
        ),
        one_member_each(
            "codes.ts",
            TS_OBJECT,
            "  A: 1,\n",
            "  B: 2, // two\n",
            "  C: 2, /* also two */\n",
            "};\n",
        ),
        one_member_each(
            "codes.ts",
            TS_OBJECT,
            "  A: 1,\n",
            "  B: 0b10,\n",
            "  C: 2,\n",
            "};\n",
        ),
        one_member_each(
            "kind.go",
            GO_CONST,
            "\tA = 1 // a\n",
            "\tB = 2 // b\n",
            "\tC = 2 // c\n",
            ")\n",
        ),
    ]
}

#[test]
fn the_same_value_is_seen_through_comments_annotations_and_spellings() {
    for [path, base, ours, theirs] in same_value_spelled_otherwise() {
        let v = verdict(&path, &base, &ours, &theirs);
        assert!(
            matches!(v, Verdict::Left { .. }),
            "{path}\n{ours}\n{theirs}\n{v:?}"
        );
        println!("SPELLED {path}: {v:?}");
    }
    // Different values, each with its own comment, are merged.
    let [path, base, ours, theirs] = one_member_each(
        "colors.py",
        PY_ENUM,
        "    RED = 1\n",
        "    GREEN = 2  # same words\n",
        "    BLUE = 3  # same words\n",
        "",
    );
    let v = verdict(&path, &base, &ours, &theirs);
    assert!(matches!(v, Verdict::Resolved { .. }), "{v:?}");
    let [path, base, ours, theirs] = one_member_each(
        "codes.ts",
        TS_OBJECT,
        "  A: 1,\n",
        "  B: 2, // b\n",
        "  C: 3, // c\n",
        "};\n",
    );
    let v = verdict(&path, &base, &ours, &theirs);
    assert!(matches!(v, Verdict::Resolved { .. }), "{v:?}");
}

#[test]
fn lock_files_and_generated_files_are_never_tried() {
    let json = (
        "{\n  \"a\": 1\n}\n",
        "{\n  \"a\": 1,\n  \"b\": 2\n}\n",
        "{\n  \"c\": 3,\n  \"a\": 1\n}\n",
    );
    for path in [
        "package-lock.json",
        "web/npm-shrinkwrap.json",
        "app.min.js",
        "site.min.css",
    ] {
        assert_eq!(
            verdict(path, json.0, json.1, json.2),
            left(LeftReason::Generated),
            "{path}"
        );
    }
    for path in [
        "yarn.lock",
        "pnpm-lock.yaml",
        "Cargo.lock",
        "Gemfile.lock",
        "poetry.lock",
        "composer.lock",
        "go.sum",
    ] {
        assert_eq!(
            verdict(path, "a\n", "a\nb\n", "c\na\n"),
            left(LeftReason::Generated),
            "{path}"
        );
    }
    let go = (
        "package p\n\nfunc A() {}\n",
        "package p\n\nfunc A() {}\n\nfunc B() {}\n",
        "package p\n\nfunc C() {}\n\nfunc A() {}\n",
    );
    assert_eq!(
        verdict("api.pb.go", go.0, go.1, go.2),
        left(LeftReason::Generated)
    );
    let py = (
        "def a():\n    pass\n",
        "def a():\n    pass\n\n\ndef b():\n    pass\n",
        "def c():\n    pass\n\n\ndef a():\n    pass\n",
    );
    assert_eq!(
        verdict("api_pb2.py", py.0, py.1, py.2),
        left(LeftReason::Generated)
    );
    // A mark in the first five lines of a version.
    for mark in [
        "// Code generated by tool. DO NOT EDIT.\n",
        "// @generated\n",
    ] {
        let [b, o, t] = [go.0, go.1, go.2].map(|s| format!("{mark}{s}"));
        assert_eq!(
            verdict("api.go", &b, &o, &t),
            left(LeftReason::Generated),
            "{mark}"
        );
    }
    // The same file without the mark is merged.
    assert!(matches!(
        verdict("api.go", go.0, go.1, go.2),
        Verdict::Resolved { .. }
    ));
}

#[test]
fn a_file_nested_ten_thousand_deep_is_left_before_the_library_and_the_process_lives() {
    let deep = format!("{}{}\n", "[".repeat(10_000), "]".repeat(10_000));
    let base = format!("{{\"a\": {deep}}}\n");
    let ours = format!("{{\"a\": {deep}, \"b\": 1}}\n");
    let theirs = format!("{{\"c\": 2, \"a\": {deep}}}\n");
    assert_eq!(
        verdict("deep.json", &base, &ours, &theirs),
        left(LeftReason::TooDeep)
    );
    let indented = format!("def f():\n{}x = 2\n", " ".repeat(600));
    assert_eq!(
        verdict(
            "deep.py",
            "def f():\n    x = 1\n",
            &indented,
            "def f():\n    y = 1\n"
        ),
        left(LeftReason::TooDeep)
    );
}

#[test]
fn yaml_is_not_tried() {
    for path in ["a.yml", "b.yaml"] {
        assert_eq!(
            verdict(path, "a: 1\n", "a: 1\nb: 2\n", "c: 3\na: 1\n"),
            left(LeftReason::NoGrammar),
            "{path}"
        );
    }
}

#[test]
fn a_file_merged_under_the_sibling_advisory_says_which_parent_to_check() {
    let base = "class Counter:\n    def inc(self):\n        self.n += 1\n";
    let ours = "class Counter:\n    def inc(self):\n        self.n += 1\n\n    def dec(self):\n        self.n -= 1\n";
    let theirs = "class Counter:\n    def reset(self):\n        self.n = 0\n\n    def inc(self):\n        self.n += 1\n";
    let Verdict::Resolved { check, .. } = verdict("counter.py", base, ours, theirs) else {
        panic!("not resolved");
    };
    assert_eq!(check, ["Counter"]);
    // A file with no advisory has nothing to check.
    let Verdict::Resolved { check, .. } = verdict(
        "src/lib.rs",
        "fn a() {}\n",
        "fn a() {}\n\nfn b() {}\n",
        "fn c() {}\n\nfn a() {}\n",
    ) else {
        panic!("not resolved");
    };
    assert!(check.is_empty());
}

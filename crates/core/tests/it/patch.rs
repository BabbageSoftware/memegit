//! `write::patch::build`: the patch text for chosen lines, and every selection it refuses.

use perseus_core::ErrorKind;
use perseus_core::read::commits::ChangeKind;
use perseus_core::read::diff::{DiffBody, DiffLine, FileDiff, Hunk, LineKind};
use perseus_core::write::patch::{self, LineSelection};

fn line(kind: LineKind, old_no: Option<u32>, new_no: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old_no,
        new_no,
        text: text.into(),
        no_newline: false,
    }
}

fn ctx(old: u32, new: u32, text: &str) -> DiffLine {
    line(LineKind::Context, Some(old), Some(new), text)
}

fn del(old: u32, text: &str) -> DiffLine {
    line(LineKind::Del, Some(old), None, text)
}

fn add(new: u32, text: &str) -> DiffLine {
    line(LineKind::Add, None, Some(new), text)
}

fn text_diff(path: &str, kind: ChangeKind, hunks: Vec<Hunk>) -> FileDiff {
    FileDiff {
        path: path.into(),
        old_path: None,
        kind,
        body: DiffBody::Text(hunks),
        truncated: false,
        crlf: false,
        stamp: String::new(),
    }
}

/// Old `a b c d e f g h i j k l m n`; new replaces `b` by `B1 B2` and `m` by `M`.
fn two_hunks() -> FileDiff {
    let first = Hunk {
        old_start: 1,
        old_lines: 5,
        new_start: 1,
        new_lines: 6,
        lines: vec![
            ctx(1, 1, "a"),
            del(2, "b"),
            add(2, "B1"),
            add(3, "B2"),
            ctx(3, 4, "c"),
            ctx(4, 5, "d"),
            ctx(5, 6, "e"),
        ],
    };
    let second = Hunk {
        old_start: 10,
        old_lines: 5,
        new_start: 11,
        new_lines: 5,
        lines: vec![
            ctx(10, 11, "j"),
            ctx(11, 12, "k"),
            ctx(12, 13, "l"),
            del(13, "m"),
            add(14, "M"),
            ctx(14, 15, "n"),
        ],
    };
    text_diff("f.txt", ChangeKind::Modified, vec![first, second])
}

fn sel(hunk: u32, lines: &[u32]) -> LineSelection {
    LineSelection {
        hunk,
        lines: lines.to_vec(),
    }
}

#[test]
fn unselected_add_is_dropped_and_unselected_del_becomes_context() {
    let patch = patch::build(&two_hunks(), &[sel(0, &[2])], false).unwrap();
    assert_eq!(
        patch,
        "diff --git \"a/f.txt\" \"b/f.txt\"\n\
         --- \"a/f.txt\"\n\
         +++ \"b/f.txt\"\n\
         @@ -1,5 +1,6 @@\n a\n b\n+B1\n c\n d\n e\n"
    );
}

#[test]
fn later_hunks_start_where_the_earlier_ones_leave_the_new_side() {
    let patch = patch::build(&two_hunks(), &[sel(0, &[1, 2, 3]), sel(1, &[3, 4])], false).unwrap();
    let headers: Vec<&str> = patch.lines().filter(|l| l.starts_with("@@")).collect();
    assert_eq!(headers, ["@@ -1,5 +1,6 @@", "@@ -10,5 +11,5 @@"]);

    // Only the second hunk: the new side has not moved.
    let patch = patch::build(&two_hunks(), &[sel(1, &[3])], false).unwrap();
    assert!(
        patch.ends_with("@@ -10,5 +10,4 @@\n j\n k\n l\n-m\n n\n"),
        "{patch}"
    );
}

#[test]
fn reverse_keeps_unselected_adds_as_context_and_drops_unselected_dels() {
    // Unstaging: the index is the new side. Unstage only `B2` of the first hunk.
    let patch = patch::build(&two_hunks(), &[sel(0, &[3])], true).unwrap();
    assert!(
        patch.ends_with("@@ -1,5 +1,6 @@\n a\n B1\n+B2\n c\n d\n e\n"),
        "{patch}"
    );
    // The second hunk alone: its new side stays where the index has it.
    let patch = patch::build(&two_hunks(), &[sel(1, &[4])], true).unwrap();
    assert!(
        patch.ends_with("@@ -11,4 +11,5 @@\n j\n k\n l\n+M\n n\n"),
        "{patch}"
    );
}

#[test]
fn crlf_and_missing_newline_are_written_back() {
    let mut diff = text_diff(
        "f.txt",
        ChangeKind::Modified,
        vec![Hunk {
            old_start: 1,
            old_lines: 2,
            new_start: 1,
            new_lines: 2,
            lines: vec![ctx(1, 1, "a"), del(2, "b"), add(2, "B")],
        }],
    );
    diff.crlf = true;
    if let DiffBody::Text(hunks) = &mut diff.body {
        hunks[0].lines[1].no_newline = true;
        hunks[0].lines[2].no_newline = true;
    }
    let patch = patch::build(&diff, &[sel(0, &[1, 2])], false).unwrap();
    assert!(
        patch.ends_with(
            "@@ -1,2 +1,2 @@\n a\r\n-b\n\\ No newline at end of file\n+B\n\\ No newline at end of file\n"
        ),
        "{patch:?}"
    );
}

#[test]
fn a_new_file_gets_a_creation_header_and_awkward_names_are_quoted() {
    let diff = text_diff(
        "dir/say \"hi\"\t€.txt",
        ChangeKind::Untracked,
        vec![Hunk {
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: 3,
            lines: vec![add(1, "one"), add(2, "two"), add(3, "three")],
        }],
    );
    let patch = patch::build(&diff, &[sel(0, &[0, 2])], false).unwrap();
    assert_eq!(
        patch,
        "diff --git \"a/dir/say \\\"hi\\\"\\t\\342\\202\\254.txt\" \"b/dir/say \\\"hi\\\"\\t\\342\\202\\254.txt\"\n\
         new file mode 100644\n\
         --- /dev/null\n\
         +++ \"b/dir/say \\\"hi\\\"\\t\\342\\202\\254.txt\"\n\
         @@ -0,0 +1,2 @@\n+one\n+three\n"
    );
}

fn refused(diff: &FileDiff, selection: &[LineSelection]) -> String {
    let err = patch::build(diff, selection, false).expect_err("must be refused");
    assert_eq!(err.kind, ErrorKind::Internal, "{err:?}");
    err.message
}

#[test]
fn selections_that_name_nothing_real_are_refused() {
    let diff = two_hunks();
    assert!(refused(&diff, &[]).contains("No lines"));
    assert!(refused(&diff, &[sel(0, &[])]).contains("No lines"));
    assert!(refused(&diff, &[sel(2, &[0])]).contains("hunk"));
    assert!(refused(&diff, &[sel(0, &[7])]).contains("line"));
    assert!(refused(&diff, &[sel(0, &[0])]).contains("unchanged"));
}

#[test]
fn diffs_that_are_not_complete_text_are_refused() {
    let mut truncated = two_hunks();
    truncated.truncated = true;
    assert!(refused(&truncated, &[sel(0, &[1])]).contains("too large"));

    let mut binary = two_hunks();
    binary.body = DiffBody::Binary;
    assert!(refused(&binary, &[sel(0, &[1])]).contains("binary"));

    let mut large = two_hunks();
    large.body = DiffBody::TooLarge { bytes: 1 << 30 };
    assert!(refused(&large, &[sel(0, &[1])]).contains("too large"));

    let mut conflicted = two_hunks();
    conflicted.kind = ChangeKind::Conflicted;
    assert!(refused(&conflicted, &[sel(0, &[1])]).contains("conflict"));
}

#[test]
fn an_unterminated_line_followed_by_kept_lines_is_given_its_newline() {
    // Index `x` (no newline); working tree `x\ny` (no newline).
    let mut removed = del(1, "x");
    removed.no_newline = true;
    let mut last = add(2, "y");
    last.no_newline = true;
    let diff = text_diff(
        "f.txt",
        ChangeKind::Modified,
        vec![Hunk {
            old_start: 1,
            old_lines: 1,
            new_start: 1,
            new_lines: 2,
            lines: vec![removed, add(1, "x"), last],
        }],
    );

    let patch = patch::build(&diff, &[sel(0, &[2])], false).unwrap();

    assert!(
        patch.ends_with(
            "@@ -1,1 +1,2 @@\n-x\n\\ No newline at end of file\n+x\n+y\n\\ No newline at end of file\n"
        ),
        "{patch}"
    );
}

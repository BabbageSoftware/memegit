//! The two sides of a conflicted file, read from the index for the side-by-side view,
//! on real conflicts made by real Git.

mod common;

use common::TestRepo;
use memegit_core::ErrorKind;
use memegit_core::read::diff::MAX_DIFF_BYTES;
use memegit_core::read::{SideText, conflict_sides};

/// A file's path and its content at the base, on `main` (ours) and on `other` (theirs).
type Versions<'a> = (&'a str, &'a [u8], &'a [u8], &'a [u8]);

/// `files` with `base` content, changed to `ours` on `main` and `theirs` on `other`, then
/// `other` merged into `main`, which stops with them conflicted.
fn merged(files: &[Versions]) -> TestRepo {
    let repo = TestRepo::new();
    for (path, base, _, _) in files {
        repo.write(path, base);
    }
    repo.write("clean.txt", b"clean\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for (path, _, _, theirs) in files {
        repo.write(path, theirs);
    }
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    for (path, _, ours, _) in files {
        repo.write(path, ours);
    }
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "other"]));
    repo
}

fn text(s: &str) -> SideText {
    SideText::Text(s.to_owned())
}

#[test]
fn both_sides_are_the_index_stages_as_stored() {
    let repo = merged(&[
        ("a.txt", b"one\ntwo\n", b"one\nmine\n", b"one\nyours\n"),
        ("dir/crlf.txt", b"x\r\n", b"ours\r\n", b"theirs\r\n"),
        (
            "caf\u{e9}.txt",
            b"base\n",
            "na\u{ef}ve\n".as_bytes(),
            b"plain",
        ),
    ]);
    let sides = conflict_sides(&repo.repo(), "a.txt").unwrap();
    assert_eq!(sides.ours, text("one\nmine\n"));
    assert_eq!(sides.theirs, text("one\nyours\n"));
    let sides = conflict_sides(&repo.repo(), "dir/crlf.txt").unwrap();
    assert_eq!(
        (sides.ours, sides.theirs),
        (text("ours\r\n"), text("theirs\r\n"))
    );
    let sides = conflict_sides(&repo.repo(), "caf\u{e9}.txt").unwrap();
    assert_eq!(sides.ours, text("na\u{ef}ve\n"));
    assert_eq!(
        sides.theirs,
        text("plain"),
        "no final newline is kept as it is"
    );
}

#[test]
fn a_side_that_deleted_the_file_has_none() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.git(&["rm", "-q", "a.txt"]);
    repo.commit("delete");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"modified\n");
    repo.commit("modify");
    assert!(!repo.try_git(&["merge", "other"]));
    let sides = conflict_sides(&repo.repo(), "a.txt").unwrap();
    assert_eq!(sides.ours, text("modified\n"));
    assert_eq!(sides.theirs, SideText::Absent);
}

#[test]
fn a_side_that_cannot_be_shown_says_why() {
    let big_ours = vec![b'a'; MAX_DIFF_BYTES as usize + 1];
    let big_theirs = vec![b'b'; MAX_DIFF_BYTES as usize + 1];
    let repo = merged(&[
        ("img.bin", b"\0base", b"\0ours", b"\0theirs"),
        ("latin1.txt", b"base\n", b"caf\xe9\n", b"cafe\n"),
        ("big.txt", b"base\n", &big_ours, &big_theirs),
    ]);
    let says = |side: &SideText, what: &str| match side {
        SideText::CannotShow(why) => assert!(why.contains(what), "{why}"),
        other => panic!("expected CannotShow({what}), got {other:?}"),
    };
    let sides = conflict_sides(&repo.repo(), "img.bin").unwrap();
    says(&sides.ours, "binary");
    says(&sides.theirs, "binary");
    let sides = conflict_sides(&repo.repo(), "latin1.txt").unwrap();
    says(&sides.ours, "UTF-8");
    assert_eq!(sides.theirs, text("cafe\n"));
    let sides = conflict_sides(&repo.repo(), "big.txt").unwrap();
    says(&sides.ours, "too large");
    says(&sides.theirs, "too large");
}

#[test]
fn only_a_path_listed_as_conflicted_byte_for_byte_is_read() {
    let repo = merged(&[
        ("a.txt", b"base\n", b"ours\n", b"theirs\n"),
        ("*.txt", b"base\n", b"ours\n", b"theirs\n"),
    ]);
    let r = repo.repo();
    assert!(conflict_sides(&r, "*.txt").is_ok());
    for path in [
        "clean.txt",
        "missing.txt",
        "A.TXT",
        "./a.txt",
        "a.txt/",
        "a.tx",
        "?.txt",
        "a.txt\n",
    ] {
        let err = conflict_sides(&r, path).unwrap_err();
        assert!(
            matches!(err.kind, ErrorKind::GitFailed | ErrorKind::PathOutsideRepo),
            "{path:?}: {err:?}"
        );
        assert!(
            err.message.contains("no conflict") || err.kind == ErrorKind::PathOutsideRepo,
            "{path:?}: {}",
            err.message
        );
    }
    for path in ["../x", "/etc/hosts", ".git/config", ""] {
        assert!(conflict_sides(&r, path).is_err(), "{path:?}");
    }
}

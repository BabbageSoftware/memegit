//! File diffs read with `gix` from real repositories made with `git`: hunk numbers, line
//! endings, and the guards against binary, huge and hostile content.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::common::TestRepo;
use memegit_core::ErrorKind;
use memegit_core::read::commits::ChangeKind;
use memegit_core::read::diff::{
    self, DiffBody, DiffLine, FileDiff, Hunk, LineKind, MAX_DIFF_LINES, MAX_LINE_CHARS,
    WorktreeSide,
};

fn hunks(diff: &FileDiff) -> &[Hunk] {
    match &diff.body {
        DiffBody::Text(hunks) => hunks,
        other => panic!("expected a text diff, got {other:?}"),
    }
}

fn line(kind: LineKind, old_no: Option<u32>, new_no: Option<u32>, text: &str) -> DiffLine {
    DiffLine {
        kind,
        old_no,
        new_no,
        text: text.into(),
        no_newline: false,
    }
}

fn numbered(lines: std::ops::RangeInclusive<u32>) -> String {
    lines.map(|n| format!("line {n}\n")).collect()
}

/// Runs `read` on another thread and fails the test if it takes longer than 10 s, so a read
/// that blocks (on a FIFO, say) fails instead of hanging the test run.
fn within_ten_seconds<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read());
    });
    rx.recv_timeout(Duration::from_secs(10))
        .expect("the read did not finish within 10 s")
}

#[test]
fn modified_file_yields_expected_hunk_numbers() {
    let t = TestRepo::new();
    t.write("f.txt", numbered(1..=20).as_bytes());
    t.commit("first");
    let changed = numbered(1..=20).replace("line 10\n", "ten\n");
    t.write("f.txt", changed.as_bytes());
    let unstaged = diff::worktree_file(&t.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    let oid = t.commit("second");
    let committed = diff::commit_file(&t.repo(), &oid, "f.txt").unwrap();

    let expected = vec![Hunk {
        old_start: 7,
        old_lines: 7,
        new_start: 7,
        new_lines: 7,
        lines: vec![
            line(LineKind::Context, Some(7), Some(7), "line 7"),
            line(LineKind::Context, Some(8), Some(8), "line 8"),
            line(LineKind::Context, Some(9), Some(9), "line 9"),
            line(LineKind::Del, Some(10), None, "line 10"),
            line(LineKind::Add, None, Some(10), "ten"),
            line(LineKind::Context, Some(11), Some(11), "line 11"),
            line(LineKind::Context, Some(12), Some(12), "line 12"),
            line(LineKind::Context, Some(13), Some(13), "line 13"),
        ],
    }];
    for d in [&committed, &unstaged] {
        assert_eq!(d.path, "f.txt");
        assert_eq!(d.old_path, None);
        assert_eq!(d.kind, ChangeKind::Modified);
        assert!(!d.truncated && !d.crlf);
        assert_eq!(hunks(d), expected.as_slice());
    }
}

#[test]
fn changes_further_apart_than_six_lines_make_separate_hunks() {
    let t = TestRepo::new();
    t.write("f.txt", numbered(1..=30).as_bytes());
    t.commit("first");
    let changed = numbered(1..=30)
        .replace("line 2\n", "two\n")
        .replace("line 9\n", "nine\n")
        .replace("line 25\n", "twenty-five\n");
    t.write("f.txt", changed.as_bytes());
    let oid = t.commit("second");
    let d = diff::commit_file(&t.repo(), &oid, "f.txt").unwrap();
    let headers: Vec<_> = hunks(&d)
        .iter()
        .map(|h| (h.old_start, h.old_lines, h.new_start, h.new_lines))
        .collect();
    // As `git diff`: @@ -1,12 +1,12 @@ and @@ -22,7 +22,7 @@.
    assert_eq!(headers, vec![(1, 12, 1, 12), (22, 7, 22, 7)]);
}

#[test]
fn added_and_deleted_files() {
    let t = TestRepo::new();
    t.write("a.txt", b"one\ntwo\n");
    let root = t.commit("root adds a.txt");
    let added = diff::commit_file(&t.repo(), &root, "a.txt").unwrap();
    assert_eq!(added.kind, ChangeKind::Added);
    assert_eq!(
        hunks(&added),
        &[Hunk {
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: 2,
            lines: vec![
                line(LineKind::Add, None, Some(1), "one"),
                line(LineKind::Add, None, Some(2), "two"),
            ],
        }]
    );

    t.git(&["rm", "-q", "a.txt"]);
    let deleted_oid = t.commit("delete a.txt");
    let deleted = diff::commit_file(&t.repo(), &deleted_oid, "a.txt").unwrap();
    assert_eq!(deleted.kind, ChangeKind::Deleted);
    assert_eq!(
        hunks(&deleted),
        &[Hunk {
            old_start: 1,
            old_lines: 2,
            new_start: 0,
            new_lines: 0,
            lines: vec![
                line(LineKind::Del, Some(1), None, "one"),
                line(LineKind::Del, Some(2), None, "two"),
            ],
        }]
    );
}

#[test]
fn renamed_file_reports_old_path() {
    let t = TestRepo::new();
    t.write("old.txt", numbered(1..=10).as_bytes());
    t.commit("first");
    t.git(&["mv", "old.txt", "new.txt"]);
    t.write(
        "new.txt",
        numbered(1..=10).replace("line 5\n", "five\n").as_bytes(),
    );
    let oid = t.commit("rename");
    let d = diff::commit_file(&t.repo(), &oid, "new.txt").unwrap();
    assert_eq!(d.kind, ChangeKind::Renamed);
    assert_eq!(d.old_path.as_deref(), Some("old.txt"));
    let lines = &hunks(&d)[0].lines;
    assert!(lines.contains(&line(LineKind::Del, Some(5), None, "line 5")));
    assert!(lines.contains(&line(LineKind::Add, None, Some(5), "five")));
}

#[test]
fn untracked_file_diffs_as_all_added() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    t.write("new.txt", b"alpha\nbeta\n");
    let d = diff::worktree_file(&t.repo(), "new.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(d.kind, ChangeKind::Untracked);
    assert_eq!(
        hunks(&d),
        &[Hunk {
            old_start: 0,
            old_lines: 0,
            new_start: 1,
            new_lines: 2,
            lines: vec![
                line(LineKind::Add, None, Some(1), "alpha"),
                line(LineKind::Add, None, Some(2), "beta"),
            ],
        }]
    );
}

#[test]
fn staged_and_unstaged_sides_are_separate() {
    let t = TestRepo::new();
    t.write("f.txt", b"one\n");
    t.commit("first");
    t.write("f.txt", b"two\n");
    t.git(&["add", "f.txt"]);
    t.write("f.txt", b"three\n");
    let repo = t.repo();

    let staged = diff::worktree_file(&repo, "f.txt", WorktreeSide::Staged).unwrap();
    let staged_lines = &hunks(&staged)[0].lines;
    assert_eq!(
        staged_lines,
        &[
            line(LineKind::Del, Some(1), None, "one"),
            line(LineKind::Add, None, Some(1), "two"),
        ]
    );
    let unstaged = diff::worktree_file(&repo, "f.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(
        &hunks(&unstaged)[0].lines,
        &[
            line(LineKind::Del, Some(1), None, "two"),
            line(LineKind::Add, None, Some(1), "three"),
        ]
    );

    // A newly staged file on a branch with no commits is all added.
    let empty = TestRepo::new();
    empty.write("a.txt", b"a\n");
    empty.git(&["add", "a.txt"]);
    let d = diff::worktree_file(&empty.repo(), "a.txt", WorktreeSide::Staged).unwrap();
    assert_eq!(d.kind, ChangeKind::Added);
    assert_eq!(
        &hunks(&d)[0].lines,
        &[line(LineKind::Add, None, Some(1), "a")]
    );
}

#[test]
fn deleted_worktree_file_is_deleted() {
    let t = TestRepo::new();
    t.write("f.txt", b"one\n");
    t.commit("first");
    std::fs::remove_file(t.path().join("f.txt")).unwrap();
    let d = diff::worktree_file(&t.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(d.kind, ChangeKind::Deleted);
    assert_eq!(
        &hunks(&d)[0].lines,
        &[line(LineKind::Del, Some(1), None, "one")]
    );
}

#[test]
fn missing_trailing_newline_is_flagged() {
    let t = TestRepo::new();
    t.write("f.txt", b"a\nb");
    t.commit("first");
    t.write("f.txt", b"a\nc");
    let oid = t.commit("second");
    let d = diff::commit_file(&t.repo(), &oid, "f.txt").unwrap();
    let lines = &hunks(&d)[0].lines;
    assert_eq!(
        lines,
        &[
            line(LineKind::Context, Some(1), Some(1), "a"),
            DiffLine {
                no_newline: true,
                ..line(LineKind::Del, Some(2), None, "b")
            },
            DiffLine {
                no_newline: true,
                ..line(LineKind::Add, None, Some(2), "c")
            },
        ]
    );
}

#[test]
fn crlf_file_sets_crlf_and_strips_cr_from_text() {
    let t = TestRepo::new();
    t.git(&["config", "core.autocrlf", "false"]);
    t.write("f.txt", b"one\r\ntwo\r\n");
    t.commit("first");
    t.write("f.txt", b"one\r\n2\r\n");
    let unstaged = diff::worktree_file(&t.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    let oid = t.commit("second");
    let committed = diff::commit_file(&t.repo(), &oid, "f.txt").unwrap();
    for d in [&committed, &unstaged] {
        assert!(d.crlf);
        assert_eq!(
            &hunks(d)[0].lines,
            &[
                line(LineKind::Context, Some(1), Some(1), "one"),
                line(LineKind::Del, Some(2), None, "two"),
                line(LineKind::Add, None, Some(2), "2"),
            ]
        );
    }
}

#[test]
fn autocrlf_checkout_with_crlf_shows_no_changes_like_git() {
    let t = TestRepo::new();
    t.git(&["config", "core.autocrlf", "true"]);
    t.write("f.txt", b"one\ntwo\n");
    t.commit("first");
    std::fs::remove_file(t.path().join("f.txt")).unwrap();
    t.git(&["checkout", "--", "f.txt"]);
    assert_eq!(
        std::fs::read(t.path().join("f.txt")).unwrap(),
        b"one\r\ntwo\r\n",
        "git checked the file out with CRLF"
    );
    // `git diff --exit-code` fails when it sees a change.
    t.git(&["diff", "--exit-code", "--", "f.txt"]);

    let d = diff::worktree_file(&t.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(hunks(&d), &[] as &[Hunk]);
    assert!(!d.crlf);

    // A real edit still shows, as the one changed line.
    t.write("f.txt", b"one\r\n2\r\n");
    let d = diff::worktree_file(&t.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(
        &hunks(&d)[0].lines,
        &[
            line(LineKind::Context, Some(1), Some(1), "one"),
            line(LineKind::Del, Some(2), None, "two"),
            line(LineKind::Add, None, Some(2), "2"),
        ]
    );
}

#[test]
fn binary_file_is_binary_not_text() {
    let t = TestRepo::new();
    let mut data = b"PNG-ish header".to_vec();
    data.extend_from_slice(&[0, 1, 2, 3, 0, 255]);
    t.write("img.bin", &data);
    let oid = t.commit("binary");
    let committed = diff::commit_file(&t.repo(), &oid, "img.bin").unwrap();
    assert_eq!(committed.body, DiffBody::Binary);
    assert_eq!(committed.kind, ChangeKind::Added);

    data.push(7);
    t.write("img.bin", &data);
    let unstaged = diff::worktree_file(&t.repo(), "img.bin", WorktreeSide::Unstaged).unwrap();
    assert_eq!(unstaged.body, DiffBody::Binary);

    // A NUL after the first 8,000 bytes does not make a file binary, as in Git.
    let mut late = vec![b'x'; 8_000];
    late.extend_from_slice(b"\0\n");
    t.write("late.txt", &late);
    let d = diff::worktree_file(&t.repo(), "late.txt", WorktreeSide::Unstaged).unwrap();
    assert!(matches!(d.body, DiffBody::Text(_)));
}

#[test]
fn fifty_megabyte_file_is_too_large_and_returns_under_50ms() {
    const SIZE: u64 = 50 * 1024 * 1024;
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    t.write("huge.txt", &vec![b'a'; SIZE as usize]);
    let repo = t.repo();

    let started = Instant::now();
    let d = diff::worktree_file(&repo, "huge.txt", WorktreeSide::Unstaged).unwrap();
    let elapsed = started.elapsed();
    assert_eq!(d.body, DiffBody::TooLarge { bytes: SIZE });
    assert!(elapsed < Duration::from_millis(50), "took {elapsed:?}");

    let oid = t.commit("huge");
    let repo = t.repo();
    let started = Instant::now();
    let d = diff::commit_file(&repo, &oid, "huge.txt").unwrap();
    let elapsed = started.elapsed();
    assert_eq!(d.body, DiffBody::TooLarge { bytes: SIZE });
    assert!(elapsed < Duration::from_millis(50), "took {elapsed:?}");
}

#[test]
fn five_megabyte_single_line_is_cut_to_max_line_chars() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    // Two-byte characters, so a cut by bytes would land inside one.
    let long = "é".repeat(5 * 1024 * 1024 / 2);
    t.write("long.txt", long.as_bytes());
    let d = diff::worktree_file(&t.repo(), "long.txt", WorktreeSide::Unstaged).unwrap();
    let lines = &hunks(&d)[0].lines;
    assert_eq!(lines.len(), 1);
    let text = &lines[0].text;
    assert_eq!(text.chars().count(), MAX_LINE_CHARS + 1);
    assert!(text.starts_with(&"é".repeat(MAX_LINE_CHARS)));
    assert!(text.ends_with('…'));
    assert!(lines[0].no_newline);
}

#[test]
fn invalid_utf8_text_is_decoded_lossily() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    t.write("latin1.txt", b"caf\xe9\n");
    let d = diff::worktree_file(&t.repo(), "latin1.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(hunks(&d)[0].lines[0].text, "caf\u{FFFD}");
}

#[test]
fn thirty_thousand_changed_lines_are_truncated() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    t.write("many.txt", numbered(1..=30_000).as_bytes());
    let oid = t.commit("many");
    let d = diff::commit_file(&t.repo(), &oid, "many.txt").unwrap();
    assert!(d.truncated);
    let all = hunks(&d);
    let total: usize = all.iter().map(|h| h.lines.len()).sum();
    assert_eq!(total, MAX_DIFF_LINES);
    // The header describes the lines actually sent.
    assert_eq!(all[0].new_lines as usize, MAX_DIFF_LINES);
}

#[test]
fn path_with_spaces_quotes_and_unicode_round_trips() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    let path = "dir with space/it's \"quoted\" ünïcödé.txt";
    let dash = "-leading dash.txt";
    t.write(path, b"hello\n");
    t.write(dash, b"dash\n");
    for p in [path, dash] {
        let d = diff::worktree_file(&t.repo(), p, WorktreeSide::Unstaged).unwrap();
        assert_eq!(d.path, p);
        assert_eq!(d.kind, ChangeKind::Untracked);
    }
    let oid = t.commit("awkward");
    for (p, text) in [(path, "hello"), (dash, "dash")] {
        let d = diff::commit_file(&t.repo(), &oid, p).unwrap();
        assert_eq!(d.path, p);
        assert_eq!(d.kind, ChangeKind::Added);
        assert_eq!(
            &hunks(&d)[0].lines,
            &[line(LineKind::Add, None, Some(1), text)]
        );
    }
}

#[test]
fn symlink_diffs_as_its_target_text_even_when_it_points_outside() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    std::os::unix::fs::symlink("/etc/hosts", t.path().join("link")).unwrap();
    let oid = t.commit("link");
    let d = diff::commit_file(&t.repo(), &oid, "link").unwrap();
    let expected = DiffLine {
        no_newline: true,
        ..line(LineKind::Add, None, Some(1), "/etc/hosts")
    };
    assert_eq!(&hunks(&d)[0].lines, &[expected]);

    std::fs::remove_file(t.path().join("link")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", t.path().join("link")).unwrap();
    let d = diff::worktree_file(&t.repo(), "link", WorktreeSide::Unstaged).unwrap();
    let texts: Vec<_> = hunks(&d)[0].lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["/etc/hosts", "/etc/passwd"]);
}

#[test]
fn file_behind_a_symlinked_folder_is_not_read() {
    let t = TestRepo::new();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), b"secret\n").unwrap();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    std::os::unix::fs::symlink(outside.path(), t.path().join("dir")).unwrap();
    let result = diff::worktree_file(&t.repo(), "dir/secret.txt", WorktreeSide::Unstaged);
    let err = result.expect_err("a path through a symlinked folder is not in the working tree");
    assert_eq!(err.kind, ErrorKind::Internal);
    assert_eq!(
        err.message,
        "\"dir/secret.txt\" is not a file in the repository."
    );
}

#[test]
fn fifo_in_worktree_is_binary_and_does_not_hang() {
    let t = TestRepo::new();
    t.write("seed.txt", b"seed\n");
    t.commit("first");
    let status = std::process::Command::new("mkfifo")
        .arg(t.path().join("pipe"))
        .status()
        .unwrap();
    assert!(status.success());
    let repo = t.repo();
    let d = within_ten_seconds(move || {
        diff::worktree_file(&repo, "pipe", WorktreeSide::Unstaged).unwrap()
    });
    assert_eq!(d.body, DiffBody::Binary);
}

#[test]
fn merge_commit_diffs_against_first_parent() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.write("b.txt", b"b\n");
    t.commit("base");
    t.git(&["checkout", "-q", "-b", "side"]);
    t.write("b.txt", b"b2\n");
    t.commit("side changes b");
    t.git(&["checkout", "-q", "main"]);
    t.write("a.txt", b"a2\n");
    t.commit("main changes a");
    t.git(&["merge", "-q", "--no-edit", "side"]);
    let merge = t.git(&["rev-parse", "HEAD"]);
    let repo = t.repo();

    let b = diff::commit_file(&repo, &merge, "b.txt").unwrap();
    assert_eq!(
        &hunks(&b)[0].lines,
        &[
            line(LineKind::Del, Some(1), None, "b"),
            line(LineKind::Add, None, Some(1), "b2"),
        ]
    );
    // a.txt is the same as in the first parent.
    let a = diff::commit_file(&repo, &merge, "a.txt").unwrap();
    assert_eq!(hunks(&a), &[] as &[Hunk]);
}

#[test]
fn bad_ids_and_missing_paths_are_errors() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    let oid = t.commit("first");
    let repo = t.repo();
    for bad in ["", "abc", &oid.to_uppercase(), &format!("{oid}0")] {
        assert!(diff::commit_file(&repo, bad, "a.txt").is_err(), "{bad:?}");
    }
    let absent = "0123456789abcdef0123456789abcdef01234567";
    assert!(diff::commit_file(&repo, absent, "a.txt").is_err());
    assert!(diff::commit_file(&repo, &oid, "nope.txt").is_err());
    assert!(diff::worktree_file(&repo, "nope.txt", WorktreeSide::Unstaged).is_err());
    assert!(diff::worktree_file(&repo, "nope.txt", WorktreeSide::Staged).is_err());
}

#[test]
fn check_relative_rejects_paths_that_leave_the_tree() {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    let oid = t.commit("first");
    let repo = t.repo();
    for bad in [
        "",
        "/etc/passwd",
        "../x",
        "a/../../x",
        ".",
        "./",
        "a\0b",
        ".git/config",
        "sub/.GIT/HEAD",
        ".Git",
    ] {
        let err = repo.check_relative(bad).expect_err(bad);
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{bad:?}");
        let err = diff::commit_file(&repo, &oid, bad).expect_err(bad);
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{bad:?}");
        let err = diff::worktree_file(&repo, bad, WorktreeSide::Unstaged).expect_err(bad);
        assert_eq!(err.kind, ErrorKind::PathOutsideRepo, "{bad:?}");
    }
    for good in ["a.txt", "dir/b c.txt", ".gitignore", "x.git", "..a"] {
        repo.check_relative(good).expect(good);
    }
}

#[test]
fn configured_filter_program_is_never_started() {
    let t = TestRepo::new();
    t.write(".gitattributes", b"*.dat filter=probe diff=probe\n");
    t.write("a.dat", b"one\n");
    t.commit("first");
    let marker = t.path().join("filter-ran");
    let probe = format!("touch '{}'; cat", marker.display());
    t.git(&["config", "filter.probe.clean", &probe]);
    t.git(&["config", "filter.probe.smudge", &probe]);
    t.git(&["config", "filter.probe.required", "true"]);
    t.git(&["config", "diff.probe.textconv", &probe]);
    t.write("a.dat", b"two\n");

    let d = diff::worktree_file(&t.repo(), "a.dat", WorktreeSide::Unstaged).unwrap();
    assert!(!marker.exists(), "a configured filter program ran");
    // Compared as it is on disk, against what the index holds.
    assert_eq!(
        &hunks(&d)[0].lines,
        &[
            line(LineKind::Del, Some(1), None, "one"),
            line(LineKind::Add, None, Some(1), "two"),
        ]
    );
}

/// Our hunks as `git diff` prints them, from the first `@@` line on.
fn unified(d: &FileDiff) -> String {
    let range = |start: u32, lines: u32| match lines {
        1 => start.to_string(),
        _ => format!("{start},{lines}"),
    };
    let mut out = Vec::new();
    for h in hunks(d) {
        out.push(format!(
            "@@ -{} +{} @@",
            range(h.old_start, h.old_lines),
            range(h.new_start, h.new_lines)
        ));
        for l in &h.lines {
            let sign = match l.kind {
                LineKind::Context => ' ',
                LineKind::Add => '+',
                LineKind::Del => '-',
            };
            out.push(format!("{sign}{}", l.text));
            if l.no_newline {
                out.push("\\ No newline at end of file".into());
            }
        }
    }
    out.join("\n")
}

/// `git diff` output from the first `@@` line on, without the function-name text that
/// may follow a header, and without the `\r` of CRLF lines (our `text` drops it).
fn git_hunks(out: &str) -> String {
    out.lines()
        .skip_while(|l| !l.starts_with("@@"))
        .map(|l| {
            let l = l.strip_suffix('\r').unwrap_or(l);
            match l.strip_prefix("@@ ") {
                Some(rest) => format!("@@ {} @@", rest.split(" @@").next().unwrap()),
                None => l.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Asserts that both diff functions give exactly what `git diff -U3` prints for a change
/// from `old` to `new`, and returns the commit diff.
fn assert_matches_git(old: &[u8], new: &[u8]) -> FileDiff {
    let t = TestRepo::new();
    t.git(&["config", "core.autocrlf", "false"]);
    t.write("f.txt", old);
    t.commit("old");
    t.write("f.txt", new);
    let git = git_hunks(&t.git(&["diff", "-U3", "--no-color", "--", "f.txt"]));
    assert!(git.starts_with("@@"), "git printed no hunk");
    let unstaged = diff::worktree_file(&t.repo(), "f.txt", WorktreeSide::Unstaged).unwrap();
    assert_eq!(unified(&unstaged), git, "unstaged");
    let oid = t.commit("new");
    let committed = diff::commit_file(&t.repo(), &oid, "f.txt").unwrap();
    assert_eq!(unified(&committed), git, "commit");
    committed
}

#[test]
fn final_context_line_without_newline_matches_git() {
    let d = assert_matches_git(b"1\n2\n3\n4\n5", b"1\n2\nthree\n4\n5");
    let last = hunks(&d)[0].lines.last().unwrap().clone();
    assert_eq!(
        last,
        DiffLine {
            no_newline: true,
            ..line(LineKind::Context, Some(5), Some(5), "5")
        }
    );
}

#[test]
fn addition_after_a_last_line_without_newline_matches_git() {
    let d = assert_matches_git(b"a", b"a\nb");
    assert_eq!(
        &hunks(&d)[0].lines,
        &[
            DiffLine {
                no_newline: true,
                ..line(LineKind::Del, Some(1), None, "a")
            },
            line(LineKind::Add, None, Some(1), "a"),
            DiffLine {
                no_newline: true,
                ..line(LineKind::Add, None, Some(2), "b")
            },
        ]
    );
}

#[test]
fn empty_file_against_content_matches_git_both_ways() {
    let grown = assert_matches_git(b"", b"x\ny\n");
    let h = &hunks(&grown)[0];
    assert_eq!(
        (h.old_start, h.old_lines, h.new_start, h.new_lines),
        (0, 0, 1, 2)
    );
    let emptied = assert_matches_git(b"x\ny\n", b"");
    let h = &hunks(&emptied)[0];
    assert_eq!(
        (h.old_start, h.old_lines, h.new_start, h.new_lines),
        (1, 2, 0, 0)
    );
}

#[test]
fn mixed_crlf_and_lf_endings_match_git_without_cr() {
    // `crlf` is set when any line ends in CRLF; every `text` is without its `\r`.
    let d = assert_matches_git(b"a\r\nb\nc\r\nd\n", b"a\r\nB\nc\r\nD\r\n");
    assert!(d.crlf);
    let texts: Vec<_> = hunks(&d)[0].lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["a", "b", "B", "c", "d", "D"]);
}

#[test]
fn hunk_at_the_end_of_the_file_matches_git() {
    let d = assert_matches_git(
        numbered(1..=10).as_bytes(),
        numbered(1..=10).replace("line 10\n", "ten\n").as_bytes(),
    );
    let h = &hunks(&d)[0];
    assert_eq!(
        (h.old_start, h.old_lines, h.new_start, h.new_lines),
        (7, 4, 7, 4)
    );
}

#[test]
fn rename_search_skips_blobs_over_the_size_limit() {
    let t = TestRepo::new();
    let big = numbered(1..=1_000_000);
    assert!(big.len() as u64 > diff::MAX_DIFF_BYTES);
    t.write("big.txt", big.as_bytes());
    t.commit("big");
    std::fs::remove_file(t.path().join("big.txt")).unwrap();
    t.write("moved.txt", format!("{big}one more\n").as_bytes());
    let oid = t.commit("near-copy");
    let repo = t.repo();

    let started = Instant::now();
    let d = diff::commit_file(&repo, &oid, "moved.txt").unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(50), "took {elapsed:?}");
    // Too large to compare, so not paired with big.txt.
    assert_eq!(d.kind, ChangeKind::Added);
    assert!(matches!(d.body, DiffBody::TooLarge { .. }));
}

#[test]
fn converted_content_over_the_limit_is_too_large() {
    let t = TestRepo::new();
    t.write(".gitattributes", b"*.u16 working-tree-encoding=UTF-16LE\n");
    t.commit("attributes");
    // 7 MiB on disk in UTF-16; 10.5 MiB once converted to UTF-8, as Git stores it.
    let chars = 7 * 1024 * 1024 / 2;
    let disk: Vec<u8> = "漢"
        .repeat(chars)
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert!(disk.len() as u64 <= diff::MAX_DIFF_BYTES);
    t.write("big.u16", &disk);
    let d = diff::worktree_file(&t.repo(), "big.u16", WorktreeSide::Unstaged).unwrap();
    assert_eq!(
        d.body,
        DiffBody::TooLarge {
            bytes: 3 * chars as u64
        }
    );
}

/// `count` short lines drawn from the same 1,000 lines, in an order set by `order`: two
/// such files with different orders are the line diff's worst case.
fn adversarial(count: usize, order: impl Fn(usize) -> usize) -> String {
    (0..count).map(|i| format!("t{}\n", order(i))).collect()
}

/// CPU time the calling thread has used. The diff reads run on the calling thread, so the
/// CPU time they add is their own work: unlike the wall clock it does not count the time
/// the thread waits for a core while the rest of the test program runs beside it.
fn thread_cpu_time() -> Duration {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: a valid pointer to a `timespec` of this function's own.
    let ok = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut now) };
    assert_eq!(ok, 0, "clock_gettime");
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

/// Two files just under 8 MiB of about 1.7 million such lines took about 5 s to line-diff
/// in a release build; past `MAX_DIFF_INPUT_LINES` they are not line-diffed at all. Timed
/// in the thread's CPU time ([`thread_cpu_time`]): in one test program with a thousand
/// others the wall clock reached 506 and 792 ms in a debug build on a busy machine.
#[test]
fn adversarial_files_past_the_line_ceiling_are_too_large_quickly() {
    let old = adversarial(1_700_000, |i| i % 1000);
    let new = adversarial(1_700_000, |i| (i * 7919 + 13) % 1000);
    assert!((old.len() as u64) < diff::MAX_DIFF_BYTES);
    let t = TestRepo::new();
    t.write("w.txt", old.as_bytes());
    let oid_old = t.commit("old");
    t.write("w.txt", new.as_bytes());
    let repo = t.repo();
    // About 5 ms in a release build. An unoptimised build spends 60 to 100 ms reading and
    // inflating the two 8 MiB sides, so it gets more room; a line diff would take minutes.
    let quick = if cfg!(debug_assertions) {
        Duration::from_millis(500)
    } else {
        Duration::from_millis(100)
    };

    let started = thread_cpu_time();
    let d = diff::worktree_file(&repo, "w.txt", WorktreeSide::Unstaged).unwrap();
    let elapsed = thread_cpu_time() - started;
    let larger = old.len().max(new.len()) as u64;
    assert_eq!(d.body, DiffBody::TooLarge { bytes: larger });
    assert!(elapsed < quick, "took {elapsed:?}");

    let oid = t.commit("new");
    assert_ne!(oid, oid_old);
    let started = thread_cpu_time();
    let d = diff::commit_file(&repo, &oid, "w.txt").unwrap();
    let elapsed = thread_cpu_time() - started;
    assert_eq!(d.body, DiffBody::TooLarge { bytes: larger });
    assert!(elapsed < quick, "took {elapsed:?}");
    t.git(&["add", "w.txt"]);
    let d = diff::worktree_file(&repo, "w.txt", WorktreeSide::Staged).unwrap();
    assert_eq!(d.body, DiffBody::TooLarge { bytes: larger });
}

/// The worst case just under the line ceiling.
/// Run with `cargo test --release -p memegit-core --test it diff::just_under -- --ignored --nocapture`.
#[test]
#[ignore = "timing in a release build; see the command above"]
fn adversarial_files_just_under_the_line_ceiling_diff_under_one_second() {
    let lines = diff::MAX_DIFF_INPUT_LINES;
    let t = TestRepo::new();
    t.write("w.txt", adversarial(lines, |i| i % 1000).as_bytes());
    t.commit("old");
    t.write(
        "w.txt",
        adversarial(lines, |i| (i * 7919 + 13) % 1000).as_bytes(),
    );
    let repo = t.repo();
    let started = Instant::now();
    let d = diff::worktree_file(&repo, "w.txt", WorktreeSide::Unstaged).unwrap();
    let elapsed = started.elapsed();
    eprintln!("adversarial diff of {lines} lines per side took {elapsed:?}");
    assert!(matches!(d.body, DiffBody::Text(_)));
    assert!(d.truncated);
    assert!(elapsed < Duration::from_secs(1), "took {elapsed:?}");
}

#[test]
fn ordinary_large_file_under_the_line_ceiling_diffs_normally() {
    let t = TestRepo::new();
    t.write("big.txt", numbered(1..=150_000).as_bytes());
    t.commit("old");
    let mut changed = numbered(1..=150_000);
    for n in 0..10 {
        let at = 70_000 + n * 1_000;
        changed = changed.replace(&format!("line {at}\n"), &format!("changed {at}\n"));
    }
    t.write("big.txt", changed.as_bytes());
    let d = diff::worktree_file(&t.repo(), "big.txt", WorktreeSide::Unstaged).unwrap();
    let all = hunks(&d);
    assert_eq!(all.len(), 10);
    assert!(!d.truncated);
    let changes: usize = all
        .iter()
        .flat_map(|h| &h.lines)
        .filter(|l| l.kind != LineKind::Context)
        .count();
    assert_eq!(changes, 20);
    assert_eq!(
        (
            all[0].old_start,
            all[0].old_lines,
            all[0].new_start,
            all[0].new_lines
        ),
        (69_997, 7, 69_997, 7)
    );
}

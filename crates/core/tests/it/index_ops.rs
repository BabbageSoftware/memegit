//! Staging, unstaging, discarding and committing through the write queue, on real
//! repositories.

use crate::common::{TestRepo, write_executable};
use perseus_core::ErrorKind;
use perseus_core::read::commits::ChangeKind;
use perseus_core::read::diff::{self, DiffBody, FileDiff, LineKind, WorktreeSide};
use perseus_core::write::SUBMODULE_NOT_DISCARDED;
use perseus_core::write::patch::LineSelection;

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

fn numbered(lines: std::ops::RangeInclusive<u32>) -> String {
    lines.map(|n| format!("line {n}\n")).collect()
}

/// `(path, kind)` of some changes.
type Changes = Vec<(String, ChangeKind)>;

/// `(path, kind)` of the staged and of the unstaged changes.
fn changes(repo: &TestRepo) -> (Changes, Changes) {
    let status = crate::common::status(&repo.repo()).unwrap();
    let list = |v: Vec<perseus_core::read::commits::FileChange>| {
        let mut out: Vec<_> = v.into_iter().map(|c| (c.path, c.kind)).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    };
    (list(status.staged), list(status.unstaged))
}

fn unstaged(repo: &TestRepo, path: &str) -> FileDiff {
    diff::worktree_file(&repo.repo(), path, WorktreeSide::Unstaged).unwrap()
}

fn staged(repo: &TestRepo, path: &str) -> FileDiff {
    diff::worktree_file(&repo.repo(), path, WorktreeSide::Staged).unwrap()
}

fn hunk_count(diff: &FileDiff) -> usize {
    match &diff.body {
        DiffBody::Text(hunks) => hunks.len(),
        other => panic!("not text: {other:?}"),
    }
}

/// Indexes of the lines in `hunk` whose text is one of `texts` and that are not context.
fn pick(diff: &FileDiff, hunk: usize, texts: &[&str]) -> LineSelection {
    let DiffBody::Text(hunks) = &diff.body else {
        panic!("not text");
    };
    let lines = hunks[hunk]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind != LineKind::Context && texts.contains(&l.text.as_str()))
        .map(|(i, _)| i as u32)
        .collect::<Vec<_>>();
    assert_eq!(lines.len(), texts.len(), "picked {texts:?} in {hunks:?}");
    LineSelection {
        hunk: hunk as u32,
        lines,
    }
}

/// Every added and removed line of `hunk`.
fn whole_hunk(diff: &FileDiff, hunk: usize) -> LineSelection {
    let DiffBody::Text(hunks) = &diff.body else {
        panic!("not text");
    };
    let lines = hunks[hunk]
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind != LineKind::Context)
        .map(|(i, _)| i as u32)
        .collect();
    LineSelection {
        hunk: hunk as u32,
        lines,
    }
}

/// The index file's bytes, to prove an operation left it alone.
fn index_file(repo: &TestRepo) -> Vec<u8> {
    std::fs::read(repo.path().join(".git/index")).unwrap_or_default()
}

// ---- stage and unstage ----

#[tokio::test]
async fn stage_then_unstage_round_trips_status() {
    let repo = TestRepo::new();
    repo.write("tracked.txt", b"one\n");
    repo.write("gone.txt", b"bye\n");
    repo.commit("init");
    repo.write("tracked.txt", b"two\n");
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    repo.write("new.txt", b"new\n");
    let before = changes(&repo);
    assert!(before.0.is_empty());
    let (writer, _) = repo.writer();

    writer
        .stage(&paths(&["tracked.txt", "gone.txt", "new.txt"]))
        .await
        .unwrap();
    let (staged_now, unstaged_now) = changes(&repo);
    assert_eq!(
        staged_now,
        [
            ("gone.txt".to_string(), ChangeKind::Deleted),
            ("new.txt".to_string(), ChangeKind::Added),
            ("tracked.txt".to_string(), ChangeKind::Modified),
        ]
    );
    assert!(unstaged_now.is_empty(), "{unstaged_now:?}");

    writer
        .unstage(&paths(&["tracked.txt", "gone.txt", "new.txt"]))
        .await
        .unwrap();
    assert_eq!(changes(&repo), before);
}

#[tokio::test]
async fn stage_of_an_untracked_folder_entry_stages_what_is_inside() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.write("dir/a.txt", b"a\n");
    repo.write("dir/sub/b.txt", b"b\n");
    repo.write("dir/skip.log", b"ignored\n");
    repo.write(".gitignore", b"*.log\n");
    repo.git(&["add", ".gitignore"]);
    repo.git(&["commit", "-qm", "ignore"]);
    let (_, unstaged_now) = changes(&repo);
    assert_eq!(unstaged_now, [("dir/".to_string(), ChangeKind::Untracked)]);
    let (writer, _) = repo.writer();

    writer.stage(&paths(&["dir/"])).await.unwrap();

    assert_eq!(
        repo.git(&["diff", "--cached", "--name-only"]),
        "dir/a.txt\ndir/sub/b.txt"
    );
}

#[tokio::test]
async fn staging_a_file_named_dash_dash_force_and_one_with_quotes() {
    let repo = TestRepo::new();
    repo.commit("init");
    let awkward = [
        "--force",
        "say \"hi\".txt",
        "*.txt",
        ":(top)x",
        "-n",
        "sp ace €.txt",
    ];
    for name in awkward {
        repo.write(name, b"one\n");
    }
    repo.write("other.txt", b"must stay untracked\n");
    repo.write("x", b"must stay untracked\n");
    let (writer, _) = repo.writer();

    writer.stage(&paths(&awkward)).await.unwrap();

    let mut staged_now = repo.git(&[
        "-c",
        "core.quotepath=false",
        "diff",
        "--cached",
        "--name-only",
        "-z",
    ]);
    staged_now = staged_now.replace('\0', "\n");
    let mut got: Vec<&str> = staged_now.lines().collect();
    got.sort();
    let mut want = awkward.to_vec();
    want.sort();
    assert_eq!(got, want);

    // Line staging and unstaging reach the same files.
    repo.write("say \"hi\".txt", b"one\ntwo\nthree\n");
    let d = unstaged(&repo, "say \"hi\".txt");
    writer
        .stage_lines("say \"hi\".txt", &d.stamp, &[pick(&d, 0, &["three"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("say \"hi\".txt"), b"one\nthree\n");
    writer.unstage(&paths(&["--force"])).await.unwrap();
    let (_, unstaged_now) = changes(&repo);
    assert!(unstaged_now.contains(&("--force".to_string(), ChangeKind::Untracked)));
}

#[cfg(unix)]
#[tokio::test]
async fn a_tracked_symlink_pointing_outside_can_be_staged_unstaged_and_discarded() {
    let repo = TestRepo::new();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("target.txt"), b"outside\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path().join("link")).unwrap();
    repo.commit("init");
    let (writer, _) = repo.writer();

    std::fs::remove_file(repo.path().join("link")).unwrap();
    std::os::unix::fs::symlink("/elsewhere", repo.path().join("link")).unwrap();
    writer.stage(&paths(&["link"])).await.unwrap();
    assert_eq!(repo.index_content("link"), b"/elsewhere");
    writer.unstage(&paths(&["link"])).await.unwrap();
    assert_eq!(
        repo.index_content("link"),
        outside.path().to_string_lossy().as_bytes()
    );
    writer.discard(&paths(&["link"])).await.unwrap();
    assert_eq!(
        std::fs::read_link(repo.path().join("link")).unwrap(),
        outside.path()
    );
    assert_eq!(
        std::fs::read(outside.path().join("target.txt")).unwrap(),
        b"outside\n"
    );
}

// ---- line staging ----

#[tokio::test]
async fn stage_one_hunk_of_two_leaves_the_other_unstaged() {
    let repo = TestRepo::new();
    repo.write("f.txt", numbered(1..=20).as_bytes());
    repo.commit("init");
    let changed = numbered(1..=20)
        .replace("line 2\n", "LINE TWO\n")
        .replace("line 18\n", "LINE EIGHTEEN\n");
    repo.write("f.txt", changed.as_bytes());
    let d = unstaged(&repo, "f.txt");
    assert_eq!(hunk_count(&d), 2);
    let (writer, _) = repo.writer();

    writer
        .stage_lines("f.txt", &d.stamp, &[whole_hunk(&d, 0)])
        .await
        .unwrap();

    assert_eq!(
        repo.index_content("f.txt"),
        numbered(1..=20)
            .replace("line 2\n", "LINE TWO\n")
            .as_bytes()
    );
    let left = unstaged(&repo, "f.txt");
    assert_eq!(hunk_count(&left), 1);
    assert!(format!("{left:?}").contains("LINE EIGHTEEN"));
    assert_eq!(repo.read("f.txt"), changed.as_bytes());
}

#[tokio::test]
async fn stage_single_added_line_among_several() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\nb\nc\n");
    repo.commit("init");
    repo.write("f.txt", b"a\nb\nnew 1\nnew 2\nnew 3\nc\n");
    let d = unstaged(&repo, "f.txt");
    let (writer, _) = repo.writer();

    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["new 2"])])
        .await
        .unwrap();

    assert_eq!(repo.index_content("f.txt"), b"a\nb\nnew 2\nc\n");
}

#[tokio::test]
async fn stage_single_deleted_line_keeps_others_as_context() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\nb\nc\nd\ne\n");
    repo.commit("init");
    repo.write("f.txt", b"a\ne\n");
    let d = unstaged(&repo, "f.txt");
    let (writer, _) = repo.writer();

    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["c"])])
        .await
        .unwrap();

    assert_eq!(repo.index_content("f.txt"), b"a\nb\nd\ne\n");
}

#[tokio::test]
async fn unstage_lines_reverses_stage_lines() {
    let repo = TestRepo::new();
    repo.write("f.txt", numbered(1..=20).as_bytes());
    repo.commit("init");
    let changed = numbered(1..=20)
        .replace("line 3\n", "THREE\nextra\n")
        .replace("line 17\n", "");
    repo.write("f.txt", changed.as_bytes());
    let (writer, _) = repo.writer();
    let d = unstaged(&repo, "f.txt");
    writer
        .stage_lines(
            "f.txt",
            &d.stamp,
            &[
                pick(&d, 0, &["line 3", "THREE", "extra"]),
                whole_hunk(&d, 1),
            ],
        )
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), changed.as_bytes());

    // Unstage the second hunk and one added line of the first.
    let s = staged(&repo, "f.txt");
    assert_eq!(hunk_count(&s), 2);
    writer
        .unstage_lines(
            "f.txt",
            &s.stamp,
            &[pick(&s, 0, &["extra"]), whole_hunk(&s, 1)],
        )
        .await
        .unwrap();
    assert_eq!(
        repo.index_content("f.txt"),
        numbered(1..=20).replace("line 3\n", "THREE\n").as_bytes()
    );

    // And the rest: the index is back at HEAD.
    let s = staged(&repo, "f.txt");
    writer
        .unstage_lines("f.txt", &s.stamp, &[whole_hunk(&s, 0)])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), numbered(1..=20).as_bytes());
    assert_eq!(repo.read("f.txt"), changed.as_bytes());
}

/// Every line of a file deleted in the working tree, staged by lines, stages the
/// deletion, not an empty file; every line of an added file, unstaged by lines, removes
/// its entry, not leaves an empty one.
#[tokio::test]
async fn every_line_of_a_deleted_or_added_file_stages_or_unstages_the_whole_file() {
    let repo = TestRepo::new();
    repo.write("gone.txt", numbered(1..=3).as_bytes());
    repo.commit("init");
    std::fs::remove_file(repo.path().join("gone.txt")).unwrap();
    repo.write("new.txt", numbered(1..=2).as_bytes());
    repo.git(&["add", "new.txt"]);
    let (writer, _) = repo.writer();

    let d = unstaged(&repo, "gone.txt");
    writer
        .stage_lines("gone.txt", &d.stamp, &[whole_hunk(&d, 0)])
        .await
        .unwrap();
    let s = staged(&repo, "new.txt");
    writer
        .unstage_lines("new.txt", &s.stamp, &[whole_hunk(&s, 0)])
        .await
        .unwrap();

    let (staged, unstaged) = changes(&repo);
    assert_eq!(staged, [("gone.txt".to_string(), ChangeKind::Deleted)]);
    assert_eq!(unstaged, [("new.txt".to_string(), ChangeKind::Untracked)]);
    assert!(
        repo.git(&["ls-files", "--", "gone.txt", "new.txt"])
            .trim()
            .is_empty()
    );
    assert_eq!(repo.read("new.txt"), numbered(1..=2).as_bytes());
}

/// A file a filter driver manages (as Git LFS) is not staged or unstaged by lines:
/// the unstaged diff compares the stored form with the raw file, so a patch would put
/// raw content into the index, bypassing the filter.
#[tokio::test]
async fn line_staging_a_file_managed_by_a_filter_is_refused() {
    let repo = TestRepo::new();
    repo.write(".gitattributes", b"*.bin filter=lfs-like\n");
    repo.git(&["config", "filter.lfs-like.clean", "cat"]);
    repo.git(&["config", "filter.lfs-like.smudge", "cat"]);
    repo.write("a.bin", numbered(1..=3).as_bytes());
    repo.commit("init");
    repo.write("a.bin", numbered(1..=4).as_bytes());
    let (writer, oplog) = repo.writer();
    let before = index_file(&repo);

    let d = unstaged(&repo, "a.bin");
    let err = writer
        .stage_lines("a.bin", &d.stamp, &[whole_hunk(&d, 0)])
        .await
        .unwrap_err();
    assert!(err.message.contains("\"a.bin\""), "{err:?}");
    assert!(err.message.contains("managed by a filter"), "{err:?}");

    repo.git(&["add", "a.bin"]);
    let s = staged(&repo, "a.bin");
    let staged_index = index_file(&repo);
    let err = writer
        .unstage_lines("a.bin", &s.stamp, &[whole_hunk(&s, 0)])
        .await
        .unwrap_err();
    assert!(err.message.contains("managed by a filter"), "{err:?}");
    assert_eq!(index_file(&repo), staged_index);
    assert_ne!(before, staged_index);
    assert!(
        !oplog.list().iter().any(|e| e.command.contains("apply")),
        "no patch may be applied"
    );
}

#[tokio::test]
async fn partial_stage_of_a_new_untracked_file() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.write("new.txt", b"one\ntwo\nthree\n");
    write_executable(&repo.path().join("run.sh"), "#!/bin/sh\necho hi\nexit 0\n");
    let (writer, _) = repo.writer();

    let d = unstaged(&repo, "new.txt");
    writer
        .stage_lines("new.txt", &d.stamp, &[pick(&d, 0, &["one", "three"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("new.txt"), b"one\nthree\n");
    assert!(
        repo.git(&["ls-files", "-s", "new.txt"])
            .starts_with("100644 ")
    );

    let d = unstaged(&repo, "run.sh");
    writer
        .stage_lines("run.sh", &d.stamp, &[pick(&d, 0, &["#!/bin/sh"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("run.sh"), b"#!/bin/sh\n");
    assert!(
        repo.git(&["ls-files", "-s", "run.sh"])
            .starts_with("100755 ")
    );
}

#[tokio::test]
async fn partial_stage_preserves_crlf() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\r\nb\r\nc\r\n");
    repo.commit("init");
    repo.write("f.txt", b"a\r\nB\r\nb\r\nc\r\nD\r\n");
    let d = unstaged(&repo, "f.txt");
    assert!(d.crlf);
    let (writer, _) = repo.writer();

    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["B"])])
        .await
        .unwrap();

    assert_eq!(repo.index_content("f.txt"), b"a\r\nB\r\nb\r\nc\r\n");
}

#[tokio::test]
async fn partial_stage_handles_missing_trailing_newline() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"one\ntwo\nthree");
    repo.commit("init");
    let (writer, _) = repo.writer();

    // A line added at the top; the unterminated last line is context.
    repo.write("f.txt", b"zero\none\ntwo\nthree");
    let d = unstaged(&repo, "f.txt");
    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["zero"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"zero\none\ntwo\nthree");

    // The unterminated last line itself changes, still unterminated.
    repo.write("f.txt", b"zero\none\ntwo\nTHREE");
    let d = unstaged(&repo, "f.txt");
    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["three", "THREE"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"zero\none\ntwo\nTHREE");

    // A newline added at the end.
    repo.write("f.txt", b"zero\none\ntwo\nTHREE\n");
    let d = unstaged(&repo, "f.txt");
    writer
        .stage_lines("f.txt", &d.stamp, &[whole_hunk(&d, 0)])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"zero\none\ntwo\nTHREE\n");
}

#[tokio::test]
async fn line_staging_a_binary_file_is_refused() {
    let repo = TestRepo::new();
    repo.write("bin.dat", b"a\0b\n");
    repo.commit("init");
    repo.write("bin.dat", b"a\0c\n");
    let (writer, oplog) = repo.writer();
    let index = index_file(&repo);

    let err = writer
        .stage_lines(
            "bin.dat",
            &unstaged(&repo, "bin.dat").stamp,
            &[LineSelection {
                hunk: 0,
                lines: vec![0],
            }],
        )
        .await
        .unwrap_err();

    assert!(err.message.contains("binary"), "{err:?}");
    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(index_file(&repo), index);
    // The queue still works.
    writer.stage(&paths(&["bin.dat"])).await.unwrap();
}

#[tokio::test]
async fn mixed_line_endings_are_staged_exactly_or_refused_safely() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\r\nb\nc\r\nd\n");
    repo.commit("init");
    // The added line ends in LF while others end in CRLF.
    repo.write("f.txt", b"a\r\nb\nnew\nc\r\nd\nlast\r\n");
    let d = unstaged(&repo, "f.txt");
    let (writer, _) = repo.writer();
    let index = index_file(&repo);

    match writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["new"])])
        .await
    {
        Ok(()) => assert_eq!(repo.index_content("f.txt"), b"a\r\nb\nnew\nc\r\nd\n"),
        Err(err) => {
            assert!(err.message.contains("stage the whole file"), "{err:?}");
            assert_eq!(index_file(&repo), index, "the index must be unchanged");
        }
    }
    // Whole-file staging always works.
    writer.stage(&paths(&["f.txt"])).await.unwrap();
    assert_eq!(
        repo.index_content("f.txt"),
        b"a\r\nb\nnew\nc\r\nd\nlast\r\n"
    );

    // Every line around it ends in CRLF, so `git apply --check` alone cannot see that
    // the added line ends in LF.
    repo.write("g.txt", b"a\r\nb\r\nc\r\n");
    repo.commit("crlf");
    repo.write("g.txt", b"a\r\nb\r\nnew\nc\r\n");
    let d = unstaged(&repo, "g.txt");
    let index = index_file(&repo);
    match writer
        .stage_lines("g.txt", &d.stamp, &[pick(&d, 0, &["new"])])
        .await
    {
        Ok(()) => assert_eq!(repo.index_content("g.txt"), b"a\r\nb\r\nnew\nc\r\n"),
        Err(err) => {
            assert!(err.message.contains("stage the whole file"), "{err:?}");
            assert_eq!(index_file(&repo), index, "the index must be unchanged");
        }
    }
}

#[tokio::test]
async fn lines_that_are_not_valid_utf8_are_refused_safely() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\nb\n");
    repo.commit("init");
    repo.write("f.txt", b"a\n\xff\xfe latin\nb\n");
    let d = unstaged(&repo, "f.txt");
    let (writer, _) = repo.writer();
    let index = index_file(&repo);

    let err = writer
        .stage_lines("f.txt", &d.stamp, &[whole_hunk(&d, 0)])
        .await
        .unwrap_err();

    assert!(err.message.contains("stage the whole file"), "{err:?}");
    assert_eq!(index_file(&repo), index);
}

#[tokio::test]
async fn a_selection_that_no_longer_matches_the_index_changes_nothing() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\nb\nc\n");
    repo.commit("init");
    repo.write("f.txt", b"a\nB\nc\n");
    let (writer, _) = repo.writer();
    // Selecting a context line is refused before Git runs.
    let err = writer
        .stage_lines(
            "f.txt",
            &unstaged(&repo, "f.txt").stamp,
            &[LineSelection {
                hunk: 0,
                lines: vec![0],
            }],
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("unchanged"), "{err:?}");
    let err = writer
        .stage_lines(
            "f.txt",
            &unstaged(&repo, "f.txt").stamp,
            &[LineSelection {
                hunk: 5,
                lines: vec![1],
            }],
        )
        .await
        .unwrap_err();
    assert!(err.message.contains("hunk"), "{err:?}");
    assert!(repo.git(&["diff", "--cached", "--name-only"]).is_empty());
}

#[tokio::test]
async fn part_of_a_hunk_after_an_unterminated_last_line_stages_exactly() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"x");
    repo.commit("init");
    repo.write("f.txt", b"x\ny");
    let (writer, _) = repo.writer();
    let d = unstaged(&repo, "f.txt");

    // Only the appended line: `x` keeps its place and gains the newline `y` needs.
    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["y"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"x\ny");
    repo.git(&["reset", "-q", "--", "f.txt"]);

    // Only the new `x` line, after the old one.
    let d = unstaged(&repo, "f.txt");
    let DiffBody::Text(hunks) = &d.body else {
        panic!("text");
    };
    let added_x = hunks[0]
        .lines
        .iter()
        .position(|l| l.kind == LineKind::Add && l.text == "x")
        .unwrap() as u32;
    writer
        .stage_lines(
            "f.txt",
            &d.stamp,
            &[LineSelection {
                hunk: 0,
                lines: vec![added_x],
            }],
        )
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"x\nx\n");
}

#[tokio::test]
async fn unstaging_part_of_a_hunk_after_an_unterminated_last_line_is_exact() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"x");
    repo.commit("init");
    repo.write("f.txt", b"x\ny");
    repo.git(&["add", "f.txt"]);
    let (writer, _) = repo.writer();

    // Unstage only `y`: the index keeps the new `x` line with its newline.
    let s = staged(&repo, "f.txt");
    writer
        .unstage_lines("f.txt", &s.stamp, &[pick(&s, 0, &["y"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"x\n");

    // Unstage only the removal of the unterminated `x`: it comes back before the rest.
    repo.git(&["add", "f.txt"]);
    let s = staged(&repo, "f.txt");
    let DiffBody::Text(hunks) = &s.body else {
        panic!("text");
    };
    let removed_x = hunks[0]
        .lines
        .iter()
        .position(|l| l.kind == LineKind::Del)
        .unwrap() as u32;
    writer
        .unstage_lines(
            "f.txt",
            &s.stamp,
            &[LineSelection {
                hunk: 0,
                lines: vec![removed_x],
            }],
        )
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"x\nx\ny");
}

/// A tiny deterministic generator, so a failure names a case that can be rerun.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// A small file as `(text, ending)` lines; the last line's ending may be empty.
fn generate(rng: &mut Rng, style: u64, lines: usize) -> Vec<(&'static str, &'static str)> {
    const TEXTS: [&str; 6] = ["a", "b", "", "}", "a", "x y"];
    (0..lines)
        .map(|_| {
            let text = TEXTS[rng.below(TEXTS.len() as u64) as usize];
            let ending = match style {
                0 => "\n",
                1 => "\r\n",
                _ if rng.below(2) == 0 => "\n",
                _ => "\r\n",
            };
            (text, ending)
        })
        .collect()
}

fn render(lines: &[(&str, &str)], final_newline: bool) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, (text, ending)) in lines.iter().enumerate() {
        out.extend_from_slice(text.as_bytes());
        if i + 1 < lines.len() || final_newline {
            out.extend_from_slice(ending.as_bytes());
        }
    }
    out
}

fn split(data: &[u8]) -> Vec<&[u8]> {
    data.split_inclusive(|&b| b == b'\n').collect()
}

/// What the index must hold after the `picked` lines of hunk 0 are applied, worked out
/// here from the file contents the test wrote: base lines that are kept, with the chosen
/// lines of the other side inserted after the base line they follow. A line with no
/// newline that is no longer last gets one.
fn model(d: &FileDiff, picked: &[u32], reverse: bool, old: &[u8], new: &[u8]) -> Vec<u8> {
    let DiffBody::Text(hunks) = &d.body else {
        panic!("text");
    };
    let hunk = &hunks[0];
    let (base, other) = if reverse {
        (split(new), split(old))
    } else {
        (split(old), split(new))
    };
    let (start, count) = if reverse {
        (hunk.new_start, hunk.new_lines)
    } else {
        (hunk.old_start, hunk.old_lines)
    };
    let mut keep = vec![true; base.len()];
    let mut inserts: Vec<(usize, &[u8])> = Vec::new();
    let mut after = (start - u32::from(count > 0)) as usize;
    for (i, line) in hunk.lines.iter().enumerate() {
        let chosen = picked.contains(&(i as u32));
        let (base_no, other_no) = if reverse {
            (line.new_no, line.old_no)
        } else {
            (line.old_no, line.new_no)
        };
        match base_no {
            Some(n) => {
                if chosen {
                    keep[n as usize - 1] = false;
                }
                after = n as usize;
            }
            None if chosen => inserts.push((after, other[other_no.unwrap() as usize - 1])),
            None => {}
        }
    }
    let mut lines: Vec<&[u8]> = Vec::new();
    for p in 0..=base.len() {
        if p > 0 && keep[p - 1] {
            lines.push(base[p - 1]);
        }
        lines.extend(inserts.iter().filter(|(at, _)| *at == p).map(|(_, l)| *l));
    }
    let newline: &[u8] = if d.crlf { b"\r\n" } else { b"\n" };
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        out.extend_from_slice(line);
        if i + 1 < lines.len() && !line.ends_with(b"\n") {
            out.extend_from_slice(newline);
        }
    }
    out
}

/// For generated small files (LF, CRLF and mixed endings, with and without a final
/// newline, empty and repeated lines) and every subset of the changed lines of the first
/// hunk, staging and unstaging lines either gives exactly the expected index content or is
/// refused with the index unchanged.
#[tokio::test]
async fn every_line_subset_of_generated_files_stages_exactly_or_not_at_all() {
    let repo = TestRepo::new();
    repo.commit("init");
    let (writer, _) = repo.writer();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut exact, mut refused) = (0, 0);
    for case in 0..48 {
        let reverse = case % 2 == 1;
        let style = rng.below(3);
        let count = rng.below(5) as usize;
        let old_lines = generate(&mut rng, style, count);
        let mut new_lines = old_lines.clone();
        for _ in 0..1 + rng.below(3) {
            let edit = rng.below(3);
            let at = rng.below(new_lines.len() as u64 + 1) as usize;
            let fresh = generate(&mut rng, style, 1)[0];
            match edit {
                0 => new_lines.insert(at, fresh),
                1 if at < new_lines.len() => {
                    new_lines.remove(at);
                }
                _ if at < new_lines.len() => new_lines[at] = fresh,
                _ => new_lines.push(fresh),
            }
        }
        let old = render(&old_lines, rng.below(2) == 0);
        let new = render(&new_lines, rng.below(2) == 0);
        if old == new {
            continue;
        }
        let path = format!("case-{case}.txt");
        repo.write(&path, &old);
        repo.git(&["add", "--", &path]);
        repo.git(&["commit", "-q", "-m", &path]);
        repo.write(&path, &new);
        if reverse {
            repo.git(&["add", "--", &path]);
        }
        let d = if reverse {
            staged(&repo, &path)
        } else {
            unstaged(&repo, &path)
        };
        let DiffBody::Text(hunks) = &d.body else {
            panic!("case {case}: not text");
        };
        let changed: Vec<u32> = hunks[0]
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.kind != LineKind::Context)
            .map(|(i, _)| i as u32)
            .take(5)
            .collect();
        for mask in 1u32..(1 << changed.len()) {
            let picked: Vec<u32> = (0..changed.len())
                .filter(|b| mask & (1 << b) != 0)
                .map(|b| changed[b])
                .collect();
            let before = repo.index_content(&path);
            let selection = [LineSelection {
                hunk: 0,
                lines: picked.clone(),
            }];
            let result = if reverse {
                writer.unstage_lines(&path, &d.stamp, &selection).await
            } else {
                writer.stage_lines(&path, &d.stamp, &selection).await
            };
            let context = format!("case {case} {old:?} -> {new:?}, lines {picked:?}");
            match result {
                Ok(()) => {
                    let want = model(&d, &picked, reverse, &old, &new);
                    assert_eq!(repo.index_content(&path), want, "{context}");
                    exact += 1;
                }
                Err(err) => {
                    // Only mixed line endings may be beyond an exact patch.
                    assert_eq!(style, 2, "{context}: {err:?}");
                    assert!(
                        err.message.contains("stage the whole file"),
                        "{context}: {err:?}"
                    );
                    assert_eq!(repo.index_content(&path), before, "{context}");
                    refused += 1;
                }
            }
            // Back to the state the diff was read from.
            if reverse {
                repo.git(&["add", "--", &path]);
            } else {
                repo.git(&["reset", "-q", "--", &path]);
            }
        }
    }
    println!("exact: {exact}, refused (mixed line endings): {refused}");
    assert!(exact > 200, "exact {exact}, refused {refused}");
}

#[tokio::test]
async fn a_line_inserted_above_the_choice_since_it_was_read_is_refused() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"a\nb\n");
    repo.commit("init");
    repo.write("f.txt", b"a\nX\nb\n");
    let (writer, _) = repo.writer();
    let d = unstaged(&repo, "f.txt");
    let choice = pick(&d, 0, &["X"]);
    // An editor saves before the selection arrives: the same index now means `W`.
    repo.write("f.txt", b"a\nW\nX\nb\n");
    let index = index_file(&repo);

    let err = writer
        .stage_lines("f.txt", &d.stamp, &[choice])
        .await
        .unwrap_err();

    assert_eq!(err.message, "The file changed. Refresh and select again.");
    assert_eq!(index_file(&repo), index);
    // Read again, the same choice of `X` stages `X`.
    let d = unstaged(&repo, "f.txt");
    writer
        .stage_lines("f.txt", &d.stamp, &[pick(&d, 0, &["X"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), b"a\nX\nb\n");
}

#[tokio::test]
async fn a_stage_queued_before_stage_lines_makes_it_refuse_not_misapply() {
    let repo = TestRepo::new();
    repo.write("f.txt", numbered(1..=10).as_bytes());
    repo.commit("init");
    let changed = numbered(1..=10)
        .replace("line 2\n", "TWO\n")
        .replace("line 9\n", "NINE\n");
    repo.write("f.txt", changed.as_bytes());
    let (writer, _) = repo.writer();
    let d = unstaged(&repo, "f.txt");
    let paths = paths(&["f.txt"]);

    // The whole-file stage is queued first; the line stage reads inside its own turn.
    let hunk = [whole_hunk(&d, 0)];
    let (staged_all, lines) = tokio::join!(
        writer.stage(&paths),
        writer.stage_lines("f.txt", &d.stamp, &hunk),
    );

    staged_all.unwrap();
    assert_eq!(
        lines.unwrap_err().message,
        "The file changed. Refresh and select again."
    );
    assert_eq!(repo.index_content("f.txt"), changed.as_bytes());

    // The other order: the lines are staged, then the whole file.
    repo.git(&["reset", "-q", "--", "f.txt"]);
    let d = unstaged(&repo, "f.txt");
    let hunk = [whole_hunk(&d, 0)];
    let (lines, staged_all) = tokio::join!(
        writer.stage_lines("f.txt", &d.stamp, &hunk),
        writer.stage(&paths),
    );
    lines.unwrap();
    staged_all.unwrap();
    assert_eq!(repo.index_content("f.txt"), changed.as_bytes());
}

#[tokio::test]
async fn two_line_stages_issued_together_never_both_apply_to_a_stale_read() {
    let repo = TestRepo::new();
    repo.write("f.txt", numbered(1..=20).as_bytes());
    repo.commit("init");
    let changed = numbered(1..=20)
        .replace("line 2\n", "TWO\n")
        .replace("line 18\n", "EIGHTEEN\n");
    repo.write("f.txt", changed.as_bytes());
    let (writer, _) = repo.writer();
    let d = unstaged(&repo, "f.txt");

    let (one, two) = ([whole_hunk(&d, 0)], [whole_hunk(&d, 1)]);
    let (first, second) = tokio::join!(
        writer.stage_lines("f.txt", &d.stamp, &one),
        writer.stage_lines("f.txt", &d.stamp, &two),
    );

    // The first changes the index, so the second's selection no longer describes it.
    first.unwrap();
    assert_eq!(
        second.unwrap_err().message,
        "The file changed. Refresh and select again."
    );
    let first_only = numbered(1..=20).replace("line 2\n", "TWO\n");
    assert_eq!(repo.index_content("f.txt"), first_only.as_bytes());
    // Selected again from a fresh read, the rest stages.
    let d = unstaged(&repo, "f.txt");
    writer
        .stage_lines("f.txt", &d.stamp, &[whole_hunk(&d, 0)])
        .await
        .unwrap();
    assert_eq!(repo.index_content("f.txt"), changed.as_bytes());
}

// ---- discard ----

#[tokio::test]
async fn discard_refuses_a_tracked_file_that_is_now_a_folder() {
    let repo = TestRepo::new();
    repo.write("a", b"tracked file\n");
    repo.commit("init");
    std::fs::remove_file(repo.path().join("a")).unwrap();
    repo.write("a/.env", b"SECRET=1\n");
    repo.write("a/new.txt", b"new\n");
    let (writer, oplog) = repo.writer();

    let err = writer.discard(&paths(&["a"])).await.unwrap_err();

    assert!(err.message.contains("\"a\""), "{err:?}");
    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(repo.read("a/.env"), b"SECRET=1\n");
    assert_eq!(repo.read("a/new.txt"), b"new\n");
}

#[cfg(unix)]
#[tokio::test]
async fn discard_refuses_a_tracked_file_whose_folder_is_now_a_file_or_a_link() {
    let repo = TestRepo::new();
    repo.write("d/f", b"tracked\n");
    repo.write("e/f", b"tracked\n");
    repo.commit("init");
    std::fs::remove_dir_all(repo.path().join("d")).unwrap();
    repo.write("d", b"a file where the folder was\n");
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("f"), b"outside\n").unwrap();
    std::fs::remove_dir_all(repo.path().join("e")).unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path().join("e")).unwrap();
    let (writer, oplog) = repo.writer();

    for path in ["d/f", "e/f"] {
        let err = writer.discard(&paths(&[path])).await.unwrap_err();
        assert!(err.message.contains(path), "{err:?}");
    }

    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(repo.read("d"), b"a file where the folder was\n");
    assert!(
        repo.path()
            .join("e")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(outside.path().join("f")).unwrap(),
        b"outside\n"
    );
}

/// A tracked submodule is a real folder on disk: discarding it would change the files
/// inside it, which GitPerseus never does, so the discard is refused with the app's sentence,
/// no Git command runs and nothing is discarded, the other file named with it neither.
#[tokio::test]
async fn discard_with_a_submodule_is_refused_and_leaves_everything_alone() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"head\n");
    repo.write("sub/inside.txt", b"committed in the submodule\n");
    let in_sub = |args: &[&str]| {
        let mut all = vec![
            "-C",
            "sub",
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
        ];
        all.extend_from_slice(args);
        repo.git(&all);
    };
    in_sub(&["init", "-q", "-b", "main"]);
    in_sub(&["add", "inside.txt"]);
    in_sub(&["commit", "-q", "-m", "sub"]);
    repo.git(&["add", "f.txt", "sub"]);
    repo.commit("init");
    assert!(repo.git(&["ls-files", "-s", "sub"]).starts_with("160000 "));
    repo.write("f.txt", b"changed\n");
    repo.write("sub/inside.txt", b"changed in the submodule\n");
    repo.write("sub/untracked.txt", b"untracked in the submodule\n");
    let (writer, oplog) = repo.writer();

    let err = writer.discard(&paths(&["sub", "f.txt"])).await.unwrap_err();

    assert_eq!(err.message, SUBMODULE_NOT_DISCARDED);
    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(repo.read("f.txt"), b"changed\n");
    assert_eq!(repo.read("sub/inside.txt"), b"changed in the submodule\n");
    assert_eq!(
        repo.read("sub/untracked.txt"),
        b"untracked in the submodule\n"
    );
    assert!(repo.path().join("sub/.git").is_dir());
}

/// A tracked submodule whose path is now a file or a symbolic link is refused: Git's
/// restore would put an empty folder there and the file's content would be lost.
#[cfg(unix)]
#[tokio::test]
async fn discard_refuses_a_submodule_path_that_is_now_a_file_or_a_link() {
    let repo = TestRepo::new();
    repo.write("f.txt", b"head\n");
    repo.commit("init");
    let head = repo.git(&["rev-parse", "HEAD"]);
    for sub in ["s1", "s2"] {
        repo.git(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},{sub}", head.trim()),
        ]);
    }
    // Not `commit`: its `add -A` would drop the gitlinks, which have no folder on disk.
    repo.git(&["commit", "-q", "-m", "submodules"]);
    repo.write("s1", b"a file the person wrote\n");
    std::os::unix::fs::symlink("f.txt", repo.path().join("s2")).unwrap();
    let (writer, oplog) = repo.writer();

    for path in ["s1", "s2"] {
        let err = writer.discard(&paths(&[path])).await.unwrap_err();
        assert!(err.message.contains(&format!("\"{path}\"")), "{err:?}");
        assert!(err.message.contains("Nothing was discarded"), "{err:?}");
    }

    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(repo.read("s1"), b"a file the person wrote\n");
    assert!(
        repo.path()
            .join("s2")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

/// A path that cannot be looked at (no permission on its folder) is refused, not
/// taken as missing.
#[cfg(unix)]
#[tokio::test]
async fn discard_refuses_a_path_it_cannot_look_at() {
    use std::os::unix::fs::PermissionsExt;
    let repo = TestRepo::new();
    repo.write("locked/f.txt", b"head\n");
    repo.commit("init");
    repo.write("locked/f.txt", b"changed\n");
    let locked = repo.path().join("locked");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let (writer, oplog) = repo.writer();

    let err = writer.discard(&paths(&["locked/f.txt"])).await.unwrap_err();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(err.message.contains("\"locked/f.txt\""), "{err:?}");
    assert!(err.message.contains("Nothing was discarded"), "{err:?}");
    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(repo.read("locked/f.txt"), b"changed\n");
}

#[tokio::test]
async fn discard_restores_tracked_and_deletes_untracked() {
    let repo = TestRepo::new();
    repo.write("tracked.txt", b"head\n");
    repo.write("deleted.txt", b"keep me\n");
    repo.write(".gitignore", b"*.log\n");
    repo.commit("init");
    // A staged change, then a further unstaged one: discard keeps the staged one.
    repo.write("tracked.txt", b"staged\n");
    repo.git(&["add", "tracked.txt"]);
    repo.write("tracked.txt", b"staged\nunstaged\n");
    std::fs::remove_file(repo.path().join("deleted.txt")).unwrap();
    repo.write("junk.txt", b"junk\n");
    repo.write("named.log", b"ignored but named\n");
    repo.write("folder/a.txt", b"a\n");
    repo.write("folder/deep/b.txt", b"b\n");
    repo.write("folder/keep.log", b"ignored inside a named folder\n");
    repo.write("other.txt", b"not named\n");
    repo.write("other.log", b"ignored, not named\n");
    let (writer, _) = repo.writer();

    writer
        .discard(&paths(&[
            "tracked.txt",
            "deleted.txt",
            "junk.txt",
            "named.log",
            "folder/",
        ]))
        .await
        .unwrap();

    assert_eq!(repo.read("tracked.txt"), b"staged\n");
    assert_eq!(repo.index_content("tracked.txt"), b"staged\n");
    assert_eq!(repo.read("deleted.txt"), b"keep me\n");
    let p = repo.path();
    assert!(!p.join("junk.txt").exists());
    assert!(!p.join("named.log").exists());
    assert!(!p.join("folder/a.txt").exists());
    assert!(!p.join("folder/deep").exists());
    assert_eq!(
        repo.read("folder/keep.log"),
        b"ignored inside a named folder\n"
    );
    assert_eq!(repo.read("other.txt"), b"not named\n");
    assert_eq!(repo.read("other.log"), b"ignored, not named\n");
}

#[cfg(unix)]
#[tokio::test]
async fn discard_removes_an_untracked_symlink_to_a_folder_not_its_target() {
    let repo = TestRepo::new();
    repo.commit("init");
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("precious.txt"), b"precious\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path().join("link")).unwrap();
    let (writer, _) = repo.writer();

    writer.discard(&paths(&["link"])).await.unwrap();

    assert!(repo.path().join("link").symlink_metadata().is_err());
    assert_eq!(
        std::fs::read(outside.path().join("precious.txt")).unwrap(),
        b"precious\n"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn discard_of_an_unknown_path_names_it_and_discards_nothing() {
    let repo = TestRepo::new();
    repo.write("tracked.txt", b"head\n");
    repo.commit("init");
    repo.write("tracked.txt", b"changed\n");
    repo.write("junk.txt", b"junk\n");
    let (writer, oplog) = repo.writer();

    let err = writer
        .discard(&paths(&["tracked.txt", "junk.txt", "no-such-file.txt"]))
        .await
        .unwrap_err();

    assert!(err.message.contains("no-such-file.txt"), "{err:?}");
    assert!(oplog.list().is_empty(), "no Git command may run");
    assert_eq!(repo.read("tracked.txt"), b"changed\n");
    assert_eq!(repo.read("junk.txt"), b"junk\n");

    // Paths outside the repository, and paths through a symlinked folder, are refused too.
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("victim.txt"), b"victim\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), repo.path().join("out")).unwrap();
    for bad in ["../x", "/etc/hosts", ".git/config", "out/victim.txt", ""] {
        let err = writer
            .discard(&paths(&["junk.txt", bad]))
            .await
            .unwrap_err();
        assert!(
            matches!(err.kind, ErrorKind::PathOutsideRepo | ErrorKind::Internal),
            "{bad}: {err:?}"
        );
    }
    assert_eq!(
        std::fs::read(outside.path().join("victim.txt")).unwrap(),
        b"victim\n"
    );
    assert_eq!(repo.read("junk.txt"), b"junk\n");
}

#[tokio::test]
async fn discard_refuses_a_nested_repository() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.write("nested/file.txt", b"work\n");
    repo.write("nested/.git/HEAD", b"ref: refs/heads/main\n");
    let (writer, _) = repo.writer();

    let err = writer.discard(&paths(&["nested/"])).await.unwrap_err();

    assert!(err.message.contains("nested"), "{err:?}");
    assert_eq!(repo.read("nested/file.txt"), b"work\n");
}

// ---- commit ----

#[tokio::test]
async fn commit_returns_oid_and_runs_hooks() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.hook(
        "post-commit",
        "#!/bin/sh\ngit log -1 --format=%s > \"$(git rev-parse --git-dir)/hook-ran\"\n",
    );
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();

    let message = "Add a\n\nWith 'quotes', \"double\", $HOME and `ticks`.\n";
    let oid = writer.commit(message, false).await.unwrap();

    assert_eq!(oid, repo.git(&["rev-parse", "HEAD"]));
    assert_eq!(repo.git(&["log", "-1", "--format=%B"]), message.trim_end());
    let ran = std::fs::read_to_string(repo.path().join(".git/hook-ran")).unwrap();
    assert_eq!(ran.trim(), "Add a");
}

#[tokio::test]
async fn amend_keeps_parent_and_changes_oid() {
    let repo = TestRepo::new();
    let parent = repo.commit("first");
    repo.write("a.txt", b"a\n");
    let old = repo.commit("second");
    let (writer, _) = repo.writer();

    // Nothing staged: a message-only amend.
    let new = writer.commit("second, reworded", true).await.unwrap();

    assert_ne!(new, old);
    assert_eq!(repo.git(&["rev-parse", "HEAD^"]), parent);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "second, reworded");
    assert_eq!(
        repo.git(&["show", "--format=", "--name-only", "HEAD"]),
        "a.txt"
    );

    // An empty commit can be reworded too.
    repo.git(&["commit", "-q", "--allow-empty", "-m", "empty"]);
    writer.commit("empty, reworded", true).await.unwrap();
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "empty, reworded");
}

#[tokio::test]
async fn failing_pre_commit_hook_surfaces_its_output() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.hook(
        "pre-commit",
        "#!/bin/sh\necho 'lint: trailing whitespace in a.txt'\necho 'lint failed' >&2\nexit 1\n",
    );
    repo.write("a.txt", b"a \n");
    repo.git(&["add", "a.txt"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    let (writer, _) = repo.writer();

    let err = writer.commit("Add a", false).await.unwrap_err();

    assert_eq!(err.kind, ErrorKind::GitFailed);
    let detail = err.detail.unwrap_or_default();
    assert!(
        detail.contains("lint: trailing whitespace in a.txt"),
        "{detail}"
    );
    assert!(detail.contains("lint failed"), "{detail}");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    // The queue still works after the failure.
    std::fs::remove_file(repo.path().join(".git/hooks/pre-commit")).unwrap();
    writer.commit("Add a", false).await.unwrap();
}

#[tokio::test]
async fn commit_with_empty_message_is_refused() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, oplog) = repo.writer();

    for message in ["", "   ", "\n\t \n"] {
        let err = writer.commit(message, false).await.unwrap_err();
        assert!(err.message.contains("message"), "{err:?}");
    }
    assert!(oplog.list().is_empty(), "no Git command may run");
}

#[tokio::test]
async fn commit_with_nothing_staged_is_refused() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.write("untracked.txt", b"u\n");
    let (writer, _) = repo.writer();

    let err = writer.commit("Nothing", false).await.unwrap_err();

    assert!(err.message.contains("Nothing is staged"), "{err:?}");
}

#[tokio::test]
async fn commit_without_an_identity_asks_to_set_one() {
    let repo = TestRepo::new();
    repo.commit("init");
    repo.git(&["config", "--unset", "user.name"]);
    repo.git(&["config", "--unset", "user.email"]);
    // Otherwise Git may make up an address from the host name.
    repo.git(&["config", "user.useConfigOnly", "true"]);
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();

    let err = writer.commit("Add a", false).await.unwrap_err();

    assert!(err.message.contains("user.name"), "{err:?}");
    assert!(err.message.contains("user.email"), "{err:?}");
}

#[tokio::test]
async fn gpg_signing_failure_adds_the_pinentry_hint() {
    let repo = TestRepo::new();
    repo.commit("init");
    let gpg = repo.path().join(".git/fake-gpg");
    write_executable(
        &gpg,
        "#!/bin/sh\necho 'gpg: signing failed: Inappropriate ioctl for device' >&2\nexit 1\n",
    );
    repo.git(&["config", "gpg.program", gpg.to_str().unwrap()]);
    repo.git(&["config", "commit.gpgsign", "true"]);
    repo.git(&["config", "user.signingkey", "ABCDEF"]);
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();

    let err = writer.commit("Signed", false).await.unwrap_err();

    assert!(
        err.message.ends_with(
            "Install a graphical pinentry (for example pinentry-mac) to sign commits from GitPerseus."
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn first_commit_in_an_empty_repository() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\ntwo\n");
    repo.write("b.txt", b"b\n");
    let (writer, _) = repo.writer();

    writer.stage(&paths(&["a.txt", "b.txt"])).await.unwrap();
    writer.unstage(&paths(&["b.txt"])).await.unwrap();
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");
    let s = staged(&repo, "a.txt");
    writer
        .unstage_lines("a.txt", &s.stamp, &[pick(&s, 0, &["two"])])
        .await
        .unwrap();
    assert_eq!(repo.index_content("a.txt"), b"one\n");

    let oid = writer.commit("First", false).await.unwrap();

    assert_eq!(oid, repo.git(&["rev-parse", "HEAD"]));
    assert_eq!(repo.git(&["show", "HEAD:a.txt"]), "one");
    assert!(repo.git(&["ls-tree", "--name-only", "HEAD"]) == "a.txt");
}

// ---- speed ----

/// Copies `target/fixtures/tree` (the 50,000-file fixture, 200 files modified) and times
/// `stage`, `unstage` and `stage_lines` of one modified file. Run with
/// `cargo test -p perseus-core --release --test it index_ops:: -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "timing: needs the fixtures from `npm run fixtures`"]
async fn stage_timing_on_the_50000_file_fixture() {
    use std::process::Command;
    use std::time::{Duration, Instant};

    const RUNS: usize = 15;
    const GATE: Duration = Duration::from_millis(100);
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/fixtures/tree")
        .canonicalize()
        .expect("target/fixtures/tree (run `npm run fixtures`)");
    // The shared fixture is read-only: only `git` reads with optional locks off, and `cp`.
    let home = tempfile::tempdir().unwrap();
    let modified = crate::common::git_command(home.path())
        .args(["diff", "--name-only", "-z"])
        .current_dir(&fixture)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .unwrap();
    let modified = String::from_utf8(modified.stdout).unwrap();
    let file = modified
        .split('\0')
        .next()
        .expect("a modified file")
        .to_string();

    let root = tempfile::tempdir().unwrap();
    let copy = root.path().join("tree");
    let ok = Command::new("cp")
        .args(["-R", "-p"])
        .arg(&fixture)
        .arg(&copy)
        .status()
        .unwrap()
        .success();
    assert!(ok, "copy the fixture");
    let repo = perseus_core::Repo::open_isolated(&copy).unwrap();
    let git = perseus_core::platform::locate_git().unwrap();
    let oplog = std::sync::Arc::new(perseus_core::oplog::OpLog::new(|_| {}));
    let home = root.path().join("home");
    let env = crate::common::git_env(&home, std::path::Path::new("/dev/null"));
    let runner = perseus_core::write::GitRunner::new(
        git,
        perseus_core::write::EnvSource::fixed(env),
        oplog,
        None,
        None,
    );
    let writer = perseus_core::write::RepoWriter::new(repo.clone(), std::sync::Arc::new(runner), 1);
    let one = vec![file.clone()];
    // Warm up, and let Git refresh the copied index's file times once.
    writer.stage(&one).await.unwrap();
    writer.unstage(&one).await.unwrap();

    let median = |mut times: Vec<Duration>| {
        times.sort();
        times[times.len() / 2]
    };
    let (mut stage, mut unstage, mut lines) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..RUNS {
        let t = Instant::now();
        writer.stage(&one).await.unwrap();
        stage.push(t.elapsed());
        let t = Instant::now();
        writer.unstage(&one).await.unwrap();
        unstage.push(t.elapsed());
        // The interface already has the diff it selected from; `stage_lines` reads its own.
        let d = diff::worktree_file(&repo, &file, WorktreeSide::Unstaged).unwrap();
        let t = Instant::now();
        writer
            .stage_lines(&file, &d.stamp, &[whole_hunk(&d, 0)])
            .await
            .unwrap();
        lines.push(t.elapsed());
        writer.unstage(&one).await.unwrap();
    }
    let (stage, unstage, lines) = (median(stage), median(unstage), median(lines));
    println!("file: {file}");
    println!("stage median {stage:?}; unstage median {unstage:?}; stage_lines median {lines:?}");
    for (name, t) in [
        ("stage", stage),
        ("unstage", unstage),
        ("stage_lines", lines),
    ] {
        assert!(t < GATE, "{name} median {t:?} is not under {GATE:?}");
    }
}

//! Automatic resolution asks Git before it writes: files Git converts when it writes
//! them (line endings, an encoding, a filter) and files Git does not merge as text are
//! left; a file is written only while it holds exactly what Git's own merge of the three
//! versions leaves, at real stops of a merge, a rebase and a cherry-pick in each conflict
//! style.

mod common;

use std::path::PathBuf;

use common::TestRepo;
use memegit_core::resolve::ops::auto_resolved;
use memegit_core::resolve::{AutoOutcome, LeftReason, resolve};
use memegit_core::write::{FastForward, OpOutcome};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/auto_resolve")
}

fn fixture(case: &str, file: &str) -> Vec<u8> {
    let path = fixtures().join(case).join(file);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The trial case `case`: base, ours, theirs.
fn sides(case: &str) -> [Vec<u8>; 3] {
    ["base", "ours", "theirs"].map(|f| fixture(case, f))
}

/// Every trial case in the fixtures, by name, sorted.
fn every_case() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// One file of a repository: its path and its base, ours and theirs bytes as written to
/// the working tree before each commit.
type File = (String, [Vec<u8>; 3]);

/// A repository whose `main` holds each file's ours and whose `other` holds its theirs,
/// both from a commit holding its base; `setup` runs first (configuration, attributes);
/// `main` checked out.
fn diverged(files: &[File], setup: impl FnOnce(&TestRepo)) -> TestRepo {
    let repo = TestRepo::new();
    setup(&repo);
    repo.write("keep.txt", b"keep\n");
    let commit = |i: usize, msg: &str| {
        for (path, sides) in files {
            repo.write(path, &sides[i]);
        }
        repo.commit(msg);
    };
    commit(0, "base");
    repo.git(&["switch", "-q", "-c", "other"]);
    commit(2, "theirs");
    repo.git(&["switch", "-q", "main"]);
    commit(1, "ours");
    repo
}

#[derive(Clone, Copy, Debug)]
enum Op {
    Merge,
    Rebase,
    CherryPick,
}

/// [`diverged`], stopped with conflicts by `op` (`other` merged into `main`, `main`
/// rebased onto `other`, or `other`'s commit picked onto `main`).
async fn stopped(files: &[File], op: Op, setup: impl FnOnce(&TestRepo)) -> TestRepo {
    let repo = diverged(files, setup);
    let (writer, _) = repo.clean_writer();
    let outcome = match op {
        Op::Merge => writer.merge("other", FastForward::Never).await,
        Op::Rebase => writer.rebase("other").await,
        Op::CherryPick => {
            let oid = repo.git(&["rev-parse", "other"]);
            writer.cherry_pick(&oid).await
        }
    }
    .unwrap();
    assert_eq!(outcome, OpOutcome::Conflicts, "{op:?}");
    repo
}

fn case(path: &str, name: &str) -> File {
    (path.to_owned(), sides(name))
}

/// Every line break of `bytes` as CR LF.
fn crlf(bytes: &[u8]) -> Vec<u8> {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .replace('\n', "\r\n")
        .into_bytes()
}

/// `text` in UTF-16LE.
fn utf16le(bytes: &[u8]) -> Vec<u8> {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// The outcome of `path` in a run.
fn outcome_of(run: &memegit_core::resolve::AutoResolveRun, path: &str) -> AutoOutcome {
    run.files
        .iter()
        .find(|f| f.path == path)
        .unwrap_or_else(|| panic!("{path} not in {run:?}"))
        .outcome
        .clone()
}

fn left(reason: LeftReason) -> AutoOutcome {
    AutoOutcome::Left { reason }
}

/// Runs over the stop of `repo`: each file in `expect` has its outcome (`None`: resolved)
/// and every file left keeps its bytes.
async fn expect_outcomes(repo: &TestRepo, expect: &[(&str, Option<AutoOutcome>)]) {
    let before: Vec<Vec<u8>> = expect.iter().map(|(p, _)| repo.read(p)).collect();
    let (writer, _) = repo.clean_writer();
    let run = writer.auto_resolve(None).await.unwrap();
    for ((path, want), before) in expect.iter().zip(before) {
        let got = outcome_of(&run, path);
        match want {
            None => assert!(
                matches!(got, AutoOutcome::Resolved { .. }),
                "{path}: {got:?}"
            ),
            Some(want) => {
                assert_eq!(&got, want, "{path}");
                assert_eq!(repo.read(path), before, "{path} was changed");
            }
        }
    }
}

const ADD_FNS: &str = "a_rust_add_fns";

#[tokio::test(flavor = "current_thread")]
async fn a_file_git_writes_with_crlf_line_endings_is_left() {
    let files = [
        ("src/lib.rs".to_owned(), sides(ADD_FNS).map(|s| crlf(&s))),
        case("src/plain.ts", "b_ts_imports"),
    ];
    let repo = stopped(&files, Op::Merge, |repo| {
        repo.write(".gitattributes", b"*.rs text eol=crlf\n");
    })
    .await;
    expect_outcomes(
        &repo,
        &[
            ("src/lib.rs", Some(left(LeftReason::Converted))),
            ("src/plain.ts", None),
        ],
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_file_written_through_core_autocrlf_is_left() {
    let files = [("src/lib.rs".to_owned(), sides(ADD_FNS).map(|s| crlf(&s)))];
    let repo = stopped(&files, Op::Merge, |repo| {
        repo.git(&["config", "core.autocrlf", "true"]);
    })
    .await;
    expect_outcomes(&repo, &[("src/lib.rs", Some(left(LeftReason::Converted)))]).await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_file_with_a_working_tree_encoding_is_left() {
    let files = [("src/lib.rs".to_owned(), sides(ADD_FNS).map(|s| utf16le(&s)))];
    let repo = stopped(&files, Op::Merge, |repo| {
        repo.write(
            ".gitattributes",
            b"*.rs text working-tree-encoding=UTF-16LE\n",
        );
    })
    .await;
    expect_outcomes(&repo, &[("src/lib.rs", Some(left(LeftReason::Converted)))]).await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_file_with_a_filter_is_left() {
    let files = [case("src/lib.rs", ADD_FNS)];
    let repo = stopped(&files, Op::Merge, |repo| {
        repo.git(&["config", "filter.same.clean", "cat"]);
        repo.git(&["config", "filter.same.smudge", "cat"]);
        repo.write(".gitattributes", b"*.rs filter=same\n");
    })
    .await;
    expect_outcomes(&repo, &[("src/lib.rs", Some(left(LeftReason::Converted)))]).await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_file_git_does_not_merge_as_text_is_left() {
    for attributes in [
        "*.rs -merge\n",
        "*.rs binary\n",
        "*.rs -text\n",
        "*.rs -diff\n",
        "*.rs merge=mine\n",
    ] {
        let files = [
            case("src/lib.rs", ADD_FNS),
            case("src/plain.ts", "b_ts_imports"),
        ];
        let repo = stopped(&files, Op::Merge, |repo| {
            repo.git(&["config", "merge.mine.driver", "false"]);
            repo.write(".gitattributes", attributes.as_bytes());
        })
        .await;
        let before = repo.read("src/lib.rs");
        let (writer, _) = repo.clean_writer();
        let run = writer.auto_resolve(None).await.unwrap();
        assert_eq!(
            outcome_of(&run, "src/lib.rs"),
            left(LeftReason::NotTextMerge),
            "{attributes}"
        );
        assert_eq!(repo.read("src/lib.rs"), before, "{attributes}");
        assert!(matches!(
            outcome_of(&run, "src/plain.ts"),
            AutoOutcome::Resolved { .. }
        ));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_generated_file_by_attribute_is_left() {
    let files = [case("src/lib.rs", ADD_FNS)];
    let repo = stopped(&files, Op::Merge, |repo| {
        repo.write(".gitattributes", b"*.rs linguist-generated\n");
    })
    .await;
    expect_outcomes(&repo, &[("src/lib.rs", Some(left(LeftReason::Generated)))]).await;
}

#[tokio::test(flavor = "current_thread")]
async fn while_the_attributes_file_is_conflicted_no_file_is_tried() {
    let attributes = [
        "*.md text\n",
        "*.md text\n*.c text\n",
        "*.md text\n*.h text\n",
    ]
    .map(|s| s.as_bytes().to_vec());
    let files = [
        (".gitattributes".to_owned(), attributes),
        case("src/lib.rs", ADD_FNS),
    ];
    let repo = stopped(&files, Op::Merge, |_| {}).await;
    expect_outcomes(
        &repo,
        &[
            (
                ".gitattributes",
                Some(left(LeftReason::AttributesConflicted)),
            ),
            ("src/lib.rs", Some(left(LeftReason::AttributesConflicted))),
        ],
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn a_git_without_the_merge_file_options_leaves_every_file_for_one_reason() {
    let files = [
        case("src/lib.rs", ADD_FNS),
        case("src/plain.ts", "b_ts_imports"),
    ];
    let repo = stopped(&files, Op::Merge, |_| {}).await;
    memegit_core::resolve::ops::hooks::set_old_git(repo.repo().git_dir());
    expect_outcomes(
        &repo,
        &[
            ("src/lib.rs", Some(left(LeftReason::GitTooOld))),
            ("src/plain.ts", Some(left(LeftReason::GitTooOld))),
        ],
    )
    .await;
}

/// A Python class where both sides add a different method at two places: Git leaves two
/// conflict blocks.
fn two_blocks() -> File {
    let base = "class Counter:\n    def a(self):\n        return 1\n\n    def m(self):\n        return 2\n\n    def z(self):\n        return 3\n";
    let ours = "class Counter:\n    def a(self):\n        return 1\n\n    def b(self):\n        return 10\n\n    def m(self):\n        return 2\n\n    def n(self):\n        return 20\n\n    def z(self):\n        return 3\n";
    let theirs = "class Counter:\n    def a(self):\n        return 1\n\n    def c(self):\n        return 11\n\n    def m(self):\n        return 2\n\n    def o(self):\n        return 21\n\n    def z(self):\n        return 3\n";
    (
        "counter.py".to_owned(),
        [base, ours, theirs].map(|s| s.as_bytes().to_vec()),
    )
}

#[tokio::test(flavor = "current_thread")]
async fn two_conflict_blocks_are_resolved_at_every_kind_of_stop_and_style() {
    for op in [Op::Merge, Op::Rebase, Op::CherryPick] {
        for style in [None, Some("diff3"), Some("zdiff3")] {
            let files = [two_blocks()];
            let repo = stopped(&files, op, |repo| {
                if let Some(style) = style {
                    repo.git(&["config", "merge.conflictStyle", style]);
                }
            })
            .await;
            let text = String::from_utf8(repo.read("counter.py")).unwrap();
            assert_eq!(
                text.matches("<<<<<<<").count(),
                2,
                "{op:?} {style:?}:\n{text}"
            );
            let (writer, _) = repo.clean_writer();
            let run = writer.auto_resolve(None).await.unwrap();
            let got = outcome_of(&run, "counter.py");
            assert!(
                matches!(got, AutoOutcome::Resolved { .. }),
                "{op:?} {style:?}: {got:?}"
            );
            let text = String::from_utf8(repo.read("counter.py")).unwrap();
            for name in ["def b", "def c", "def n", "def o"] {
                assert!(text.contains(name), "{op:?} {style:?}: {text}");
            }
        }
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_conflict_block_resolved_by_hand_leaves_the_file() {
    let files = [two_blocks()];
    let repo = stopped(&files, Op::Merge, |_| {}).await;
    // The first block resolved by hand: ours kept, its markers gone.
    let text = String::from_utf8(repo.read("counter.py")).unwrap();
    let start = text.find("<<<<<<<").unwrap();
    let middle = start + text[start..].find("=======").unwrap();
    let end = middle + text[middle..].find(">>>>>>>").unwrap();
    let end = end + text[end..].find('\n').unwrap() + 1;
    let ours_line = start + text[start..].find('\n').unwrap() + 1;
    let by_hand = format!(
        "{}{}{}",
        &text[..start],
        &text[ours_line..middle],
        &text[end..]
    );
    assert_eq!(by_hand.matches("<<<<<<<").count(), 1);
    repo.write("counter.py", by_hand.as_bytes());
    expect_outcomes(
        &repo,
        &[("counter.py", Some(left(LeftReason::ChangedAfterConflict)))],
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn an_edit_outside_the_conflict_blocks_leaves_the_file() {
    let files = [two_blocks()];
    let repo = stopped(&files, Op::Merge, |_| {}).await;
    let text = String::from_utf8(repo.read("counter.py")).unwrap();
    let edited = text.replace("return 3", "return 33");
    assert_ne!(edited, text);
    repo.write("counter.py", edited.as_bytes());
    expect_outcomes(
        &repo,
        &[("counter.py", Some(left(LeftReason::ChangedAfterConflict)))],
    )
    .await;
    // Nothing was listed as resolved.
    assert!(auto_resolved(&repo.repo()).unwrap().is_empty());
}

/// Every trial case, at real stops of each kind and in each conflict style: the working
/// file Git left matches Git's own merge of the stages (no file is left as changed after
/// the conflict), and every file the run resolves is one the merge alone resolves.
#[tokio::test(flavor = "current_thread")]
async fn gits_own_merge_matches_the_working_file_of_every_trial_case() {
    let names = every_case();
    let files: Vec<File> = names
        .iter()
        .map(|name| {
            let path = String::from_utf8(fixture(name, "path")).unwrap();
            (format!("cases/{name}/{}", path.trim()), sides(name))
        })
        .collect();
    let mut mismatched = Vec::new();
    for op in [Op::Merge, Op::Rebase, Op::CherryPick] {
        for style in [None, Some("diff3"), Some("zdiff3")] {
            let repo = stopped(&files, op, |repo| {
                if let Some(style) = style {
                    repo.git(&["config", "merge.conflictStyle", style]);
                }
            })
            .await;
            let (writer, _) = repo.clean_writer();
            let run = writer.auto_resolve(None).await.unwrap();
            let mut compared = 0;
            for (name, (path, sides)) in names.iter().zip(&files) {
                let Some(file) = run.files.iter().find(|f| &f.path == path) else {
                    continue;
                };
                if file.outcome == left(LeftReason::ChangedAfterConflict) {
                    mismatched.push(format!("{op:?} {style:?} {name}"));
                    continue;
                }
                // Compared: resolved, or left by a rule that runs after the comparison.
                let before_comparison = matches!(
                    file.outcome,
                    AutoOutcome::NotTried { .. }
                        | AutoOutcome::Left {
                            reason: LeftReason::NoGrammar
                                | LeftReason::Generated
                                | LeftReason::TooLarge
                                | LeftReason::Converted
                                | LeftReason::NotTextMerge
                        }
                );
                if !before_comparison {
                    compared += 1;
                }
                if matches!(file.outcome, AutoOutcome::Resolved { .. }) {
                    // Rebase swaps the sides: Git's ours is the branch rebased onto.
                    let [b, o, t] = sides;
                    let (o, t) = match op {
                        Op::Rebase => (t, o),
                        _ => (o, t),
                    };
                    let verdict = resolve(b, o, t, path);
                    assert!(
                        matches!(verdict, memegit_core::resolve::Verdict::Resolved { .. }),
                        "{op:?} {style:?} {name}: {verdict:?}"
                    );
                }
            }
            println!(
                "MATCH {op:?} {style:?}: {} conflicted, {compared} compared with Git's merge, \
                 all matching",
                run.files.len()
            );
        }
    }
    assert!(mismatched.is_empty(), "{mismatched:#?}");
}

//! Undo of the index and content steps: stage, unstage, staging lines, mark resolved,
//! take ours / theirs and discard, on real repositories made with `git`.
//!
//! Every "undo_of" test: `let before = repo.state();` do the step; undo the newest step;
//! the state is `before` again and the step is `Undone`. Every refusal test: the plan's
//! refusal is the exact sentence, `undo_run` fails with it, and nothing changed.

use std::path::Path;

use crate::common::{RepoState, TestRepo, newest, symlink, undo_newest, write_executable};
use perseus_core::Repo;
use perseus_core::read::diff::{self, DiffBody, FileDiff, LineKind, WorktreeSide};
use perseus_core::steps::{CannotUndo, Cover, CoverRequest, UndoState, UndoTarget, Wait};
use perseus_core::write::patch::LineSelection;
use perseus_core::write::{ConflictSide, RepoWriter};

const STAGING_CHANGED: &str = "The staging area changed after this step.";
const DATA_GONE: &str = "Cannot be undone: the data is gone (Git removed it).";
const NO_RECORD: &str = "GitPerseus could not keep what undo needs, so nothing was changed.";

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|p| p.to_string()).collect()
}

/// The state of step `number`.
fn state_of(writer: &RepoWriter, number: u32) -> UndoState {
    writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == number)
        .expect("the step is kept")
        .undo
}

/// Undoes the newest step and checks the repository is `before` again and the step is
/// `Undone`.
async fn undo_and_compare(repo: &TestRepo, writer: &RepoWriter, before: &RepoState) {
    let step = newest(writer).number;
    undo_newest(writer).await.expect("undo");
    assert_eq!(&repo.state(), before);
    assert_eq!(state_of(writer, step), UndoState::Undone);
}

/// The plan refuses with `sentence`, the run fails with it, and nothing changed.
async fn refuses(repo: &TestRepo, writer: &RepoWriter, sentence: &str) {
    let moved = repo.state();
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal.as_deref(), Some(sentence));
    let err = undo_newest(writer).await.unwrap_err();
    assert_eq!(err.message, sentence);
    assert_eq!(repo.state(), moved);
}

fn unstaged(repo: &TestRepo, path: &str) -> FileDiff {
    diff::worktree_file(&repo.repo(), path, WorktreeSide::Unstaged).unwrap()
}

fn staged(repo: &TestRepo, path: &str) -> FileDiff {
    diff::worktree_file(&repo.repo(), path, WorktreeSide::Staged).unwrap()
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

/// `main` with `a.txt` at "base", `other` and `main` each changed it: merging conflicts.
fn diverged() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.txt", b"other\n");
    repo.commit("other change");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"main\n");
    repo.commit("main change");
    repo
}

fn chmod(path: &Path, mode: &str) {
    let ok = std::process::Command::new("chmod")
        .arg(mode)
        .arg(path)
        .status()
        .unwrap()
        .success();
    assert!(ok);
}

/// The copies in every writer's folder under `<git_dir>/perseus/undo/`.
fn undo_dir(git_dir: &Path) -> Vec<String> {
    let list = |dir: &Path| -> Vec<std::fs::DirEntry> {
        std::fs::read_dir(dir)
            .map(|entries| entries.map(|e| e.unwrap()).collect())
            .unwrap_or_default()
    };
    let mut names: Vec<String> = list(&git_dir.join("perseus/undo"))
        .into_iter()
        .filter(|e| e.file_type().unwrap().is_dir())
        .flat_map(|folder| list(&folder.path()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn undo_of_stage_unstage_and_lines_puts_the_staging_area_back() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\ntwo\nthree\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    repo.write("a.txt", b"ONE\ntwo\nTHREE\n");
    repo.write("new.txt", b"new\n");
    let (writer, _) = repo.writer();

    // Stage.
    let before = repo.state();
    writer.stage(&paths(&["a.txt", "new.txt"])).await.unwrap();
    assert_ne!(repo.state(), before);
    undo_and_compare(&repo, &writer, &before).await;

    // Unstage.
    repo.git(&["add", "a.txt"]);
    let before = repo.state();
    writer.unstage(&paths(&["a.txt"])).await.unwrap();
    assert_ne!(repo.state(), before);
    undo_and_compare(&repo, &writer, &before).await;

    // Unstage lines.
    let before = repo.state();
    let s = staged(&repo, "a.txt");
    writer
        .unstage_lines("a.txt", &s.stamp, &[pick(&s, 0, &["ONE"])])
        .await
        .unwrap();
    assert_ne!(repo.state(), before);
    undo_and_compare(&repo, &writer, &before).await;

    // Stage lines.
    repo.git(&["reset", "-q", "--", "a.txt"]);
    let before = repo.state();
    let d = unstaged(&repo, "a.txt");
    writer
        .stage_lines("a.txt", &d.stamp, &[pick(&d, 0, &["THREE"])])
        .await
        .unwrap();
    assert_ne!(repo.state(), before);
    undo_and_compare(&repo, &writer, &before).await;

    // Mark resolved, during a merge started in the terminal.
    let repo = diverged();
    assert!(!repo.try_git(&["merge", "other"]));
    repo.write("a.txt", b"resolved\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.conflict_mark_resolved("a.txt").await.unwrap();
    assert_ne!(repo.state(), before);
    undo_and_compare(&repo, &writer, &before).await;
    assert_eq!(repo.git(&["ls-files", "-u"]).lines().count(), 3);
}

#[tokio::test]
async fn stage_undo_ignores_an_index_refresh_by_git_status() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.stage(&paths(&["a.txt"])).await.unwrap();

    // The file's time changes, and `git status` writes the index again with it.
    let index = repo.path().join(".git/index");
    let written = std::fs::read(&index).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let ok = std::process::Command::new("touch")
        .arg(repo.path().join("a.txt"))
        .status()
        .unwrap()
        .success();
    assert!(ok);
    repo.git(&["status", "--porcelain"]);
    assert_ne!(
        std::fs::read(&index).unwrap(),
        written,
        "git status refreshed the index"
    );

    undo_and_compare(&repo, &writer, &before).await;
}

/// An undo that changed nothing (refused by its checks, or its first action failed
/// before it changed anything) files no step: the timeline is as it was.
#[tokio::test]
async fn an_undo_that_changed_nothing_files_no_step() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("other.txt", b"other\n");
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    let steps = writer.steps();

    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, b"").unwrap();
    let failed = undo_newest(&writer).await;
    std::fs::remove_file(&lock).unwrap();
    assert!(failed.is_err());
    assert_eq!(writer.steps(), steps);

    repo.git(&["add", "other.txt"]);
    assert_eq!(
        undo_newest(&writer).await.unwrap_err().message,
        STAGING_CHANGED
    );
    assert_eq!(writer.steps(), steps);
}

#[tokio::test]
async fn stage_undo_refuses_when_the_staging_area_changed() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("other.txt", b"other\n");
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    repo.git(&["add", "other.txt"]);
    refuses(&repo, &writer, STAGING_CHANGED).await;
}

#[tokio::test]
async fn stage_undo_refuses_when_a_blob_of_the_saved_staging_area_is_gone() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    let (writer, _) = repo.writer();
    repo.write("a.txt", b"first staged content\n");
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    let first = repo.git(&["rev-parse", ":a.txt"]);
    repo.write("a.txt", b"second staged content\n");
    writer.stage(&paths(&["a.txt"])).await.unwrap();

    // Git removed the first content (as a prune would).
    let loose = repo
        .path()
        .join(".git/objects")
        .join(&first[..2])
        .join(&first[2..]);
    std::fs::remove_file(&loose).unwrap();
    let moved = repo.state();
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.step, Some(2));
    assert_eq!(plan.refusal.as_deref(), Some(DATA_GONE));
    assert_eq!(repo.state(), moved);
    // The step says so from now on, and Cmd+Z passes over it.
    assert_eq!(
        state_of(&writer, 2),
        UndoState::Cannot(CannotUndo::DataGone)
    );
}

#[tokio::test]
async fn undo_of_take_puts_back_the_conflict_and_the_file() {
    for side in [ConflictSide::Ours, ConflictSide::Theirs] {
        let repo = diverged();
        assert!(!repo.try_git(&["merge", "other"]));
        let conflicted = repo.read("a.txt");
        assert!(String::from_utf8_lossy(&conflicted).contains("<<<<<<<"));
        let (writer, _) = repo.writer();
        let before = repo.state();
        writer.conflict_take("a.txt", side).await.unwrap();
        assert_eq!(repo.git(&["ls-files", "-u"]), "");
        undo_and_compare(&repo, &writer, &before).await;
        assert_eq!(repo.git(&["ls-files", "-u"]).lines().count(), 3);
        assert_eq!(repo.read("a.txt"), conflicted);
    }
}

#[tokio::test]
async fn discard_undo_round_trips_every_kind_of_path() {
    let repo = TestRepo::new();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write(".gitignore", b"*.log\n");
    repo.write("tracked.txt", b"tracked\n");
    repo.write("del.txt", b"to be deleted\n");
    repo.write("crlf.txt", b"one\r\ntwo\r\n");
    repo.write("dir with space/\u{e9}t\u{e9}.txt", b"accent\n");
    write_executable(&repo.path().join("exec.sh"), "#!/bin/sh\necho hi\n");
    symlink("tracked.txt", &repo.path().join("link"));
    repo.commit("base");

    repo.write("tracked.txt", b"tracked, edited\n");
    std::fs::remove_file(repo.path().join("del.txt")).unwrap();
    repo.write("crlf.txt", b"three\r\nfour\n");
    repo.write("dir with space/\u{e9}t\u{e9}.txt", b"accent, edited\n");
    chmod(&repo.path().join("exec.sh"), "-x");
    std::fs::remove_file(repo.path().join("link")).unwrap();
    symlink("elsewhere", &repo.path().join("link"));
    repo.write("build.log", b"ignored output\n");
    repo.write("new.txt", b"untracked\n");
    repo.write("fresh/a.txt", b"fresh a\n");
    repo.write("fresh/sub/b.txt", b"fresh b\n");

    let (writer, _) = repo.writer();
    let before = repo.state();
    writer
        .discard(&paths(&[
            "tracked.txt",
            "del.txt",
            "crlf.txt",
            "dir with space/\u{e9}t\u{e9}.txt",
            "exec.sh",
            "link",
            "build.log",
            "new.txt",
            "fresh/",
        ]))
        .await
        .unwrap();
    assert_ne!(repo.state(), before);
    assert!(!repo.path().join("fresh").exists());
    undo_and_compare(&repo, &writer, &before).await;
}

#[tokio::test]
async fn l4_discard_undo_gives_back_lf_bytes_under_autocrlf() {
    let repo = TestRepo::new();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write("lf.txt", b"committed\n");
    repo.write("mixed.txt", b"committed\n");
    repo.commit("base");
    repo.write("lf.txt", b"only\nline\nfeeds\n");
    repo.write("mixed.txt", b"crlf\r\nlf\nend\r\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer
        .discard(&paths(&["lf.txt", "mixed.txt"]))
        .await
        .unwrap();
    assert_ne!(repo.read("lf.txt"), b"only\nline\nfeeds\n");
    undo_and_compare(&repo, &writer, &before).await;
    assert_eq!(repo.read("lf.txt"), b"only\nline\nfeeds\n");
    assert_eq!(repo.read("mixed.txt"), b"crlf\r\nlf\nend\r\n");
}

#[tokio::test]
async fn l4_discard_undo_gives_back_what_a_clean_filter_strips() {
    let repo = TestRepo::new();
    repo.git(&["config", "filter.strip.clean", "sed '/^OUTPUT/d'"]);
    repo.write(".gitattributes", b"*.nb filter=strip\n");
    repo.write("book.nb", b"code\n");
    repo.commit("base");
    repo.write("book.nb", b"code\nOUTPUT 42\nmore code\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.discard(&paths(&["book.nb"])).await.unwrap();
    assert_eq!(repo.read("book.nb"), b"code\n");
    undo_and_compare(&repo, &writer, &before).await;
    assert_eq!(repo.read("book.nb"), b"code\nOUTPUT 42\nmore code\n");
}

#[tokio::test]
async fn l4_discard_undo_gives_back_a_symbolic_link() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.write("b.txt", b"b\n");
    symlink("a.txt", &repo.path().join("link"));
    repo.commit("base");
    std::fs::remove_file(repo.path().join("link")).unwrap();
    symlink("b.txt", &repo.path().join("link"));
    symlink("a.txt", &repo.path().join("new-link"));
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.discard(&paths(&["link", "new-link"])).await.unwrap();
    undo_and_compare(&repo, &writer, &before).await;
    for (link, target) in [("link", "b.txt"), ("new-link", "a.txt")] {
        let at = repo.path().join(link);
        assert!(at.symlink_metadata().unwrap().file_type().is_symlink());
        assert_eq!(std::fs::read_link(&at).unwrap(), Path::new(target));
    }
}

#[tokio::test]
async fn l6_discard_undo_of_a_star_file_touches_only_that_file() {
    let repo = TestRepo::new();
    repo.write("a", b"a\n");
    repo.write("ab", b"ab\n");
    repo.write("a*", b"star\n");
    repo.commit("base");
    repo.write("a*", b"star, edited\n");
    repo.write("ab", b"ab, edited and kept\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.discard(&paths(&["a*"])).await.unwrap();
    assert_eq!(repo.read("a*"), b"star\n");
    assert_eq!(repo.read("ab"), b"ab, edited and kept\n");
    undo_and_compare(&repo, &writer, &before).await;
    assert_eq!(repo.read("a*"), b"star, edited\n");
    assert_eq!(repo.read("ab"), b"ab, edited and kept\n");
    assert_eq!(repo.read("a"), b"a\n");
}

#[tokio::test]
async fn l7_discard_undo_of_a_folder_keeps_tracked_files_and_removes_only_what_it_created() {
    let repo = TestRepo::new();
    repo.write("dir/keep", b"keep\n");
    repo.write("gone/deep/file.txt", b"deleted later\n");
    repo.commit("base");
    repo.write("dir/keep", b"keep, edited\n");
    repo.write("dir/new.txt", b"untracked in dir\n");
    std::fs::remove_dir_all(repo.path().join("gone")).unwrap();
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer
        .discard(&paths(&["dir/", "gone/deep/file.txt"]))
        .await
        .unwrap();
    // Git's clean kept the tracked file; the restore brought the deleted one back.
    assert_eq!(repo.read("dir/keep"), b"keep, edited\n");
    assert!(!repo.path().join("dir/new.txt").exists());
    assert_eq!(repo.read("gone/deep/file.txt"), b"deleted later\n");
    undo_and_compare(&repo, &writer, &before).await;
    assert_eq!(repo.read("dir/keep"), b"keep, edited\n");
    assert!(
        !repo.path().join("gone").exists(),
        "the folders the discard created are removed too"
    );
}

/// An untracked folder holding ignored files: Git's clean keeps the ignored ones, so the
/// undo names, checks and writes back only the file the discard removed, and an ignored
/// file that changes afterwards (Finder rewrites `.DS_Store`) is no reason to refuse.
#[tokio::test(flavor = "current_thread")]
async fn discard_undo_of_a_folder_touches_only_what_the_discard_removed() {
    let repo = TestRepo::new();
    repo.write(".gitignore", b".DS_Store\nbuild/\n");
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("assets/logo.svg", b"<svg/>\n");
    repo.write("assets/.DS_Store", b"finder one\n");
    repo.write("assets/build/out.bin", b"built\n");
    let (writer, oplog) = repo.writer();
    writer.discard(&paths(&["assets/"])).await.unwrap();
    assert!(!repo.path().join("assets/logo.svg").exists());
    assert_eq!(repo.read("assets/.DS_Store"), b"finder one\n");
    assert_eq!(repo.read("assets/build/out.bin"), b"built\n");

    repo.write("assets/.DS_Store", b"finder two\n");
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None);
    assert_eq!(plan.lines[0].text, "Puts back the content of 1 file:");
    assert_eq!(plan.lines[0].paths, ["assets/logo.svg"]);
    assert_eq!(
        plan.commands[0],
        "GitPerseus writes the saved content of 1 file back"
    );

    // The inode is Unix's; Windows' file index is not in stable Rust.
    #[cfg(unix)]
    let out_bin = std::fs::metadata(repo.path().join("assets/build/out.bin")).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.read("assets/logo.svg"), b"<svg/>\n");
    assert_eq!(repo.read("assets/.DS_Store"), b"finder two\n");
    // An ignored file the discard left is not written again.
    #[cfg(unix)]
    {
        let again = std::fs::metadata(repo.path().join("assets/build/out.bin")).unwrap();
        use std::os::unix::fs::MetadataExt;
        assert_eq!(again.ino(), out_bin.ino());
    }
    let notes = oplog
        .list()
        .into_iter()
        .find(|e| e.command == "GitPerseus notes the saved data this undo uses")
        .expect("the notes line");
    assert!(!notes.output.contains(".DS_Store"), "{}", notes.output);
}

/// Every file under `rel` on disk (a folder Git names as a whole), never entering `.git`.
fn files_on_disk(root: &Path, rel: &str, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(root.join(rel)).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{rel}/{name}");
        if entry.file_type().unwrap().is_dir() {
            files_on_disk(root, &path, out);
        } else {
            out.push(path);
        }
    }
}

/// A folder's copy set leaves ignored files out, so it must still hold every file Git's
/// clean would remove: a file wrongly judged ignored would be deleted with no copy. Pinned
/// against `git clean -n -d` itself, over each source of ignore rules.
#[tokio::test(flavor = "current_thread")]
async fn a_folder_copy_set_holds_everything_git_clean_removes() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.write("pkg/tracked.txt", b"tracked\n");
    repo.commit("base");
    let excludes_file = repo.path().parent().unwrap().join("excludes");
    std::fs::write(&excludes_file, b"*.tmp\n").unwrap();
    repo.git(&[
        "config",
        "core.excludesFile",
        excludes_file.to_str().unwrap(),
    ]);
    std::fs::write(repo.path().join(".git/info/exclude"), b"*.o\n").unwrap();
    // A nested .gitignore with a negation and directory-only patterns.
    repo.write(
        "pkg/.gitignore",
        b"*.log\n!keep.log\nbuild/\nnode_modules/\n",
    );
    repo.write("pkg/src/main.rs", b"fn main() {}\n");
    repo.write("pkg/src/scratch.tmp", b"excludesFile\n");
    repo.write("pkg/logs/a.log", b"ignored\n");
    repo.write("pkg/logs/keep.log", b"kept by the negation\n");
    repo.write("pkg/build/out.bin", b"directory-only pattern\n");
    repo.write("pkg/node_modules/x/index.js", b"directory-only pattern\n");
    repo.write(
        "pkg/sub/x.o",
        b"info/exclude, alone in an untracked folder\n",
    );
    repo.write("pkg/docs/deep/d.md", b"a wholly untracked folder\n");
    repo.write("pkg/tracked.txt", b"tracked, changed\n");

    let mut removed = Vec::new();
    for line in repo.git(&["clean", "-n", "-d", "--", "pkg/"]).lines() {
        let path = line.strip_prefix("Would remove ").unwrap();
        match path.strip_suffix('/') {
            Some(folder) => files_on_disk(repo.path(), folder, &mut removed),
            None => removed.push(path.to_owned()),
        }
    }
    assert!(
        removed.contains(&"pkg/docs/deep/d.md".to_string()),
        "{removed:?}"
    );
    assert!(
        removed.contains(&"pkg/logs/keep.log".to_string()),
        "{removed:?}"
    );

    let set =
        perseus_core::steps::files::discard_copy_set_of(&repo.repo(), &paths(&["pkg/"])).unwrap();
    for path in &removed {
        assert!(set.contains(path), "{path} is not in the copy set {set:?}");
    }
    for ignored in [
        "pkg/src/scratch.tmp",
        "pkg/logs/a.log",
        "pkg/build/out.bin",
        "pkg/node_modules/x/index.js",
        "pkg/sub/x.o",
    ] {
        assert!(!set.contains(&ignored.to_string()), "{ignored} in {set:?}");
    }
}

/// An ignored `node_modules/` inside a discarded folder is neither copied nor counted
/// against the limit: the discard of the few files Git removes stays undoable.
#[tokio::test(flavor = "current_thread")]
async fn an_ignored_folder_inside_a_discarded_folder_does_not_count_against_the_limit() {
    let repo = TestRepo::new();
    repo.write(".gitignore", b"node_modules/\n");
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("web/index.ts", b"export {};\n");
    repo.write("web/node_modules/big/lib.js", &vec![b'x'; 64 * 1024]);
    let (writer, _) = repo.writer();
    writer.set_copy_limit(1024);
    let request = CoverRequest::Discard {
        paths: paths(&["web/"]),
    };
    assert_eq!(
        writer.undo_cover(request).await.unwrap(),
        Cover {
            undoable: true,
            reason: None
        }
    );
    writer.discard(&paths(&["web/"])).await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.read("web/index.ts"), b"export {};\n");
}

#[tokio::test]
async fn discard_undo_of_paths_named_like_options_and_pathspec_magic() {
    let repo = TestRepo::new();
    let names = ["-x", ":(top)a", "a\nb"];
    repo.write("a", b"plain a\n");
    for name in names {
        repo.write(name, format!("{name:?} committed\n").as_bytes());
    }
    repo.commit("base");
    repo.write("a", b"plain a, edited and kept\n");
    for name in names {
        repo.write(name, format!("{name:?} edited\n").as_bytes());
    }
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer.discard(&paths(&names)).await.unwrap();
    assert_eq!(repo.read("a"), b"plain a, edited and kept\n");
    undo_and_compare(&repo, &writer, &before).await;
}

#[tokio::test]
async fn discard_undo_refuses_when_a_file_changed_after() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("b.txt", b"b, edited\n");
    let (writer, _) = repo.writer();
    writer.discard(&paths(&["a.txt", "b.txt"])).await.unwrap();
    repo.write("a.txt", b"written after the discard\n");
    refuses(
        &repo,
        &writer,
        "These files changed after this step: a.txt.",
    )
    .await;
}

#[tokio::test]
async fn undo_never_writes_through_a_folder_that_became_a_link() {
    let repo = TestRepo::new();
    repo.write("dir/a.txt", b"one\n");
    repo.commit("base");
    repo.write("dir/a.txt", b"two\n");
    let (writer, _) = repo.writer();
    writer.discard(&paths(&["dir/a.txt"])).await.unwrap();

    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("a.txt"), b"outside\n").unwrap();
    std::fs::remove_dir_all(repo.path().join("dir")).unwrap();
    symlink(outside.path().to_str().unwrap(), &repo.path().join("dir"));

    refuses(
        &repo,
        &writer,
        "Files Git does not track are where the undo would write: dir. Move them away first.",
    )
    .await;
    let names: Vec<_> = std::fs::read_dir(outside.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["a.txt"]);
    assert_eq!(
        std::fs::read(outside.path().join("a.txt")).unwrap(),
        b"outside\n"
    );
}

#[tokio::test]
async fn a_symlink_to_a_large_file_counts_as_its_link_text_and_modes_come_back() {
    let repo = TestRepo::new();
    write_executable(&repo.path().join("tool.sh"), "#!/bin/sh\n");
    repo.write("big.bin", &[7u8; 4096]);
    repo.commit("base");
    chmod(&repo.path().join("tool.sh"), "-x");
    symlink("big.bin", &repo.path().join("big.link"));
    let (writer, _) = repo.writer();
    writer.set_copy_limit(1024);

    let before = repo.state();
    writer
        .discard(&paths(&["big.link", "tool.sh"]))
        .await
        .unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    undo_and_compare(&repo, &writer, &before).await;
    assert!(!crate::common::is_executable(&repo.path().join("tool.sh")));
    assert!(
        repo.path()
            .join("big.link")
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );

    repo.write("two.bin", &[1u8; 2048]);
    writer.discard(&paths(&["two.bin"])).await.unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::TooLarge { megabytes: 1 })
    );
}

#[tokio::test]
async fn a_discard_over_the_copy_limit_proceeds_and_cannot_be_undone() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("two.bin", &[1u8; 2048]);
    let (writer, _) = repo.writer();
    writer.set_copy_limit(1024);
    let request = CoverRequest::Discard {
        paths: paths(&["two.bin"]),
    };
    assert_eq!(
        writer.undo_cover(request).await.unwrap(),
        Cover {
            undoable: false,
            reason: Some(CannotUndo::TooLarge { megabytes: 1 }),
        }
    );
    writer.discard(&paths(&["two.bin"])).await.unwrap();
    assert!(!repo.path().join("two.bin").exists());
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::TooLarge { megabytes: 1 })
    );
}

#[tokio::test]
async fn a_discard_that_outgrew_its_promise_is_refused_and_changes_nothing() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("two.bin", &[1u8; 2048]);
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["two.bin"]),
    };
    assert_eq!(
        writer.undo_cover(request.clone()).await.unwrap(),
        Cover {
            undoable: true,
            reason: None,
        }
    );
    writer.set_copy_limit(1024);
    let before = repo.state();
    let err = writer.discard(&paths(&["two.bin"])).await.unwrap_err();
    assert!(err.message.starts_with(NO_RECORD), "{err:?}");
    assert_eq!(repo.state(), before);

    assert_eq!(
        writer.undo_cover(request).await.unwrap(),
        Cover {
            undoable: false,
            reason: Some(CannotUndo::TooLarge { megabytes: 1 }),
        }
    );
    writer.discard(&paths(&["two.bin"])).await.unwrap();
    assert!(!repo.path().join("two.bin").exists());
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::TooLarge { megabytes: 1 })
    );
}

/// A write queued while the confirmation was open runs first; the promise the
/// confirmation was given still holds for the discard it was given for.
#[tokio::test]
async fn a_promise_outlives_a_write_that_ran_while_its_confirmation_was_open() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("two.bin", &[1u8; 2048]);
    repo.write("a.txt", b"changed\n");
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["two.bin"]),
    };
    assert!(writer.undo_cover(request).await.unwrap().undoable);
    // The queued write, then the copy no longer fits.
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    writer.set_copy_limit(1024);
    let before = repo.state();
    let err = writer.discard(&paths(&["two.bin"])).await.unwrap_err();
    assert!(err.message.starts_with(NO_RECORD), "{err:?}");
    assert_eq!(repo.state(), before);
}

/// A promise is checked against the state the discard would be filed with: an
/// operation that stopped after the confirmation (a queued merge) makes the discard not
/// undoable, so it is refused.
#[tokio::test]
async fn a_promised_discard_is_refused_when_an_operation_started_after_the_confirmation() {
    let repo = diverged();
    repo.write("c.txt", b"untracked\n");
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["c.txt"]),
    };
    assert!(writer.undo_cover(request).await.unwrap().undoable);
    writer
        .merge("other", perseus_core::write::FastForward::Never)
        .await
        .unwrap();
    let before = repo.state();
    let err = writer.discard(&paths(&["c.txt"])).await.unwrap_err();
    assert_eq!(
        err.message,
        format!("{NO_RECORD} A merge is in progress."),
        "{err:?}"
    );
    assert_eq!(repo.state(), before);
}

/// A promise is used once: the next discard of the same file, with no confirmation
/// asked again, is not held to it.
#[tokio::test]
async fn a_promise_holds_for_one_write_only() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("one.bin", &[1u8; 16]);
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["one.bin"]),
    };
    assert!(writer.undo_cover(request).await.unwrap().undoable);
    writer.discard(&paths(&["one.bin"])).await.unwrap();
    repo.write("one.bin", &[1u8; 2048]);
    writer.set_copy_limit(1024);
    writer.discard(&paths(&["one.bin"])).await.unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::TooLarge { megabytes: 1 })
    );
}

/// A file that cannot be read: the confirmation is told beforehand that the discard
/// cannot be undone, and the discard then goes ahead, filed as not undoable.
#[tokio::test(flavor = "current_thread")]
async fn a_file_that_cannot_be_read_is_not_promised_and_its_discard_goes_ahead() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("secret.bin", b"cannot be read\n");
    chmod(&repo.path().join("secret.bin"), "000");
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["secret.bin"]),
    };
    let cover = writer.undo_cover(request).await.unwrap();
    let discarded = writer.discard(&paths(&["secret.bin"])).await;
    if repo.path().join("secret.bin").exists() {
        chmod(&repo.path().join("secret.bin"), "644");
    }
    assert_eq!(
        cover,
        Cover {
            undoable: false,
            reason: Some(CannotUndo::NoCopy),
        }
    );
    discarded.unwrap();
    assert!(!repo.path().join("secret.bin").exists());
    assert_eq!(newest(&writer).undo, UndoState::Cannot(CannotUndo::NoCopy));
}

/// A file that became unreadable after its confirmation promised undo: the discard is
/// refused, and the refusal names the file.
#[tokio::test(flavor = "current_thread")]
async fn a_promised_discard_of_a_file_that_became_unreadable_is_refused_and_names_it() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("secret.bin", b"cannot be read\n");
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["secret.bin"]),
    };
    assert!(writer.undo_cover(request).await.unwrap().undoable);
    chmod(&repo.path().join("secret.bin"), "000");
    let before = repo.git(&["status", "--porcelain"]);
    let err = writer.discard(&paths(&["secret.bin"])).await.unwrap_err();
    let after = repo.git(&["status", "--porcelain"]);
    chmod(&repo.path().join("secret.bin"), "644");
    assert!(err.message.starts_with(NO_RECORD), "{err:?}");
    assert!(err.message.contains("secret.bin"), "{err:?}");
    assert_eq!(after, before);
    assert!(repo.path().join("secret.bin").exists());
}

#[tokio::test]
async fn the_default_file_limit_is_5000() {
    assert_eq!(perseus_core::steps::MAX_COPY_FILES, 5_000);
}

#[tokio::test]
async fn a_discard_of_more_files_than_the_limit_proceeds_and_cannot_be_undone() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    for i in 0..4 {
        repo.write(&format!("out/f{i}.txt"), b"small\n");
    }
    let (writer, _) = repo.writer();
    writer.set_copy_file_limit(3);
    let request = CoverRequest::Discard {
        paths: paths(&["out/"]),
    };
    assert_eq!(
        writer.undo_cover(request).await.unwrap(),
        Cover {
            undoable: false,
            reason: Some(CannotUndo::TooManyFiles { files: 4 }),
        }
    );
    writer.discard(&paths(&["out/"])).await.unwrap();
    assert!(!repo.path().join("out").exists());
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::TooManyFiles { files: 4 })
    );
}

#[tokio::test]
async fn a_discard_that_outgrew_its_promise_in_files_is_refused_and_changes_nothing() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    for i in 0..4 {
        repo.write(&format!("out/f{i}.txt"), b"small\n");
    }
    let (writer, _) = repo.writer();
    let request = CoverRequest::Discard {
        paths: paths(&["out/"]),
    };
    assert!(writer.undo_cover(request).await.unwrap().undoable);
    writer.set_copy_file_limit(3);
    let before = repo.state();
    let err = writer.discard(&paths(&["out/"])).await.unwrap_err();
    assert!(err.message.starts_with(NO_RECORD), "{err:?}");
    assert!(
        err.message
            .ends_with("What undo needs is 4 files, more than the 3 it keeps a copy of."),
        "{err:?}"
    );
    assert_eq!(repo.state(), before);
}

#[tokio::test]
async fn hard_reset_copy_set_holds_untracked_ignored_and_folder_files() {
    let repo = TestRepo::new();
    repo.write(".gitignore", b"*.log\n");
    repo.write("base.txt", b"base\n");
    repo.write("m.txt", b"m\n");
    repo.write("u.txt", b"tracked in the target\n");
    repo.write("build.log", b"tracked in the target\n");
    repo.write("d", b"a file in the target\n");
    repo.write("p/q", b"under p in the target\n");
    repo.git(&["add", "-f", "build.log"]);
    let target = repo.commit("target");
    repo.git(&["rm", "-q", "--cached", "u.txt", "build.log", "d", "p/q"]);
    repo.git(&["commit", "-q", "-m", "untrack"]);
    for gone in ["u.txt", "build.log", "d"] {
        std::fs::remove_file(repo.path().join(gone)).unwrap();
    }
    std::fs::remove_dir_all(repo.path().join("p")).unwrap();

    repo.write("u.txt", b"untracked\n");
    repo.write("build.log", b"ignored\n");
    repo.write("d/x.txt", b"in an untracked folder\n");
    repo.write("p", b"an untracked file\n");
    repo.write("m.txt", b"m, modified\n");
    repo.write("s.txt", b"staged new\n");
    repo.git(&["add", "s.txt"]);

    let id = gix::ObjectId::from_hex(target.as_bytes()).unwrap();
    let set = perseus_core::steps::files::hard_reset_copy_set(&repo.repo(), id).unwrap();
    assert_eq!(
        set,
        paths(&["build.log", "d/x.txt", "m.txt", "p", "s.txt", "u.txt"])
    );

    let bytes: u64 = set
        .iter()
        .map(|p| std::fs::metadata(repo.path().join(p)).unwrap().len())
        .sum();
    let (writer, _) = repo.writer();
    let request = CoverRequest::ResetHard { oid: target };
    writer.set_copy_limit(bytes);
    assert_eq!(
        writer.undo_cover(request.clone()).await.unwrap(),
        Cover {
            undoable: true,
            reason: None,
        }
    );
    writer.set_copy_limit(bytes - 1);
    assert_eq!(
        writer.undo_cover(request).await.unwrap(),
        Cover {
            undoable: false,
            reason: Some(CannotUndo::TooLarge { megabytes: 1 }),
        }
    );
}

#[tokio::test]
async fn stage_undo_in_a_linked_worktree_uses_its_own_index_and_folder() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    let wt = repo.path().parent().unwrap().join("wt");
    repo.git(&["worktree", "add", "-q", wt.to_str().unwrap()]);
    let main_index = std::fs::read(repo.path().join(".git/index")).unwrap();

    std::fs::write(wt.join("a.txt"), b"two\n").unwrap();
    let (runner, _) = repo.runner();
    let writer = RepoWriter::new(Repo::open_isolated(&wt).unwrap(), runner, 2);
    let ls = |dir: &Path| {
        let out = crate::common::git_output(dir, &["ls-files", "-s"]);
        String::from_utf8(out.stdout).unwrap()
    };
    let wt_before = ls(&wt);
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    assert_ne!(ls(&wt), wt_before);
    let wt_git_dir = repo.path().join(".git/worktrees/wt");
    assert_eq!(undo_dir(&wt_git_dir), ["1-after.index", "1-before.index"]);
    assert!(undo_dir(&repo.path().join(".git")).is_empty());

    undo_newest(&writer).await.unwrap();
    assert_eq!(ls(&wt), wt_before);
    assert_eq!(
        std::fs::read(repo.path().join(".git/index")).unwrap(),
        main_index
    );
}

#[tokio::test]
async fn l8_discard_undo_whose_index_put_fails_is_partly_undone_then_finished() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("new.txt", b"new\n");
    let ids: Vec<String> = ["a.txt", "new.txt"]
        .iter()
        .map(|p| repo.git(&["hash-object", "--no-filters", p]))
        .collect();
    let (writer, oplog) = repo.writer();
    let before = repo.state();
    writer.discard(&paths(&["a.txt", "new.txt"])).await.unwrap();
    let discard = newest(&writer).number;

    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&writer).await.unwrap_err();
    assert!(
        err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    assert_eq!(state_of(&writer, discard), UndoState::PartlyUndone);
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number, finish: true, .. } if number == discard
    ));

    let log = oplog.list();
    let notes = log
        .iter()
        .position(|e| e.command == "GitPerseus notes the saved data this undo uses")
        .expect("the notes line");
    let first_action = log
        .iter()
        .position(|e| e.command == "GitPerseus writes the saved content of 2 files back")
        .expect("the content line");
    assert!(notes < first_action);
    let copy = writer.undo_folder().join(format!("{discard}-before.index"));
    let output = &log[notes].output;
    assert!(
        output.contains(&format!("index copy: {}", copy.display())),
        "{output}"
    );
    for id in &ids {
        assert!(output.contains(id.as_str()), "{output}");
    }

    std::fs::remove_file(&lock).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_eq!(state_of(&writer, discard), UndoState::Undone);
}

/// A discard of `a.txt` (changed) and `new.txt` (untracked) whose undo wrote the content
/// back and then stopped at the staging area (`index.lock` held). Returns the step's
/// number and the files and index before the discard.
async fn discard_stopped_half_way(
    repo: &TestRepo,
    writer: &RepoWriter,
) -> (u32, crate::common::RepoState) {
    let before = repo.state();
    writer.discard(&paths(&["a.txt", "new.txt"])).await.unwrap();
    let discard = newest(writer).number;
    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(writer).await.unwrap_err();
    std::fs::remove_file(&lock).unwrap();
    assert!(
        err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    assert_eq!(state_of(writer, discard), UndoState::PartlyUndone);
    (discard, before)
}

fn is_finish_of(target: &UndoTarget, step: u32) -> bool {
    matches!(target, UndoTarget::Step { number, finish: true, .. } if *number == step)
}

#[tokio::test(flavor = "current_thread")]
async fn a_partly_undone_step_can_still_be_finished_after_a_push() {
    let remote = TestRepo::new_bare();
    let repo = TestRepo::clone_from(&remote);
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("new.txt", b"new\n");
    let (writer, _) = repo.writer();
    let (discard, before) = discard_stopped_half_way(&repo, &writer).await;

    writer
        .push(
            None,
            None,
            None,
            None,
            |_| {},
            &perseus_core::write::CancelToken::new(),
        )
        .await
        .unwrap();
    let target = writer.steps().target;
    assert!(is_finish_of(&target, discard), "{target:?}");
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None);
    assert_eq!(plan.title, Some("Finish undo: Discard 2 files".into()));

    undo_newest(&writer).await.unwrap();
    let after = repo.state();
    assert_eq!(after.files, before.files);
    assert_eq!(after.index, before.index);
    assert_eq!(state_of(&writer, discard), UndoState::Undone);
}

/// Stop half-way, stage a changed file, then push: the stage beneath the push cannot
/// be reached, and the finish's refusal says how to get out (unstage by hand).
#[tokio::test(flavor = "current_thread")]
async fn a_finish_refused_by_a_stage_beneath_a_push_says_to_unstage_it() {
    let remote = TestRepo::new_bare();
    let repo = TestRepo::clone_from(&remote);
    repo.write("a.txt", b"one\n");
    repo.write("c.txt", b"c\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("new.txt", b"new\n");
    let (writer, _) = repo.writer();
    let (discard, _) = discard_stopped_half_way(&repo, &writer).await;
    repo.write("c.txt", b"c, changed\n");
    writer.stage(&paths(&["c.txt"])).await.unwrap();
    writer
        .push(
            None,
            None,
            None,
            None,
            |_| {},
            &perseus_core::write::CancelToken::new(),
        )
        .await
        .unwrap();
    assert!(is_finish_of(&writer.steps().target, discard));
    refuses(
        &repo,
        &writer,
        "The staging area changed after the undo stopped half-way. Put it back as it was \
         then (unstage what you staged since), and press ⌘Z again.",
    )
    .await;
}

/// What the rows of `stage` and `discard` say they wait for.
fn rows_of(writer: &RepoWriter, stage: u32, discard: u32) -> (Option<Wait>, Option<Wait>) {
    let list = writer.steps();
    let wait = |n: u32| {
        list.steps
            .iter()
            .find(|s| s.number == n)
            .unwrap()
            .waiting
            .clone()
    };
    (wait(stage), wait(discard))
}

/// Work done after an undo stopped half-way is undone first, newest first; then the
/// finish is offered, and its guards, captured before that work, pass again.
#[tokio::test(flavor = "current_thread")]
async fn a_step_made_after_a_half_way_stop_is_undone_first_and_then_the_finish() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("new.txt", b"new\n");
    let (writer, _) = repo.writer();
    let (discard, before) = discard_stopped_half_way(&repo, &writer).await;

    // A stage of a file with changes: the staging area differs from the stop's.
    repo.write("b.txt", b"b changed\n");
    writer.stage(&paths(&["b.txt"])).await.unwrap();
    let stage = newest(&writer).number;
    let target = writer.steps().target;
    assert!(
        matches!(target, UndoTarget::Step { number, finish: false, .. } if number == stage),
        "{target:?}"
    );
    // The stage is the target; the partly undone step below it waits for it.
    assert_eq!(
        rows_of(&writer, stage, discard),
        (None, Some(Wait::StepAbove))
    );
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);

    undo_newest(&writer).await.unwrap();
    let target = writer.steps().target;
    assert!(is_finish_of(&target, discard), "{target:?}");
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None);
    assert_eq!(plan.title, Some("Finish undo: Discard 2 files".into()));

    undo_newest(&writer).await.unwrap();
    let after = repo.state();
    assert_eq!(after.index, before.index);
    assert_eq!(repo.read("a.txt"), b"two\n");
    assert_eq!(repo.read("new.txt"), b"new\n");
    assert_eq!(repo.read("b.txt"), b"b changed\n");
    assert_eq!(state_of(&writer, discard), UndoState::Undone);
}

/// Half-way stop, a push, then a stage of a changed file: the stage above the push is
/// undone first; then the push does not hide the finish below it.
#[tokio::test(flavor = "current_thread")]
async fn after_a_half_way_stop_and_a_push_a_newer_stage_is_undone_first_and_then_the_finish() {
    let remote = TestRepo::new_bare();
    let repo = TestRepo::clone_from(&remote);
    repo.write("a.txt", b"one\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    repo.write("new.txt", b"new\n");
    let (writer, _) = repo.writer();
    let (discard, before) = discard_stopped_half_way(&repo, &writer).await;
    writer
        .push(
            None,
            None,
            None,
            None,
            |_| {},
            &perseus_core::write::CancelToken::new(),
        )
        .await
        .unwrap();

    repo.write("b.txt", b"b changed\n");
    writer.stage(&paths(&["b.txt"])).await.unwrap();
    let stage = newest(&writer).number;
    let target = writer.steps().target;
    assert!(
        matches!(target, UndoTarget::Step { number, finish: false, .. } if number == stage),
        "{target:?}"
    );
    // Below the push, the partly undone step waits for the push, not for "the step above".
    assert_eq!(rows_of(&writer, stage, discard), (None, Some(Wait::Push)));

    undo_newest(&writer).await.unwrap();
    let target = writer.steps().target;
    assert!(is_finish_of(&target, discard), "{target:?}");
    assert_eq!(rows_of(&writer, stage, discard).1, None);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state().index, before.index);
    assert_eq!(repo.read("a.txt"), b"two\n");
    assert_eq!(repo.read("new.txt"), b"new\n");
    assert_eq!(state_of(&writer, discard), UndoState::Undone);
}

/// The content write-back fails after it wrote the first of two files: the step is partly
/// undone, the message names the file, and once the folder is writable again the finish
/// puts everything back.
#[tokio::test(flavor = "current_thread")]
async fn a_content_write_back_that_fails_part_way_leaves_the_step_partly_undone() {
    let repo = TestRepo::new();
    repo.write("one/a.txt", b"a\n");
    repo.write("two/b.txt", b"b\n");
    repo.commit("base");
    repo.write("one/a.txt", b"a, my work\n");
    repo.write("two/b.txt", b"b, my work\n");
    let (writer, _) = repo.writer();
    let before = repo.state();
    writer
        .discard(&paths(&["one/a.txt", "two/b.txt"]))
        .await
        .unwrap();
    let discard = newest(&writer).number;

    let two = repo.path().join("two");
    chmod(&two, "a-w");
    let err = undo_newest(&writer).await.unwrap_err();
    chmod(&two, "u+w");
    assert!(
        err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    assert!(err.message.contains("two/b.txt"), "{err:?}");
    assert_eq!(repo.read("one/a.txt"), b"a, my work\n");
    assert_eq!(repo.read("two/b.txt"), b"b\n");
    assert_eq!(state_of(&writer, discard), UndoState::PartlyUndone);
    let target = writer.steps().target;
    assert!(is_finish_of(&target, discard), "{target:?}");
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_eq!(state_of(&writer, discard), UndoState::Undone);
}

/// The first action fails before it changes anything (`index.lock` held): nothing was
/// done, so the step can still be undone from the start.
#[tokio::test(flavor = "current_thread")]
async fn a_first_action_that_changed_nothing_leaves_the_step_undoable() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    let stage = newest(&writer).number;
    let lock = repo.path().join(".git/index.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&writer).await.unwrap_err();
    std::fs::remove_file(&lock).unwrap();
    assert!(
        !err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    assert_eq!(state_of(&writer, stage), UndoState::CanBeUndone);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
}

#[tokio::test]
async fn copies_are_deleted_when_their_step_falls_off() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"0\n");
    repo.commit("base");
    let (writer, _) = repo.writer();
    let git_dir = repo.path().join(".git");
    for n in 1..=31 {
        repo.write("a.txt", format!("{n}\n").as_bytes());
        writer.stage(&paths(&["a.txt"])).await.unwrap();
        let copies = undo_dir(&git_dir).len();
        assert!(copies <= 60, "{copies} copies after {n} steps");
        assert_eq!(copies, (2 * n).min(60) as usize);
    }
    let names = undo_dir(&git_dir);
    assert!(!names.contains(&"1-before.index".to_string()));
    assert!(names.contains(&"31-after.index".to_string()));
}

#[tokio::test]
async fn stash_apply_over_uncommitted_changes_cannot_be_undone() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.write("b.txt", b"b\n");
    repo.commit("base");
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "-q"]);
    let stash = repo.git(&["rev-parse", "stash@{0}"]);
    repo.write("b.txt", b"b, uncommitted\n");
    let (writer, _) = repo.writer();
    writer.stash_apply(0, &stash).await.unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::UncommittedChanges)
    );
}

/// A stash apply refused before Git ran (the list moved: no entry at that place)
/// changed nothing: it is filed with nothing to undo, though one of the stash's paths was
/// present before and others absent.
#[tokio::test]
async fn a_refused_stash_apply_that_changed_nothing_has_nothing_to_undo() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"stashed\n");
    repo.write("n.txt", b"new and tracked\n");
    repo.git(&["add", "n.txt"]);
    repo.write("u.txt", b"untracked, stashed\n");
    repo.git(&["stash", "-q", "-u"]);
    let stash = repo.git(&["rev-parse", "stash@{0}"]);
    let (writer, _) = repo.writer();
    let before = repo.state();
    assert!(writer.stash_apply(1, &stash).await.is_err());
    assert_eq!(repo.state(), before);
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::NothingToUndo)
    );
}

#[tokio::test]
async fn discard_undo_refuses_when_a_parent_folder_became_a_file() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("base");
    repo.write("dir/new.txt", b"untracked\n");
    let (writer, _) = repo.writer();
    writer.discard(&paths(&["dir/new.txt"])).await.unwrap();
    std::fs::remove_dir_all(repo.path().join("dir")).unwrap();
    repo.write("dir", b"a file where the folder was\n");
    refuses(
        &repo,
        &writer,
        "Files Git does not track are where the undo would write: dir. Move them away first.",
    )
    .await;
    assert_eq!(repo.read("dir"), b"a file where the folder was\n");
}

#[tokio::test]
async fn the_copy_set_in_a_repository_with_a_filter_driver_runs_no_git() {
    let repo = TestRepo::new();
    repo.write(".gitattributes", b"*.dat filter=x\n");
    repo.write("f.dat", b"data\n");
    repo.write("g.dat", b"untouched\n");
    let head = repo.commit("base");
    // A driver whose program does not exist: any Git that runs it fails.
    repo.git(&["config", "filter.x.clean", "no-such-filter-program-perseus"]);
    repo.git(&[
        "config",
        "filter.x.smudge",
        "no-such-filter-program-perseus",
    ]);
    repo.git(&["config", "filter.x.required", "true"]);
    let ok = std::process::Command::new("touch")
        .args(["-t", "200001010000"])
        .arg(repo.path().join("f.dat"))
        .status()
        .unwrap()
        .success();
    assert!(ok);

    let id = gix::ObjectId::from_hex(head.as_bytes()).unwrap();
    let set = perseus_core::steps::files::hard_reset_copy_set(&repo.repo(), id).unwrap();
    assert!(set.contains(&"f.dat".to_string()), "{set:?}");
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .undo_cover(CoverRequest::ResetHard { oid: head })
            .await
            .unwrap(),
        Cover {
            undoable: true,
            reason: None,
        }
    );
}

#[tokio::test]
async fn the_filter_driver_copy_set_holds_a_file_rewritten_with_its_time_and_size_kept() {
    let repo = TestRepo::new();
    repo.write(".gitattributes", b"*.dat filter=x\n");
    repo.write("f.dat", b"data\n");
    // An old time, so the index does not hold the file as racily clean.
    let ok = std::process::Command::new("touch")
        .args(["-t", "200001010000"])
        .arg(repo.path().join("f.dat"))
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let head = repo.commit("base");
    repo.git(&["config", "filter.x.clean", "no-such-filter-program-perseus"]);
    repo.git(&[
        "config",
        "filter.x.smudge",
        "no-such-filter-program-perseus",
    ]);
    repo.git(&["config", "filter.x.required", "true"]);

    // Rewritten later, as `cp -p` or `rsync -a` would: other bytes, the same length, and
    // the old modification time put back.
    let file = repo.path().join("f.dat");
    let mtime = std::fs::metadata(&file).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    std::fs::write(&file, b"DATA\n").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), mtime);

    let id = gix::ObjectId::from_hex(head.as_bytes()).unwrap();
    let set = perseus_core::steps::files::hard_reset_copy_set(&repo.repo(), id).unwrap();
    assert!(set.contains(&"f.dat".to_string()), "{set:?}");
}

/// Waits until the current second has just begun, so what follows shares it.
fn early_in_a_second() {
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        if now.subsec_millis() < 50 {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[tokio::test]
async fn undo_of_stage_keeps_a_change_made_in_the_second_git_wrote_the_index() {
    let repo = TestRepo::new();
    early_in_a_second();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    // The same size, in the second Git wrote the index: Git must read it to see it.
    repo.write("a.txt", b"ONE\n");
    repo.write("new.txt", b"new\n");
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["new.txt"])).await.unwrap();
    // The undo puts the index back in a later second.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    undo_newest(&writer).await.expect("undo");
    let status = repo.git(&["status", "--porcelain"]);
    assert!(status.contains(" M a.txt"), "{status:?}");
}

#[tokio::test]
async fn an_undo_gives_the_index_back_its_time() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    let index = repo.path().join(".git/index");
    let written = std::fs::metadata(&index).unwrap().modified().unwrap();
    let (writer, _) = repo.writer();
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    assert_ne!(
        std::fs::metadata(&index).unwrap().modified().unwrap(),
        written
    );
    undo_newest(&writer).await.expect("undo");
    assert_eq!(
        std::fs::metadata(&index).unwrap().modified().unwrap(),
        written
    );
}

#[tokio::test]
async fn the_apps_own_status_sees_the_index_an_undo_put_back() {
    use perseus_core::read::status::status_with_gix;
    let repo = TestRepo::new();
    repo.write("a.txt", b"one\n");
    repo.commit("base");
    repo.write("a.txt", b"two\n");
    let (writer, _) = repo.writer();
    let app = writer.repo();
    let listed = |list: &[perseus_core::read::commits::FileChange]| {
        list.iter().any(|change| change.path == "a.txt")
    };

    let status = status_with_gix(app).unwrap();
    assert!(listed(&status.unstaged) && !listed(&status.staged));
    writer.stage(&paths(&["a.txt"])).await.unwrap();
    // Any index snapshot held now is the staged index, newer than the one the undo
    // puts back.
    let status = status_with_gix(app).unwrap();
    assert!(listed(&status.staged) && !listed(&status.unstaged));
    undo_newest(&writer).await.expect("undo");
    let status = status_with_gix(app).unwrap();
    assert!(
        listed(&status.unstaged) && !listed(&status.staged),
        "{status:?}"
    );
}

/// A discard while an operation is stopped, which the confirmation already said
/// cannot be undone, keeps no copy of the files or the staging area.
#[tokio::test]
async fn a_discard_during_a_stopped_operation_keeps_no_copy() {
    let repo = diverged();
    let (writer, _) = repo.writer();
    let outcome = writer
        .merge("other", perseus_core::write::FastForward::Never)
        .await
        .unwrap();
    assert_eq!(outcome, perseus_core::write::OpOutcome::Conflicts);
    let request = CoverRequest::Discard {
        paths: paths(&["c.txt"]),
    };
    repo.write("c.txt", b"untracked\n");
    let cover = writer.undo_cover(request).await.unwrap();
    assert!(!cover.undoable);
    let git_dir = repo.path().join(".git");
    let copies = perseus_core::steps::files::content_copies(&git_dir);
    writer.discard(&paths(&["c.txt"])).await.unwrap();
    assert!(!repo.path().join("c.txt").exists());
    assert_eq!(
        perseus_core::steps::files::content_copies(&git_dir),
        copies,
        "nothing copied"
    );
    assert!(matches!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::MadeDuringOperation(_))
    ));
}

/// A confirmed hard reset reads the changes once in its turn: the record's read is
/// the one the check for a folder where a tracked file was uses.
#[tokio::test]
async fn a_hard_reset_reads_the_changes_once_in_its_turn() {
    let repo = diverged();
    repo.write("a.txt", b"changed\n");
    let (writer, _) = repo.writer();
    let target = repo.git(&["rev-parse", "HEAD~1"]);
    let before = perseus_core::steps::files::changes_reads(&repo.path().join(".git"));
    writer
        .reset(&target, perseus_core::write::ResetMode::Hard)
        .await
        .unwrap();
    let reads = perseus_core::steps::files::changes_reads(&repo.path().join(".git")) - before;
    assert_eq!(reads, 1, "one read of the changes in the turn");
    assert!(matches!(newest(&writer).undo, UndoState::CanBeUndone));
}

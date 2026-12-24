//! Opening a conflicted file in the person's merge tool (`git mergetool`), with a fake
//! tool: a small script each test writes and names in the repository's own configuration.
//! No test opens a real application.
//!
//! Its own test binary: the core reads `merge.tool` in-process, so this process's
//! `GIT_CONFIG_GLOBAL` and `GIT_CONFIG_NOSYSTEM` point away from the person's own settings
//! before any test reads them (see [`isolate`]); no other test may share that.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Once};
use std::time::Duration;

use common::{TestRepo, newest, status, undo_newest, write_executable};
use memegit_core::ErrorKind;
use memegit_core::read::merge_tool;
use memegit_core::steps::{CannotUndo, UndoState};
use memegit_core::write::background_fetch::BackgroundFetch;
use memegit_core::write::preview::{PreviewKey, matches};
use memegit_core::write::{CancelToken, MergeToolOutcome, cancellable};

static ISOLATE: Once = Once::new();

/// Points this process's Git configuration (read in-process by the core) at an empty
/// global file and no system file. Every test calls it first.
fn isolate() {
    ISOLATE.call_once(|| {
        let dir = std::env::temp_dir().join(format!("memegit-merge-tool-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let global = dir.join("gitconfig");
        std::fs::write(&global, "").unwrap();
        // SAFETY: set once, before this binary's tests read the environment (each calls
        // `isolate` first and waits here until it is done).
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", &global);
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
            std::env::set_var("XDG_CONFIG_HOME", &dir);
        }
    });
}

/// A repository stopped in a merge with `a.txt` and `b.txt` conflicted (and `gone.txt`
/// deleted on the incoming side), its merge tool `fake` running `script` on the file.
fn conflicted(script: &str) -> (TestRepo, PathBuf) {
    isolate();
    let repo = TestRepo::new();
    for f in ["a.txt", "b.txt", "gone.txt"] {
        repo.write(f, b"base\n");
    }
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for f in ["a.txt", "b.txt"] {
        repo.write(f, b"theirs\n");
    }
    repo.git(&["rm", "-q", "gone.txt"]);
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    for f in ["a.txt", "b.txt", "gone.txt"] {
        repo.write(f, b"ours\n");
    }
    repo.commit("ours");
    assert!(!repo.try_git(&["merge", "other"]));
    let tool = repo.path().parent().unwrap().join("fake-tool.sh");
    write_executable(&tool, script);
    repo.git(&["config", "merge.tool", "fake"]);
    repo.git(&[
        "config",
        "mergetool.fake.cmd",
        &format!("'{}' \"$MERGED\"", tool.display()),
    ]);
    repo.git(&["config", "mergetool.fake.trustExitCode", "true"]);
    let marks = repo.path().parent().unwrap().to_path_buf();
    (repo, marks)
}

/// The names in the repository's top folder, sorted, without `.git`.
fn top_names(repo: &TestRepo) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(repo.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n != ".git")
        .collect();
    names.sort();
    names
}

const FILES: [&str; 3] = ["a.txt", "b.txt", "gone.txt"];

fn conflicted_now(repo: &TestRepo) -> Vec<String> {
    status(&repo.repo()).unwrap().conflicted
}

/// Waits (at most 20 s) until `file` exists, and returns its trimmed text.
async fn wait_for(file: &Path) -> String {
    for _ in 0..400 {
        if let Ok(text) = std::fs::read_to_string(file)
            && text.ends_with('\n')
        {
            return text.trim().to_string();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{} never appeared", file.display());
}

fn alive(pid: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-0", pid])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[test]
fn the_tool_name_is_read_only_in_its_strict_shape() {
    isolate();
    let repo = TestRepo::new();
    assert_eq!(merge_tool(&repo.repo()), None);
    for good in ["opendiff", "my-tool_2.x", "p4merge", "A9"] {
        repo.git(&["config", "merge.tool", good]);
        assert_eq!(merge_tool(&repo.repo()).as_deref(), Some(good), "{good}");
    }
    for bad in ["-x", "--gui", "a b", "tool;rm", "tool/x", "é", "x\ty", ""] {
        repo.git(&["config", "merge.tool", bad]);
        assert_eq!(merge_tool(&repo.repo()), None, "{bad:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_tool_that_resolves_is_resolved_by_git_with_no_backup_and_can_be_undone() {
    let (repo, _) = conflicted(
        "#!/bin/sh\necho TOOL-SAID-THIS\necho TOOL-SAID-THIS >&2\nprintf 'resolved\\n' > \"$1\"\n",
    );
    let (writer, oplog) = repo.writer();
    let outcome = writer.conflict_merge_tool("a.txt").await.unwrap();
    assert_eq!(outcome, MergeToolOutcome::Resolved);
    assert_eq!(conflicted_now(&repo), ["b.txt", "gone.txt"]);
    assert_eq!(repo.index_content("a.txt"), b"resolved\n");
    // No backup (`a.txt.orig`) and no temporary file is left.
    assert_eq!(top_names(&repo), FILES);

    // The command as logged, and nothing the tool printed.
    let entries = oplog.list();
    let run = entries
        .iter()
        .find(|e| e.command.contains(" mergetool "))
        .expect("the mergetool command is logged");
    assert!(
        matches(PreviewKey::MergeToolNoBackup.template(), &run.command),
        "{}",
        run.command
    );
    assert!(entries.iter().all(|e| !e.output.contains("TOOL-SAID-THIS")));

    let step = newest(&writer);
    assert_eq!(step.title, "Merge tool: a.txt");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert!(step.main_entry.is_some());
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.lines[0].text,
        "Puts back a.txt as it was, with its conflict."
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
    assert!(
        String::from_utf8(repo.read("a.txt"))
            .unwrap()
            .contains("<<<<<<<")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_backup_is_kept_when_the_settings_ask_for_one() {
    let (repo, _) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    repo.git(&["config", "mergetool.keepBackup", "true"]);
    let (writer, oplog) = repo.writer();
    let outcome = writer.conflict_merge_tool("a.txt").await.unwrap();
    assert_eq!(outcome, MergeToolOutcome::Resolved);
    assert_eq!(
        top_names(&repo),
        ["a.txt", "a.txt.orig", "b.txt", "gone.txt"]
    );
    let run = oplog
        .list()
        .into_iter()
        .find(|e| e.command.contains(" mergetool "))
        .unwrap();
    assert!(
        matches(PreviewKey::MergeTool.template(), &run.command),
        "{}",
        run.command
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_tool_that_leaves_the_file_leaves_it_conflicted() {
    let (repo, _) = conflicted("#!/bin/sh\nprintf 'half done\\n' > \"$1\"\nexit 1\n");
    let before = repo.read("a.txt");
    let (writer, _) = repo.writer();
    let outcome = writer.conflict_merge_tool("a.txt").await.unwrap();
    assert_eq!(outcome, MergeToolOutcome::Left);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
    // Git puts the file back as it was when the tool fails.
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(top_names(&repo), FILES);
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::NothingToUndo)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_tool_that_cannot_start_is_told_in_the_apps_words() {
    let (repo, _) = conflicted("#!/bin/sh\nexit 0\n");
    repo.git(&[
        "config",
        "mergetool.fake.cmd",
        "/nonexistent/memegit-tool \"$MERGED\"",
    ]);
    let (writer, oplog) = repo.writer();
    let e = writer.conflict_merge_tool("a.txt").await.unwrap_err();
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert_eq!(
        e.message,
        "fake could not be started. Check merge.tool and mergetool.fake.cmd in your Git \
         settings, and that the program is on the PATH a terminal has."
    );
    assert_eq!(e.detail, None);
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.output.contains("nonexistent"))
    );
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
    assert_eq!(top_names(&repo), FILES);

    // A tool name Git does not know and the settings do not define.
    repo.git(&["config", "merge.tool", "nosuchtool"]);
    let e = writer.conflict_merge_tool("a.txt").await.unwrap_err();
    assert!(
        e.message.starts_with("nosuchtool could not be started."),
        "{}",
        e.message
    );
}

#[tokio::test(flavor = "current_thread")]
async fn nothing_runs_for_a_path_or_setting_the_core_does_not_accept() {
    let (repo, _) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    repo.write("c.txt", b"clean\n");
    let (writer, oplog) = repo.writer();
    for (path, says) in [
        ("c.txt", "\"c.txt\" has no conflict to resolve."),
        ("*.txt", "\"*.txt\" has no conflict to resolve."),
        (
            "-a.txt",
            "\"-a.txt\" cannot be opened in a merge tool: it starts with \"-\".",
        ),
        (
            "a\nb.txt",
            "\"a\\nb.txt\" cannot be opened in a merge tool: it has a line break.",
        ),
        (
            "gone.txt",
            "\"gone.txt\" was deleted on one side, which a merge tool cannot show. Take the \
             side you want.",
        ),
    ] {
        let e = writer.conflict_merge_tool(path).await.unwrap_err();
        assert_eq!(e.message, says, "{path:?}");
    }
    repo.git(&["config", "merge.tool", "vimdiff"]);
    let e = writer.conflict_merge_tool("a.txt").await.unwrap_err();
    assert_eq!(
        e.message,
        "vimdiff runs in a terminal, which memegit cannot give it. Run git mergetool in the \
         terminal panel instead."
    );
    repo.git(&["config", "merge.tool", "-x"]);
    let e = writer.conflict_merge_tool("a.txt").await.unwrap_err();
    assert_eq!(
        e.message,
        "No merge tool is set in your Git settings (merge.tool), or its name is not one \
         memegit accepts."
    );
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.command.contains("mergetool"))
    );
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
}

/// The fake tool writes its process id and that of a child it started, then waits until
/// `release` exists (never, unless the test makes it).
fn waiting_tool(marks: &Path) -> String {
    format!(
        "#!/bin/sh\nsleep 600 &\nchild=$!\necho $child > '{m}/child.pid'\necho $$ > '{m}/tool.pid'\n\
         while [ ! -e '{m}/release' ]; do sleep 0.05; done\nkill $child\nprintf 'resolved\\n' > \"$1\"\n",
        m = marks.display()
    )
}

#[tokio::test(flavor = "current_thread")]
async fn stop_ends_the_tool_and_what_it_started_and_changes_nothing_more() {
    for to_temp in [false, true] {
        let (repo, marks) = conflicted("");
        write_executable(&marks.join("fake-tool.sh"), &waiting_tool(&marks));
        if to_temp {
            repo.git(&["config", "mergetool.writeToTemp", "true"]);
        }
        let before = repo.read("a.txt");
        let (writer, _) = repo.writer();
        let writer = Arc::new(writer);
        let cancel = CancelToken::new();
        let run = tokio::spawn({
            let (writer, cancel) = (writer.clone(), cancel.clone());
            async move { cancellable(cancel, writer.conflict_merge_tool("a.txt")).await }
        });
        let tool = wait_for(&marks.join("tool.pid")).await;
        let child = wait_for(&marks.join("child.pid")).await;
        assert!(alive(&tool) && alive(&child));
        cancel.cancel();
        let e = run.await.unwrap().unwrap_err();
        assert_eq!(e.kind, ErrorKind::Cancelled);
        assert!(!alive(&tool), "the tool still runs");
        assert!(!alive(&child), "what the tool started still runs");
        assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
        assert_eq!(repo.read("a.txt"), before);
        // No backup, no temporary file, in the working tree or in the git folder.
        assert_eq!(top_names(&repo), FILES, "writeToTemp {to_temp}");
        let own = repo.path().join(".git/memegit");
        if own.exists() {
            let left: Vec<_> = std::fs::read_dir(&own)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with("mergetool"))
                .collect();
            assert!(left.is_empty(), "{left:?}");
        }
        // The turn is free again.
        writer.conflict_mark_resolved("b.txt").await.unwrap();
    }
}

#[tokio::test(flavor = "current_thread")]
async fn while_the_tool_is_open_no_other_write_runs_and_a_background_fetch_gives_way() {
    let (repo, marks) = conflicted("");
    write_executable(&marks.join("fake-tool.sh"), &waiting_tool(&marks));
    repo.git(&["remote", "add", "origin", "https://example.invalid/r.git"]);
    let (writer, _) = repo.writer();
    let writer = Arc::new(writer);
    let run = tokio::spawn({
        let writer = writer.clone();
        async move { writer.conflict_merge_tool("a.txt").await }
    });
    wait_for(&marks.join("tool.pid")).await;

    let fetch = writer.background_fetch(None, &CancelToken::new()).await;
    assert!(matches!(fetch, BackgroundFetch::Busy), "{fetch:?}");
    let other = tokio::spawn({
        let writer = writer.clone();
        async move { writer.conflict_mark_resolved("b.txt").await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !other.is_finished(),
        "another write ran while the tool was open"
    );
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);

    std::fs::write(marks.join("release"), b"").unwrap();
    assert_eq!(run.await.unwrap().unwrap(), MergeToolOutcome::Resolved);
    other.await.unwrap().unwrap();
    assert_eq!(conflicted_now(&repo), ["gone.txt"]);
}

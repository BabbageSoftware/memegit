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
use memegit_core::oplog::OpLog;
use memegit_core::read::merge_tool;
use memegit_core::steps::{CannotUndo, UndoState};
use memegit_core::write::background_fetch::BackgroundFetch;
use memegit_core::write::preview::{PreviewKey, matches};
use memegit_core::write::{CancelToken, MergeToolOutcome, RepoWriter, cancellable};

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
    let outcome = writer.conflict_merge_tool("a.txt", "fake").await.unwrap();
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
    let outcome = writer.conflict_merge_tool("a.txt", "fake").await.unwrap();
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
    let outcome = writer.conflict_merge_tool("a.txt", "fake").await.unwrap();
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

/// A writer whose `git` children (and so `git mergetool` and the tool) find programs only
/// on `path`.
fn writer_with_path(repo: &TestRepo, path: &str) -> (RepoWriter, Arc<OpLog>) {
    let (runner, oplog) = repo.runner_with_env(&[("PATH", path)]);
    (RepoWriter::new(repo.repo(), runner, 1), oplog)
}

/// [`writer_with_path`] with nothing of the developer's environment: `PATH` set to
/// `path`, the test's own `HOME` and the isolation variables.
fn clean_writer_with_path(repo: &TestRepo, path: &str) -> (RepoWriter, Arc<OpLog>) {
    let mut env = repo.clean_env();
    env.insert("PATH".into(), path.into());
    let oplog = Arc::new(OpLog::new(|_| {}));
    let git = memegit_core::platform::locate_git().expect("locate git");
    let runner = memegit_core::write::GitRunner::new(
        git,
        memegit_core::write::EnvSource::fixed(env),
        oplog.clone(),
        None,
        None,
    );
    (RepoWriter::new(repo.repo(), Arc::new(runner), 1), oplog)
}

/// The commands logged with `mergetool` in them.
fn mergetool_runs(oplog: &OpLog) -> usize {
    oplog
        .list()
        .iter()
        .filter(|e| e.command.contains("mergetool"))
        .count()
}

#[tokio::test(flavor = "current_thread")]
async fn a_tool_that_cannot_start_is_told_in_the_apps_words_only_when_that_is_certain() {
    let (repo, _) = conflicted("#!/bin/sh\nexit 0\n");
    let (writer, oplog) = repo.writer();
    // The program a tool's command starts, checked by the core before anything runs: a
    // path, or a name looked up on the PATH.
    for cmd in [
        "/nonexistent/memegit-tool \"$MERGED\"",
        "'/nonexistent/memegit tool' \"$MERGED\"",
        "memegit-no-such-program --wait \"$MERGED\"",
    ] {
        repo.git(&["config", "mergetool.fake.cmd", cmd]);
        let e = writer
            .conflict_merge_tool("a.txt", "fake")
            .await
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::GitFailed, "{cmd}");
        assert_eq!(
            e.message,
            "fake could not be started: the program its command in your Git settings \
             (mergetool.fake.cmd) starts was not found.",
            "{cmd}"
        );
        assert_eq!(e.detail, None);
    }
    // A tool name Git does not know and the settings do not define.
    repo.git(&["config", "merge.tool", "nosuchtool"]);
    let e = writer
        .conflict_merge_tool("a.txt", "nosuchtool")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "nosuchtool could not be started: Git has no merge tool of that name, and \
         mergetool.nosuchtool.cmd is not set in your Git settings."
    );
    // A tool Git knows, at a path the settings give that holds no program.
    repo.git(&["config", "merge.tool", "meld"]);
    repo.git(&["config", "mergetool.meld.path", "/nonexistent/meld"]);
    let e = writer
        .conflict_merge_tool("a.txt", "meld")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "meld could not be started: the program mergetool.meld.path names in your Git \
         settings was not found."
    );
    assert_eq!(mergetool_runs(&oplog), 0, "{:?}", oplog.list());
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
    assert_eq!(top_names(&repo), FILES);

    // A tool Git knows whose program is not on the PATH: Git says so by ending before the
    // tool runs, its copies of the file still there; the core removes them.
    repo.git(&["config", "merge.tool", "xxdiff"]);
    let before = repo.read("a.txt");
    let (writer, oplog) = writer_with_path(&repo, "/usr/bin:/bin");
    let e = writer
        .conflict_merge_tool("a.txt", "xxdiff")
        .await
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert_eq!(
        e.message,
        "xxdiff could not be started: Git did not find its program. Check that it is \
         installed and on the PATH a terminal has."
    );
    assert_eq!(mergetool_runs(&oplog), 1);
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(top_names(&repo), FILES);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_variant_of_a_tool_git_knows_is_not_refused_as_unknown() {
    // Git runs `bc3` and `gvimdiff2` with its `bc` and `gvimdiff` scripts. Their programs
    // are not on this PATH, so Git itself says it did not find them; no tool runs.
    let (repo, _) = conflicted("#!/bin/sh\nexit 0\n");
    let (writer, oplog) = writer_with_path(&repo, "/usr/bin:/bin");
    for tool in ["bc3", "gvimdiff2"] {
        repo.git(&["config", "merge.tool", tool]);
        let e = writer.conflict_merge_tool("a.txt", tool).await.unwrap_err();
        assert_eq!(
            e.message,
            format!(
                "{tool} could not be started: Git did not find its program. Check that it is \
                 installed and on the PATH a terminal has."
            ),
            "{tool}"
        );
        assert_eq!(top_names(&repo), FILES, "{tool}");
    }
    assert_eq!(mergetool_runs(&oplog), 2);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn git_mergetool_ended_by_a_signal_leaves_no_copy_and_never_loses_the_file() {
    let (repo, marks) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    // `git mergetool`'s own shell is killed between its move of the file to the backup
    // and the copy back (this `cp` is its child): `git` ends with 128 + 9.
    let bin = marks.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_executable(
        &bin.join("cp"),
        "#!/bin/sh\ncase \"$2\" in *_BACKUP_*) kill -9 $PPID; exit 1;; esac\nexec /bin/cp \"$@\"\n",
    );
    let before = repo.read("a.txt");
    let (writer, _) = writer_with_path(&repo, &format!("{}:/usr/bin:/bin", bin.display()));
    let e = writer
        .conflict_merge_tool("a.txt", "fake")
        .await
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert_eq!(e.message, "git mergetool ended before fake closed.");
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(top_names(&repo), FILES);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
}

/// B185: `git mergetool` ended by SIGHUP (`git` ends with 129, 128 + 1) is a signal death
/// like any other, never "Git refused to run git mergetool".
#[tokio::test(flavor = "current_thread")]
async fn git_mergetool_ended_by_a_hangup_is_a_signal_death_not_a_refusal() {
    let (repo, marks) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    let bin = marks.join("bin-hup");
    std::fs::create_dir_all(&bin).unwrap();
    write_executable(
        &bin.join("cp"),
        "#!/bin/sh\ncase \"$2\" in *_BACKUP_*) kill -HUP $PPID; exit 1;; esac\nexec /bin/cp \"$@\"\n",
    );
    let before = repo.read("a.txt");
    let (writer, _) = clean_writer_with_path(&repo, &format!("{}:/usr/bin:/bin", bin.display()));
    let e = writer
        .conflict_merge_tool("a.txt", "fake")
        .await
        .unwrap_err();
    assert_eq!(e.message, "git mergetool ended before fake closed.");
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(top_names(&repo), FILES);
}

/// B185: with `mergetool.writeToTemp`, a tool Git knows whose program is not on the PATH
/// is "could not be started", found before the run, never "closed without resolving".
#[tokio::test(flavor = "current_thread")]
async fn with_write_to_temp_a_missing_program_is_could_not_be_started() {
    let (repo, _) = conflicted("#!/bin/sh\nexit 0\n");
    repo.git(&["config", "mergetool.writeToTemp", "true"]);
    repo.git(&["config", "merge.tool", "xxdiff"]);
    let before = repo.read("a.txt");
    let (writer, oplog) = clean_writer_with_path(&repo, "/usr/bin:/bin");
    let e = writer
        .conflict_merge_tool("a.txt", "xxdiff")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "xxdiff could not be started: Git did not find its program. Check that it is \
         installed and on the PATH a terminal has."
    );
    assert_eq!(mergetool_runs(&oplog), 0, "{:?}", oplog.list());
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn what_a_tool_prints_never_makes_it_a_start_failure() {
    // A tool whose own words read like a start failure, then fails: closed without
    // resolving, as any other failure.
    let (repo, _) = conflicted(
        "#!/bin/sh\necho 'sh: x: command not found' >&2\necho 'No such file or directory' >&2\nexit 1\n",
    );
    let (writer, _) = repo.writer();
    let outcome = writer.conflict_merge_tool("a.txt", "fake").await.unwrap();
    assert_eq!(outcome, MergeToolOutcome::Left);
}

#[tokio::test(flavor = "current_thread")]
async fn a_refusal_by_git_itself_is_told_as_a_refusal() {
    let (repo, _) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    // Git refuses every command in a repository with an extension it does not know.
    repo.git(&["config", "core.repositoryformatversion", "1"]);
    repo.git(&["config", "extensions.memegitunknown", "true"]);
    let (writer, oplog) = repo.writer();
    let e = writer
        .conflict_merge_tool("a.txt", "fake")
        .await
        .unwrap_err();
    assert_eq!(e.kind, ErrorKind::GitFailed);
    assert_eq!(
        e.message,
        "Git refused to run git mergetool in this repository. Run git mergetool in the \
         terminal panel to see why."
    );
    assert_eq!(e.detail, None);
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.output.contains("memegitunknown"))
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_tool_run_is_the_one_the_button_named() {
    let (repo, marks) = conflicted("");
    let ran = marks.join("ran");
    write_executable(
        &marks.join("fake-tool.sh"),
        &format!(
            "#!/bin/sh\ntouch '{}'\nprintf 'resolved\\n' > \"$1\"\n",
            ran.display()
        ),
    );
    let (writer, oplog) = repo.writer();
    // The settings named opendiff when the editor opened; they name fake now.
    let e = writer
        .conflict_merge_tool("a.txt", "opendiff")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "Your Git settings now name fake as the merge tool. Open the file in fake to use it."
    );
    assert!(!ran.exists());
    assert_eq!(mergetool_runs(&oplog), 0);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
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
        let e = writer.conflict_merge_tool(path, "fake").await.unwrap_err();
        assert_eq!(e.message, says, "{path:?}");
    }
    // Paths `git mergetool` would get back quoted from Git, so it would match nothing:
    // conflicted here, refused before anything runs.
    for path in [
        "q\"a.txt",
        "back\\slash.txt",
        "tab\there.txt",
        "bell\u{7}.txt",
        "del\u{7f}.txt",
    ] {
        conflict_in_index(&repo, path, [0o100644, 0o100644, 0o100644]);
        let e = writer.conflict_merge_tool(path, "fake").await.unwrap_err();
        assert_eq!(
            e.message,
            format!(
                "{path:?} cannot be opened in a merge tool: it has a double quote, a \
                 backslash or a control character, which git mergetool cannot pass on."
            ),
            "{path:?}"
        );
    }
    repo.git(&["config", "merge.tool", "vimdiff"]);
    let e = writer
        .conflict_merge_tool("a.txt", "vimdiff")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "vimdiff runs in a terminal, which memegit cannot give it. Run git mergetool in the \
         terminal panel instead."
    );
    repo.git(&["config", "merge.tool", "-x"]);
    let e = writer
        .conflict_merge_tool("a.txt", "fake")
        .await
        .unwrap_err();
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
}

/// Writes `path` into the index as conflicted, its three stages with `modes` (base, ours,
/// theirs), each holding a small blob (a commit id for a submodule's mode).
fn conflict_in_index(repo: &TestRepo, path: &str, modes: [u32; 3]) {
    let blob = repo.git_with_stdin(&["hash-object", "-w", "--stdin"], b"x\n");
    let commit = repo.git(&["rev-parse", "HEAD"]);
    let mut input = Vec::new();
    for (stage, mode) in modes.iter().enumerate() {
        let id = if *mode == 0o160000 { &commit } else { &blob };
        input.extend(format!("{mode:o} {id} {}\t", stage + 1).as_bytes());
        input.extend(path.as_bytes());
        input.push(0);
    }
    repo.git_with_stdin(&["update-index", "-z", "--index-info"], &input);
}

#[tokio::test(flavor = "current_thread")]
async fn a_symbolic_link_or_a_submodule_on_a_side_is_refused() {
    let (repo, _) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    conflict_in_index(&repo, "link", [0o100644, 0o120000, 0o100644]);
    conflict_in_index(&repo, "sub", [0o160000, 0o160000, 0o160000]);
    let (writer, oplog) = repo.writer();
    let e = writer
        .conflict_merge_tool("link", "fake")
        .await
        .unwrap_err();
    assert_eq!(
        e.message,
        "\"link\" is a symbolic link on one side, which a merge tool cannot show. Take the \
         side you want."
    );
    let e = writer.conflict_merge_tool("sub", "fake").await.unwrap_err();
    assert_eq!(
        e.message,
        "\"sub\" is a submodule, which a merge tool cannot show. Resolve it in a terminal."
    );
    assert_eq!(mergetool_runs(&oplog), 0);
}

#[tokio::test(flavor = "current_thread")]
async fn without_trust_exit_code_git_stages_what_the_tool_saved_as_when_typed() {
    // Git's default: the tool's exit code is not trusted; a file the tool saved counts as
    // resolved, whatever the tool said.
    let (repo, _) = conflicted(
        "#!/bin/sh\nprintf 'half <<<<<<< done\\n' > \"$1\"\ntouch -t 209901010000 \"$1\"\nexit 1\n",
    );
    repo.git(&["config", "--unset", "mergetool.fake.trustExitCode"]);
    let (writer, _) = repo.writer();
    let outcome = writer.conflict_merge_tool("a.txt", "fake").await.unwrap();
    assert_eq!(outcome, MergeToolOutcome::Resolved);
    assert_eq!(repo.index_content("a.txt"), b"half <<<<<<< done\n");
    assert_eq!(top_names(&repo), FILES);

    // A tool that saved nothing: Git's question gets no answer, so not resolved.
    write_executable(
        &repo.path().parent().unwrap().join("fake-tool.sh"),
        "#!/bin/sh\nexit 0\n",
    );
    let before = repo.read("b.txt");
    let e = writer.conflict_merge_tool("b.txt", "fake").await.unwrap();
    assert_eq!(e, MergeToolOutcome::Left);
    assert_eq!(repo.read("b.txt"), before);
    assert_eq!(conflicted_now(&repo), ["b.txt", "gone.txt"]);
    assert_eq!(top_names(&repo), FILES);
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
            async move { cancellable(cancel, writer.conflict_merge_tool("a.txt", "fake")).await }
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
        // No backup and no temporary file in the working tree.
        assert_eq!(top_names(&repo), FILES, "writeToTemp {to_temp}");
        // The turn is free again.
        writer.conflict_mark_resolved("b.txt").await.unwrap();
    }
}

/// Runs the merge tool on `a.txt` with `writer` in a task that `Stop` (the returned token)
/// can end.
fn run_stoppable(
    writer: &Arc<RepoWriter>,
) -> (
    CancelToken,
    tokio::task::JoinHandle<memegit_core::Result<MergeToolOutcome>>,
) {
    let cancel = CancelToken::new();
    let run = tokio::spawn({
        let (writer, cancel) = (writer.clone(), cancel.clone());
        async move { cancellable(cancel, writer.conflict_merge_tool("a.txt", "fake")).await }
    });
    (cancel, run)
}

#[tokio::test(flavor = "current_thread")]
async fn b80_a_stop_during_gits_copy_back_puts_the_whole_file_back() {
    let (repo, marks) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
    // This `cp` writes three bytes of the copy back, then waits there until it is ended.
    let bin = marks.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    write_executable(
        &bin.join("cp"),
        &format!(
            "#!/bin/sh\ncase \"$2\" in *_BACKUP_*) head -c 3 \"$2\" > \"$3\"; echo $$ > '{m}/cp.pid'; exec sleep 600;; esac\n\
             exec /bin/cp \"$@\"\n",
            m = marks.display()
        ),
    );
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let before = repo.read("a.txt");
    let (writer, _) = writer_with_path(&repo, &path);
    let writer = Arc::new(writer);
    let (cancel, run) = run_stoppable(&writer);
    wait_for(&marks.join("cp.pid")).await;
    assert_eq!(repo.read("a.txt").len(), 3);
    cancel.cancel();
    let e = run.await.unwrap().unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(top_names(&repo), FILES);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn a_stop_between_gits_move_of_the_file_and_its_copy_back_puts_the_file_back() {
    for to_temp in [false, true] {
        let (repo, marks) = conflicted("#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\n");
        if to_temp {
            repo.git(&["config", "mergetool.writeToTemp", "true"]);
        }
        // `git mergetool` moves the file to its backup copy, then copies it back with
        // `cp`; this `cp` waits there, the file absent, until it is ended.
        let bin = marks.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        write_executable(
            &bin.join("cp"),
            &format!(
                "#!/bin/sh\ncase \"$2\" in *_BACKUP_*) echo $$ > '{m}/cp.pid'; exec sleep 600;; esac\n\
                 exec /bin/cp \"$@\"\n",
                m = marks.display()
            ),
        );
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let before = repo.read("a.txt");
        let (writer, _) = writer_with_path(&repo, &path);
        let writer = Arc::new(writer);
        let (cancel, run) = run_stoppable(&writer);
        wait_for(&marks.join("cp.pid")).await;
        assert!(!repo.path().join("a.txt").exists());
        cancel.cancel();
        let e = run.await.unwrap().unwrap_err();
        assert_eq!(e.kind, ErrorKind::Cancelled);
        assert_eq!(repo.read("a.txt"), before, "writeToTemp {to_temp}");
        assert_eq!(top_names(&repo), FILES, "writeToTemp {to_temp}");
        assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_stop_that_comes_after_git_staged_the_file_says_it_is_resolved() {
    let (repo, marks) = conflicted("");
    // The tool's file is staged (as `git mergetool` does when the tool closes) before the
    // stop ends the run.
    write_executable(
        &marks.join("fake-tool.sh"),
        &format!(
            "#!/bin/sh\nprintf 'resolved\\n' > \"$1\"\ngit add -- \"$1\"\necho $$ > '{m}/tool.pid'\n\
             while [ ! -e '{m}/release' ]; do sleep 0.05; done\n",
            m = marks.display()
        ),
    );
    let (writer, _) = repo.writer();
    let writer = Arc::new(writer);
    let (cancel, run) = run_stoppable(&writer);
    wait_for(&marks.join("tool.pid")).await;
    cancel.cancel();
    assert_eq!(run.await.unwrap().unwrap(), MergeToolOutcome::Resolved);
    assert_eq!(conflicted_now(&repo), ["b.txt", "gone.txt"]);
    assert_eq!(repo.read("a.txt"), b"resolved\n");
    assert_eq!(top_names(&repo), FILES);
}

#[tokio::test(flavor = "current_thread")]
async fn a_stopped_tool_that_wrote_the_file_can_be_undone_to_its_earlier_text() {
    let (repo, marks) = conflicted("");
    write_executable(
        &marks.join("fake-tool.sh"),
        &format!(
            "#!/bin/sh\nprintf 'half done\\n' > \"$1\"\necho $$ > '{m}/tool.pid'\n\
             while [ ! -e '{m}/release' ]; do sleep 0.05; done\n",
            m = marks.display()
        ),
    );
    let before = repo.read("a.txt");
    let (writer, _) = repo.writer();
    let writer = Arc::new(writer);
    let (cancel, run) = run_stoppable(&writer);
    wait_for(&marks.join("tool.pid")).await;
    cancel.cancel();
    let e = run.await.unwrap().unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);
    assert_eq!(repo.read("a.txt"), b"half done\n");
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.read("a.txt"), before);
    assert_eq!(conflicted_now(&repo), ["a.txt", "b.txt", "gone.txt"]);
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
        async move { writer.conflict_merge_tool("a.txt", "fake").await }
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

/// B267: Git's exec path (where its own tools' scripts are) is read once per runner, not
/// once per open, and never logged. Counted by a `git` that writes down each run.
#[tokio::test(flavor = "current_thread")]
async fn the_exec_path_is_read_once_per_runner_not_per_open() {
    let (repo, marks) = conflicted("#!/bin/sh\nexit 0\n");
    // A tool Git knows (so its scripts are looked at), its program our script.
    repo.git(&["config", "merge.tool", "opendiff"]);
    let fake = marks.join("fake-tool.sh");
    repo.git(&["config", "mergetool.opendiff.path", fake.to_str().unwrap()]);
    let real = memegit_core::platform::locate_git().expect("locate git");
    let dir = tempfile::tempdir().unwrap();
    let runs = dir.path().join("git-runs");
    let wrapper = dir.path().join("git");
    write_executable(
        &wrapper,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
            runs.display(),
            real.path.display()
        ),
    );
    let env = repo.clean_env();
    let git = memegit_core::platform::GitLocation {
        path: wrapper,
        version: real.version,
    };
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = memegit_core::write::GitRunner::new(
        git,
        memegit_core::write::EnvSource::fixed(env),
        oplog.clone(),
        None,
        None,
    );
    let writer = RepoWriter::new(repo.repo(), Arc::new(runner), 1);
    for _ in 0..2 {
        let outcome = writer
            .conflict_merge_tool("a.txt", "opendiff")
            .await
            .unwrap();
        assert_eq!(outcome, MergeToolOutcome::Left);
    }
    let read = std::fs::read_to_string(&runs).unwrap();
    let exec_path_runs = read.lines().filter(|l| *l == "--exec-path").count();
    assert_eq!(exec_path_runs, 1, "{read}");
    assert!(
        oplog
            .list()
            .iter()
            .all(|e| !e.command.contains("--exec-path")),
        "{:?}",
        oplog.list()
    );
}

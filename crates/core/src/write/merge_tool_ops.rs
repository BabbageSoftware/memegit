//! Opening one conflicted file in the merge tool the person's Git settings name: the app
//! runs `git mergetool --no-prompt --tool=NAME -- PATH` and nothing else; what that tool
//! then runs is the person's own Git configuration, as when they type the command.
//!
//! - `PATH` is acted on only when it is byte for byte a path the index lists as
//!   conflicted now, and reaches Git after `--`, read literally (`GIT_LITERAL_PATHSPECS`:
//!   `git mergetool` passes it on as a pathspec). `NAME` is read from the settings by the
//!   core at that moment, in its strict shape ([`merge_tool`]); the interface sends
//!   neither a name nor a command. A path or name that starts with `-` never reaches Git.
//! - The run is a step, so it holds the repository's write turn while the tool is open: no
//!   other write of the app runs, a background fetch does not start, and the app stays
//!   usable (the turn is awaited, not blocked on). `Stop` cancels it (run it inside
//!   [`cancellable`](crate::write::cancellable)): the runner ends the process group `git`
//!   leads (`SIGTERM`, then `SIGKILL`), which holds `git mergetool`, the tool it started
//!   and whatever the tool started without leaving that group. A program the tool hands
//!   the file to through macOS (FileMerge, opened by `opendiff`; a running VS Code window
//!   asked by `code --wait`) is not the app's child: it stays open, and only its link to
//!   the run ends.
//! - Settings: `--no-prompt` replaces `mergetool.prompt`; `--tool=NAME` names the tool,
//!   so `--gui` and `merge.guitool` play no part; `mergetool.trustExitCode`,
//!   `mergetool.NAME.cmd`, `.path` and `mergetool.keepTemporaries` stay the person's.
//!   `mergetool.keepBackup` defaults to true in Git; here a backup (`PATH.orig`) is left
//!   only when the settings set it to true, else the run gets `-c
//!   mergetool.keepBackup=false`. With `mergetool.writeToTemp` the run's temporary files
//!   go into a folder of the app's own (`<git dir>/memegit/mergetool-<random>`, given as
//!   `TMPDIR`), removed after the run.
//! - Git's questions cannot be answered (standard input is empty): a tool whose exit code
//!   is not trusted and that leaves the file unchanged counts as not resolved.
//! - When the tool closes, the index is read again: the file is resolved only when Git
//!   resolved it (`git mergetool` stages the file when the tool succeeds); the app marks
//!   nothing resolved itself. A stop changes nothing more: the file stays as the tool left
//!   it, still conflicted, and the temporary files and backup copy `git mergetool` made for
//!   the run are removed.
//! - Nothing the tool or `git mergetool` prints is shown or logged: the log records the
//!   command with a note in place of its output, and a failure is told in the app's words.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::read::merge_tool::{merge_tool, tool_settings};
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::conflict_ops::conflict_stages;
use crate::write::history_ops::refused;
use crate::write::runner::Prompts;
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result, platform};

/// What the merge tool did with the file, as the index tells once it closed.
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum MergeToolOutcome {
    /// Git resolved the file: the tool succeeded and `git mergetool` staged it.
    Resolved,
    /// The file is still conflicted: the tool failed, or closed without resolving it.
    Left,
}

/// Built-in tools of `git mergetool` that run in a terminal, which the app has none of.
const TERMINAL_TOOLS: [&str; 9] = [
    "vimdiff",
    "vimdiff1",
    "vimdiff2",
    "vimdiff3",
    "nvimdiff",
    "nvimdiff1",
    "nvimdiff2",
    "nvimdiff3",
    "emerge",
];

/// What the log records in place of the run's output.
const NOT_LOGGED: &str = "[memegit: what the merge tool printed is not recorded]";

/// Words in what `git mergetool` prints when the tool cannot be started: not set up in
/// the settings, or its program not found or not runnable.
const CANNOT_START: [&str; 10] = [
    "cmd not set for tool",
    "unknown tool variant",
    "can not be used to resolve merges",
    "can only be used to resolve merges",
    "is not available as",
    "Unknown merge tool",
    "command not found",
    ": not found",
    "No such file or directory",
    "Permission denied",
];

impl RepoWriter {
    /// Opens the conflicted `path` in the merge tool `merge.tool` names, through `git
    /// mergetool`, and waits until the tool closes; see the module. Refused, with nothing
    /// run, when `path` is not conflicted now, starts with `-` or holds a line break, when
    /// a side deleted it or it is a symbolic link or submodule on a side, when no tool is
    /// set (or its name is not in the strict shape), or when the tool runs in a terminal.
    pub async fn conflict_merge_tool(&self, path: &str) -> Result<MergeToolOutcome> {
        let spec = StepSpec {
            kind: StepKind::MergeTool,
            args: StepArgs::Path(path.into()),
        };
        self.step(spec, async |turn| run(turn, path).await).await
    }
}

/// The body of [`RepoWriter::conflict_merge_tool`], within its turn.
async fn run(turn: &WriteTurn<'_>, path: &str) -> Result<MergeToolOutcome> {
    let repo = turn.repo();
    if path.starts_with('-') {
        return Err(refused(format!(
            "{path:?} cannot be opened in a merge tool: it starts with \"-\"."
        )));
    }
    // `git mergetool` splits its list of paths at line breaks.
    if path.contains('\n') {
        return Err(refused(format!(
            "{path:?} cannot be opened in a merge tool: it has a line break."
        )));
    }
    let stages = conflict_stages(repo, path)?;
    if stages.iter().flatten().any(|e| e.mode.is_submodule()) {
        return Err(refused(format!(
            "{path:?} is a submodule, which a merge tool cannot show. Resolve it in a terminal."
        )));
    }
    if stages[1].is_none() || stages[2].is_none() {
        return Err(refused(format!(
            "{path:?} was deleted on one side, which a merge tool cannot show. Take the side \
             you want."
        )));
    }
    if stages
        .iter()
        .flatten()
        .any(|e| e.mode == gix::index::entry::Mode::SYMLINK)
    {
        return Err(refused(format!(
            "{path:?} is a symbolic link on one side, which a merge tool cannot show. Take \
             the side you want."
        )));
    }
    let Some(tool) = merge_tool(repo) else {
        return Err(refused(
            "No merge tool is set in your Git settings (merge.tool), or its name is not one \
             memegit accepts.",
        ));
    };
    if TERMINAL_TOOLS.contains(&tool.as_str()) {
        return Err(refused(format!(
            "{tool} runs in a terminal, which memegit cannot give it. Run git mergetool in \
             the terminal panel instead."
        )));
    }
    let settings = tool_settings(repo);

    let mut args: Vec<String> = Vec::new();
    if !settings.keep_backup {
        args.extend(["-c".into(), "mergetool.keepBackup=false".into()]);
    }
    args.extend([
        "mergetool".into(),
        "--no-prompt".into(),
        format!("--tool={tool}"),
        "--".into(),
        path.into(),
    ]);
    let mut cmd = GitCmd::new(args);
    // Every exit code comes back, so a failure is told in the app's words.
    cmd.ok_codes = (0..=255).collect();
    cmd.prompts = Prompts::Refuse;
    cmd.log_output_as = Some(NOT_LOGGED.into());
    cmd.extra_env
        .push(("GIT_LITERAL_PATHSPECS".into(), "1".into()));
    // No index write but the staging of a resolved file: `git diff`'s opportunistic
    // refresh would make a run that left the file look like a change.
    cmd.extra_env
        .push(("GIT_OPTIONAL_LOCKS".into(), "0".into()));
    let temporaries = Temporaries::before(repo, path, settings.write_to_temp)?;
    if let Temporaries::Folder(folder) = &temporaries {
        cmd.extra_env
            .push(("TMPDIR".into(), folder.to_string_lossy().into_owned()));
    }

    let out = match turn.run(cmd).await {
        Ok(out) => out,
        Err(e) => {
            // Stopped, or ended without an exit code: `git mergetool` did not clean up.
            temporaries.remove_all();
            return Err(match e.kind {
                ErrorKind::Cancelled | ErrorKind::Io => e,
                _ => CoreError {
                    kind: ErrorKind::GitFailed,
                    message: format!("git mergetool ended before {tool} closed."),
                    detail: None,
                    log_entry: e.log_entry,
                },
            });
        }
    };
    temporaries.finish();
    if out.code != 0 && CANNOT_START.iter().any(|w| out.stderr.contains(w)) {
        return Err(CoreError {
            kind: ErrorKind::GitFailed,
            message: format!(
                "{tool} could not be started. Check merge.tool and mergetool.{tool}.cmd in \
                 your Git settings, and that the program is on the PATH a terminal has."
            ),
            detail: None,
            log_entry: Some(out.log_entry),
        });
    }
    match conflict_stages(repo, path) {
        Ok(_) => Ok(MergeToolOutcome::Left),
        // Not conflicted any more.
        Err(e) if e.kind == ErrorKind::GitFailed => Ok(MergeToolOutcome::Resolved),
        Err(e) => Err(e),
    }
}

/// What a run of `git mergetool` makes for itself, so a run ended before it cleaned up
/// leaves none of it.
enum Temporaries {
    /// `mergetool.writeToTemp`: a new folder of the app's own, the run's `TMPDIR`.
    Folder(PathBuf),
    /// Beside the file: the names in its folder before the run, and the file name's
    /// stem and extension as `git mergetool` splits it.
    Beside {
        folder: PathBuf,
        before: HashSet<OsString>,
        stem: String,
        ext: String,
    },
}

impl Temporaries {
    fn before(repo: &Repo, path: &str, write_to_temp: bool) -> Result<Temporaries> {
        let failed = |e: std::io::Error| CoreError {
            kind: ErrorKind::Io,
            message: "Could not prepare a folder for the merge tool's temporary files.".into(),
            detail: Some(e.to_string()),
            log_entry: None,
        };
        if write_to_temp {
            let parent = repo.git_dir().join("memegit");
            std::fs::create_dir_all(&parent).map_err(failed)?;
            let mut last = None;
            for _ in 0..8 {
                let mut random = [0u8; 6];
                platform::random_bytes(&mut random)?;
                let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
                let folder = parent.join(format!("mergetool-{name}"));
                match std::fs::create_dir(&folder) {
                    Ok(()) => return Ok(Temporaries::Folder(folder)),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
                    Err(e) => return Err(failed(e)),
                }
            }
            return Err(failed(
                last.unwrap_or_else(|| std::io::Error::other("no free name")),
            ));
        }
        let (dir, name) = match path.rsplit_once('/') {
            Some((dir, name)) => (repo.workdir().join(dir), name),
            None => (repo.workdir().to_path_buf(), path),
        };
        let (stem, ext) = match name.rfind('.') {
            Some(at) => (name[..at].to_string(), name[at..].to_string()),
            None => (name.to_string(), String::new()),
        };
        Ok(Temporaries::Beside {
            before: names_in(&dir),
            folder: dir,
            stem,
            ext,
        })
    }

    /// After a run that ended by itself: only the app's own folder, when empty; what
    /// `git mergetool` kept there or beside the file (`mergetool.keepTemporaries`) stays.
    fn finish(self) {
        if let Temporaries::Folder(folder) = self {
            let _ = std::fs::remove_dir(folder);
        }
    }

    /// After a run that was ended: the app's own folder with all in it, or the files
    /// beside the file that appeared during the run and are named as `git mergetool` names
    /// its copies (`<stem>_BACKUP_<pid><ext>`, `_BASE_`, `_LOCAL_`, `_REMOTE_`, …).
    fn remove_all(self) {
        match self {
            Temporaries::Folder(folder) => {
                let _ = std::fs::remove_dir_all(folder);
            }
            Temporaries::Beside {
                folder,
                before,
                stem,
                ext,
            } => {
                for name in names_in(&folder).difference(&before) {
                    let Some(text) = name.to_str() else { continue };
                    if !is_mergetool_copy(text, &stem, &ext) {
                        continue;
                    }
                    let full = folder.join(name);
                    if std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_file()) {
                        let _ = std::fs::remove_file(full);
                    }
                }
            }
        }
    }
}

/// The names in `dir`; none when it cannot be read.
fn names_in(dir: &Path) -> HashSet<OsString> {
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default()
}

/// Whether `name` is `<stem>_<KIND>_<digits><ext>`, a copy `git mergetool` makes.
fn is_mergetool_copy(name: &str, stem: &str, ext: &str) -> bool {
    let Some(middle) = name
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('_'))
        .and_then(|rest| rest.strip_suffix(ext))
    else {
        return false;
    };
    let Some((kind, digits)) = middle.rsplit_once('_') else {
        return false;
    };
    matches!(
        kind,
        "BACKUP" | "BASE" | "LOCAL" | "REMOTE" | "LOCAL_LCONFL" | "REMOTE_RCONFL"
    ) && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_copies_git_mergetool_makes_are_matched() {
        for name in [
            "a_BACKUP_123.txt",
            "a_BASE_1.txt",
            "a_LOCAL_99.txt",
            "a_REMOTE_7.txt",
            "a_LOCAL_LCONFL_7.txt",
            "a_REMOTE_RCONFL_7.txt",
        ] {
            assert!(is_mergetool_copy(name, "a", ".txt"), "{name}");
        }
        assert!(is_mergetool_copy("Makefile_BASE_12", "Makefile", ""));
        assert!(is_mergetool_copy("_BACKUP_12.bashrc", "", ".bashrc"));
        for name in [
            "a.txt",
            "a_BACKUP_.txt",
            "a_BACKUP_12x.txt",
            "a_OTHER_12.txt",
            "b_BASE_12.txt",
            "a_BASE_12.md",
            "a.txt.orig",
        ] {
            assert!(!is_mergetool_copy(name, "a", ".txt"), "{name}");
        }
    }
}

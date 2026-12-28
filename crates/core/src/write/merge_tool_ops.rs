//! Opening one conflicted file in the merge tool the person's Git settings name: the app
//! runs `git mergetool --no-prompt --tool=NAME -- PATH` and nothing else; what that tool
//! then runs is the person's own Git configuration, as when they type the command.
//!
//! - `PATH` is acted on only when it is byte for byte a path the index lists as
//!   conflicted now, and reaches Git after `--`, read literally (`GIT_LITERAL_PATHSPECS`:
//!   `git mergetool` passes it on as a pathspec). A path Git would print quoted (a double
//!   quote, a backslash, a control character) is refused: `git mergetool` finds its files
//!   in that printout, and would match none. `NAME` is read from the settings by the
//!   core at that moment, in its strict shape ([`merge_tool`]); the interface sends no
//!   command, and the name its button shows only to be compared: when the settings name
//!   another tool now, nothing runs and the run is refused in words. A path or name that
//!   starts with `-` never reaches Git.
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
//!   mergetool.keepBackup=false`. `mergetool.writeToTemp` stays the person's: Git then
//!   makes its copies in a folder of its own in the user's temporary folder (macOS's
//!   `mktemp -t` picks it, whatever `TMPDIR` says), which Git removes when the tool
//!   closes and a stop leaves (the system clears it).
//! - "Could not be started" is said only when it is certain, never from what a tool
//!   prints: before the run the core looks for the program itself, as Git would (Git
//!   knows no tool of that name and the settings define none; the program the tool's
//!   command starts, when that command begins with a plain word, or the one `.path`
//!   names, is not found), or Git ends with its copy of the file still made (Git ends
//!   there only when it does not find the tool's program; with `mergetool.writeToTemp`
//!   the copy is out of sight, and that end is "closed without resolving"). Git ending with a code of 128
//!   or more refused to run at all (a fatal error: for example a repository it does not
//!   trust), told as a refusal. Every other end is "closed without resolving".
//! - Git's questions cannot be answered (standard input is empty): a tool whose exit code
//!   is not trusted and that leaves the file unchanged counts as not resolved.
//! - When the tool closes, the index is read again: the file is resolved only when Git
//!   resolved it (`git mergetool` stages the file when the tool succeeds); the app marks
//!   nothing resolved itself. A stop changes nothing more: the file stays as the tool left
//!   it, and the copies `git mergetool` made beside it for the run are removed; the
//!   backup copy only when the file is there, else it is put back as the file (a stop
//!   between Git's move of the file to its backup and its copy back; with
//!   `mergetool.writeToTemp`, the file's text from before the run is written back). A
//!   stop that comes after Git staged the file says it is resolved, as it is. Quitting the
//!   app with the tool open does the same: the exit hook ends the tool's process group,
//!   then removes those copies ([`platform::at_exit`]). A crash leaves them.
//! - Nothing the tool or `git mergetool` prints is shown or logged: the log records the
//!   command with a note in place of its output, and a failure is told in the app's words.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::read::merge_tool::{ToolSettings, merge_tool, tool_settings};
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::conflict_ops::{conflict_stages, stages_now};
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
const NOT_LOGGED: &str = "[GitPerseus: what the merge tool printed is not recorded]";

/// Words the shell `git mergetool` runs a tool's command in knows itself (reserved words
/// and builtins of `sh` and `bash`): a command that starts with one is not looked for on
/// the PATH.
const SHELL_WORDS: [&str; 81] = [
    "!",
    "{",
    "}",
    "case",
    "do",
    "done",
    "elif",
    "else",
    "esac",
    "fi",
    "for",
    "function",
    "if",
    "in",
    "select",
    "then",
    "time",
    "until",
    "while",
    ".",
    ":",
    "alias",
    "bg",
    "bind",
    "break",
    "builtin",
    "caller",
    "cd",
    "command",
    "compgen",
    "complete",
    "continue",
    "declare",
    "dirs",
    "disown",
    "echo",
    "enable",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fc",
    "fg",
    "getopts",
    "hash",
    "help",
    "history",
    "jobs",
    "kill",
    "let",
    "local",
    "logout",
    "popd",
    "printf",
    "pushd",
    "pwd",
    "read",
    "readonly",
    "return",
    "set",
    "shift",
    "shopt",
    "source",
    "test",
    "times",
    "trap",
    "true",
    "type",
    "wait",
    "unset",
    "umask",
    "ulimit",
    "typeset",
    "unalias",
    "newgrp",
    "mapfile",
    "readarray",
    "suspend",
    "coproc",
    "compopt",
];

impl RepoWriter {
    /// Opens the conflicted `path` in the merge tool `merge.tool` names, through `git
    /// mergetool`, and waits until the tool closes; see the module. `named`: the tool the
    /// interface's button names; refused, with nothing run, when the settings name
    /// another one now. Refused too when `path` is not conflicted now, starts with `-`,
    /// holds a line break or a character Git would quote, when a side deleted it or it is
    /// a symbolic link or submodule on a side, when no tool is set (or its name is not in
    /// the strict shape), when the tool runs in a terminal, or when its program is
    /// certainly not there.
    pub async fn conflict_merge_tool(&self, path: &str, named: &str) -> Result<MergeToolOutcome> {
        let spec = StepSpec {
            kind: StepKind::MergeTool,
            args: StepArgs::Path(path.into()),
        };
        self.step(spec, async |turn| run(turn, path, named).await)
            .await
    }
}

/// The body of [`RepoWriter::conflict_merge_tool`], within its turn.
async fn run(turn: &WriteTurn<'_>, path: &str, named: &str) -> Result<MergeToolOutcome> {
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
    // It finds its files in `git diff --name-only`, which prints such a path quoted.
    if path
        .chars()
        .any(|c| c == '"' || c == '\\' || c.is_ascii_control())
    {
        return Err(refused(format!(
            "{path:?} cannot be opened in a merge tool: it has a double quote, a backslash \
             or a control character, which git mergetool cannot pass on."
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
             GitPerseus accepts.",
        ));
    };
    if tool != named {
        return Err(refused(format!(
            "Your Git settings now name {tool} as the merge tool. Open the file in {tool} to \
             use it."
        )));
    }
    if TERMINAL_TOOLS.contains(&tool.as_str()) {
        return Err(refused(format!(
            "{tool} runs in a terminal, which GitPerseus cannot give it. Run git mergetool in \
             the terminal panel instead."
        )));
    }
    // The file and its copies are found beside it on disk: only a name this system can
    // hold as a path (always on Unix; Windows refuses `a\..\x`, `CON`, `a:b`).
    if !platform::listed_path_allowed(path) {
        return Err(refused(format!(
            "{path:?} cannot be a path on this system."
        )));
    }
    let settings = tool_settings(repo, &tool);
    if let Some(why) = not_startable(turn, &tool, &settings).await? {
        return Err(refused(why));
    }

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
    let temporaries = Tidy::new(Temporaries::before(repo, path, settings.write_to_temp));

    let out = match turn.run(cmd).await {
        Ok(out) => out,
        Err(e) => {
            // Stopped, or ended without an exit code: `git mergetool` did not clean up.
            temporaries.remove_all();
            // A stop that came after Git staged the file: it is resolved.
            if e.kind == ErrorKind::Cancelled && matches!(is_conflicted(repo, path), Ok(false)) {
                return Ok(MergeToolOutcome::Resolved);
            }
            return Err(match e.kind {
                ErrorKind::Cancelled | ErrorKind::Io => e,
                _ => CoreError {
                    kind: ErrorKind::GitFailed,
                    message: format!("git mergetool ended before {tool} closed."),
                    detail: None,
                    log_entry: e.log_entry,
                    access: None,
                },
            });
        }
    };
    let failure = |message: String| CoreError {
        kind: ErrorKind::GitFailed,
        message,
        detail: None,
        log_entry: Some(out.log_entry),
        access: None,
    };
    // 128 is a fatal error of Git's (a repository it does not trust, say): Git refused.
    // Above that the `git mergetool` script ended by a signal (128 + its number; 129 is a
    // hangup, never a wrong use, since the run's arguments are the app's own), wherever it
    // was, even between its move of the file to the backup and the copy back: the same
    // clean-up as a stop.
    if out.code >= 128 {
        temporaries.remove_all();
        return Err(failure(if out.code == 128 {
            "Git refused to run git mergetool in this repository. Run git mergetool in the \
             terminal panel to see why."
                .into()
        } else {
            format!("git mergetool ended before {tool} closed.")
        }));
    }
    // Git ends with its backup copy still made only when it did not find the program
    // (`get_merge_tool_path` exits between the copy and the tool).
    if out.code != 0 && temporaries.backup_left() {
        temporaries.remove_all();
        return Err(failure(not_found_by_git(&tool)));
    }
    Ok(if is_conflicted(repo, path)? {
        MergeToolOutcome::Left
    } else {
        MergeToolOutcome::Resolved
    })
}

/// Whether the index lists `path` as conflicted now.
/// Any failure of the read is a failure, never a resolved file; so is a missing index,
/// which `git mergetool`'s staging never leaves.
fn is_conflicted(repo: &Repo, path: &str) -> Result<bool> {
    let stages = stages_now(repo, path)?;
    if !repo.gix_for_read()?.index_path().exists() {
        return Err(CoreError::new(ErrorKind::Io, "Could not read the index."));
    }
    Ok(stages.iter().any(Option::is_some))
}

/// Why `tool` certainly cannot be started, found as Git would before it runs anything:
/// Git knows no tool of that name and the settings define none, or the program the
/// tool's command starts (when it begins with a plain word) or `.path` names is not
/// there. `None` when it may start.
async fn not_startable(
    turn: &WriteTurn<'_>,
    tool: &str,
    settings: &ToolSettings,
) -> Result<Option<String>> {
    let search = turn.runner().source_var("PATH").await;
    let found = |program: &str| found(program, turn.repo().workdir(), search.as_deref());
    if let Some(cmd) = &settings.cmd {
        return Ok(first_word(cmd).filter(|w| !found(w)).map(|_| {
            format!(
                "{tool} could not be started: the program its command in your Git settings \
                 (mergetool.{tool}.cmd) starts was not found."
            )
        }));
    }
    // Git's own tools are the scripts in its `mergetools` folder. Its exec path is read
    // once per session, unlogged.
    let cache = turn.runner().exec_path_cache();
    let exec_path = match cache.get() {
        Some(path) => path.clone(),
        None => {
            let mut cmd = GitCmd::new(["--exec-path"]);
            cmd.unlogged = true;
            let out = turn.run(cmd).await?;
            let path = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
            cache.get_or_init(|| path).clone()
        }
    };
    if !known_tool(Path::new(&exec_path), tool) {
        return Ok(Some(format!(
            "{tool} could not be started: Git has no merge tool of that name, and \
             mergetool.{tool}.cmd is not set in your Git settings."
        )));
    }
    if settings.path.as_deref().is_some_and(|p| !found(p)) {
        return Ok(Some(format!(
            "{tool} could not be started: the program mergetool.{tool}.path names in your \
             Git settings was not found."
        )));
    }
    // With `mergetool.writeToTemp`, Git's copy of the file is out of sight when Git ends
    // for want of the program, so that end cannot be told after the run: Git's own check
    // is asked before it, one unlogged process, only then.
    if settings.write_to_temp && !program_found_by_git(turn, tool).await? {
        return Ok(Some(not_found_by_git(tool)));
    }
    Ok(None)
}

/// "Could not be started" when Git did not find the program of `tool`, one of its own.
fn not_found_by_git(tool: &str) -> String {
    format!(
        "{tool} could not be started: Git did not find its program. Check that it is \
         installed and on the PATH a terminal has."
    )
}

/// Whether Git's own check (`get_merge_tool_path` of `git-mergetool--lib`, which `git
/// mergetool` runs before the tool) finds the program of `tool`, with the environment a run
/// has. True unless the check says, by its exit code 1, that it is not there: any other end
/// is not certain. The tool's name (in its strict shape) is an argument, never part of the
/// script.
async fn program_found_by_git(turn: &WriteTurn<'_>, tool: &str) -> Result<bool> {
    const CHECK: &str = "alias.perseus-tool-check=!f() { . \"$(git --exec-path)/git-mergetool--lib\" \
                         && TOOL_MODE=merge && get_merge_tool_path \"$1\" >/dev/null 2>&1; }; f";
    let mut cmd = GitCmd::new(["-c", CHECK, "perseus-tool-check", tool]);
    cmd.ok_codes = (0..=255).collect();
    cmd.prompts = Prompts::Refuse;
    cmd.unlogged = true;
    Ok(turn.run(cmd).await?.code != 1)
}

/// Whether Git has a script of its own for `tool` in `exec_path`'s `mergetools` folder:
/// one of that name, or of that name less one trailing digit, as Git's `setup_tool` looks
/// (`bc3` and `bc4` run with `bc`, `gvimdiff2` with `gvimdiff`). A name Git then still
/// refuses is caught after the run.
fn known_tool(exec_path: &Path, tool: &str) -> bool {
    let scripts = exec_path.join("mergetools");
    let less_digit = tool
        .strip_suffix(|c: char| c.is_ascii_digit())
        .filter(|rest| !rest.is_empty());
    std::iter::once(tool)
        .chain(less_digit)
        .any(|name| scripts.join(name).is_file())
}

/// Whether the shell finds `program` (`type`, as `git mergetool` checks): a path (one
/// with `/`, from the working tree's top, where Git runs the tool) to an executable file,
/// a word the shell knows, or an executable file of that name in a folder of `search`.
fn found(program: &str, top: &Path, search: Option<&str>) -> bool {
    if program.contains('/') {
        return platform::is_executable(&top.join(program));
    }
    // The system's own list separator (`:` on Unix; `;` on Windows, whose folders hold `:`).
    SHELL_WORDS.contains(&program)
        || std::env::split_paths(search.unwrap_or_default()).any(|dir| {
            let dir = if dir.as_os_str().is_empty() {
                top
            } else {
                dir.as_path()
            };
            platform::program_in(dir, program).is_some()
        })
}

/// The first word of a tool's command, when the shell reads it as written: one in single
/// quotes, or plain (letters, digits and `/._+-@%,:`). `None` for anything else (a
/// variable, an assignment, other quoting), which the core does not guess at.
fn first_word(cmd: &str) -> Option<&str> {
    let s = cmd.trim_start_matches([' ', '\t', '\n']);
    let (word, after) = match s.strip_prefix('\'') {
        Some(rest) => {
            let end = rest.find('\'')?;
            (&rest[..end], &rest[end + 1..])
        }
        None => {
            let end = s.find([' ', '\t', '\n']).unwrap_or(s.len());
            let word = &s[..end];
            if !word
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/._+-@%,:".contains(&b))
            {
                return None;
            }
            (word, &s[end..])
        }
    };
    (!word.is_empty() && (after.is_empty() || after.starts_with([' ', '\t', '\n']))).then_some(word)
}

/// What a run of `git mergetool` makes beside the file, so a run ended before it cleaned
/// up leaves none of it, and never takes the file with it.
struct Temporaries {
    /// The file, in the working tree, and its text and permissions before the run.
    file: PathBuf,
    /// With `mergetool.writeToTemp` only, and only for a regular file: its text and
    /// permissions before the run, written back when the clean-up (`remove_all`, after a
    /// run Git did not clean up after, or at quit) leaves no file.
    kept: Option<(Vec<u8>, std::fs::Permissions)>,
    /// Its folder, and the names in it before the run.
    folder: PathBuf,
    /// The names in `folder` before the run: a name not among them may be a copy of the
    /// run's; nothing else that was there before is removed (the file itself is replaced
    /// by Git's backup of it when the file is missing or was cut short).
    before: HashSet<OsString>,
    /// The file name's stem and extension, as `git mergetool` splits it.
    stem: String,
    /// The extension, with its `.`; empty when the name has none.
    ext: String,
}

impl Temporaries {
    /// `write_to_temp`: Git's backup copy is not beside the file, so its text and
    /// permissions are kept, to be written back.
    fn before(repo: &Repo, path: &str, write_to_temp: bool) -> Temporaries {
        let (folder, name) = match path.rsplit_once('/') {
            Some((dir, name)) => (repo.workdir().join(dir), name),
            None => (repo.workdir().to_path_buf(), path),
        };
        let (stem, ext) = match name.rfind('.') {
            Some(at) => (name[..at].to_string(), name[at..].to_string()),
            None => (name.to_string(), String::new()),
        };
        let file = repo.workdir().join(path);
        let kept = write_to_temp
            .then(|| std::fs::symlink_metadata(&file).ok())
            .flatten()
            .filter(|m| m.is_file())
            .and_then(|m| Some((std::fs::read(&file).ok()?, m.permissions())));
        Temporaries {
            file,
            kept,
            before: names_in(&folder),
            folder,
            stem,
            ext,
        }
    }

    /// The copies `git mergetool` made beside the file during the run
    /// (`<stem>_BACKUP_<pid><ext>`, `_BASE_`, `_LOCAL_`, `_REMOTE_`, …), regular files
    /// only, each with its kind.
    fn copies(&self) -> Vec<(PathBuf, String)> {
        let mut copies = Vec::new();
        for name in names_in(&self.folder).difference(&self.before) {
            let Some(text) = name.to_str() else { continue };
            let Some(kind) = mergetool_copy_kind(text, &self.stem, &self.ext) else {
                continue;
            };
            let full = self.folder.join(name);
            if std::fs::symlink_metadata(&full).is_ok_and(|m| m.is_file()) {
                copies.push((full, kind.to_string()));
            }
        }
        copies
    }

    /// Whether Git's backup copy of the file is still beside it.
    fn backup_left(&self) -> bool {
        self.copies().iter().any(|(_, kind)| kind == "BACKUP")
    }

    /// Whether the file is certainly not there (not found; any other error is not taken
    /// for missing, so nothing is written over it).
    fn file_missing(&self) -> bool {
        std::fs::symlink_metadata(&self.file)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }

    /// After a run that was ended, or that Git ended before the tool: the copies `git
    /// mergetool` made beside the file are removed, and the file is never lost. When it is
    /// not there, or may be cut short (Git had moved it to its backup and not yet finished
    /// copying it back), the backup copy is put back as the file; with `mergetool.writeToTemp` that copy is in a
    /// folder of Git's own, and the file's text from before the run is written back.
    fn remove_all(self) {
        let copies = self.copies();
        // Git makes the BASE, LOCAL and REMOTE copies only once its copy of the backup back
        // to the file is done: with none of them yet, a file that is the start of the
        // backup was cut short.
        let copy_back_cut = !copies
            .iter()
            .any(|(_, kind)| matches!(kind.as_str(), "BASE" | "LOCAL" | "REMOTE"));
        for (copy, kind) in copies {
            let cut_short = || {
                copy_back_cut
                    && matches!(
                        (std::fs::read(&self.file), std::fs::read(&copy)),
                        (Ok(file), Ok(backup)) if file.len() < backup.len() && backup.starts_with(&file)
                    )
            };
            if kind == "BACKUP" && (self.file_missing() || cut_short()) {
                // On failure the only copy of the file stays where it is.
                let _ = std::fs::rename(&copy, &self.file);
            } else {
                let _ = std::fs::remove_file(copy);
            }
        }
        if self.file_missing()
            && let Some((text, permissions)) = &self.kept
        {
            let written = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&self.file)
                .and_then(|mut f| std::io::Write::write_all(&mut f, text));
            if written.is_ok() {
                let _ = std::fs::set_permissions(&self.file, permissions.clone());
            }
        }
    }
}

/// The [`Temporaries`] of a run, removed by the run when it ends before Git cleaned up, or
/// by the exit hook when the app quits while the tool is open (after it ended the tool's
/// process group); whichever comes first.
struct Tidy {
    /// The temporaries, shared with the exit hook; `None` once one side has removed them,
    /// so they are removed once only.
    shared: std::sync::Arc<std::sync::Mutex<Option<Temporaries>>>,
    /// The exit hook's registration, which lasts as long as the run.
    _at_exit: platform::ExitTidy,
}

impl Tidy {
    /// Holds `temporaries` and registers the exit hook that removes them if the app quits
    /// first.
    fn new(temporaries: Temporaries) -> Tidy {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(Some(temporaries)));
        let at_exit = shared.clone();
        Tidy {
            shared,
            // At exit, never waits for the run's own lock.
            _at_exit: platform::at_exit(move || {
                if let Some(temporaries) = at_exit.try_lock().ok().and_then(|mut t| t.take()) {
                    temporaries.remove_all();
                }
            }),
        }
    }

    /// The temporaries, unless the exit hook took them already.
    fn take(&self) -> Option<Temporaries> {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
    }

    /// `Temporaries::remove_all`, once, when the exit hook has not done it.
    fn remove_all(&self) {
        if let Some(temporaries) = self.take() {
            temporaries.remove_all();
        }
    }

    /// `Temporaries::backup_left`; false once they were removed.
    fn backup_left(&self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(Temporaries::backup_left)
    }
}

/// The names in `dir`; none when it cannot be read.
fn names_in(dir: &Path) -> HashSet<OsString> {
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.file_name()).collect())
        .unwrap_or_default()
}

/// The kind when `name` is `<stem>_<KIND>_<digits><ext>`, a copy `git mergetool` makes.
fn mergetool_copy_kind<'a>(name: &'a str, stem: &str, ext: &str) -> Option<&'a str> {
    let middle = name
        .strip_prefix(stem)?
        .strip_prefix('_')?
        .strip_suffix(ext)?;
    let (kind, digits) = middle.rsplit_once('_')?;
    (matches!(
        kind,
        "BACKUP" | "BASE" | "LOCAL" | "REMOTE" | "LOCAL_LCONFL" | "REMOTE_RCONFL"
    ) && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit()))
    .then_some(kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_copies_git_mergetool_makes_are_matched() {
        for (name, kind) in [
            ("a_BACKUP_123.txt", "BACKUP"),
            ("a_BASE_1.txt", "BASE"),
            ("a_LOCAL_99.txt", "LOCAL"),
            ("a_REMOTE_7.txt", "REMOTE"),
            ("a_LOCAL_LCONFL_7.txt", "LOCAL_LCONFL"),
            ("a_REMOTE_RCONFL_7.txt", "REMOTE_RCONFL"),
        ] {
            assert_eq!(mergetool_copy_kind(name, "a", ".txt"), Some(kind), "{name}");
        }
        assert_eq!(
            mergetool_copy_kind("Makefile_BASE_12", "Makefile", ""),
            Some("BASE")
        );
        assert_eq!(
            mergetool_copy_kind("_BACKUP_12.bashrc", "", ".bashrc"),
            Some("BACKUP")
        );
        for name in [
            "a.txt",
            "a_BACKUP_.txt",
            "a_BACKUP_12x.txt",
            "a_OTHER_12.txt",
            "b_BASE_12.txt",
            "a_BASE_12.md",
            "a.txt.orig",
        ] {
            assert_eq!(mergetool_copy_kind(name, "a", ".txt"), None, "{name}");
        }
    }

    #[test]
    fn the_first_word_is_taken_only_when_the_shell_reads_it_as_written() {
        for (cmd, word) in [
            ("opendiff \"$LOCAL\"", "opendiff"),
            ("  /usr/bin/x --a", "/usr/bin/x"),
            ("'/Apps/My Tool/bin' \"$MERGED\"", "/Apps/My Tool/bin"),
            ("code", "code"),
            ("./bin/tool", "./bin/tool"),
        ] {
            assert_eq!(first_word(cmd), Some(word), "{cmd}");
        }
        for cmd in [
            "$TOOL \"$MERGED\"",
            "\"/a b\" x",
            "A=1 tool",
            "'a'b",
            "~/bin/tool",
            "tool;x",
            "",
            "''",
            "'open",
        ] {
            assert_eq!(first_word(cmd), None, "{cmd}");
        }
    }

    #[test]
    fn a_tool_is_known_by_its_script_or_by_its_name_less_one_trailing_digit() {
        let exec = tempfile::tempdir().unwrap();
        std::fs::create_dir(exec.path().join("mergetools")).unwrap();
        for script in ["bc", "gvimdiff", "opendiff"] {
            std::fs::write(exec.path().join("mergetools").join(script), "").unwrap();
        }
        for tool in ["bc", "bc3", "bc4", "gvimdiff1", "gvimdiff3", "opendiff"] {
            assert!(known_tool(exec.path(), tool), "{tool}");
        }
        for tool in ["nosuchtool", "bc33", "opendiff2x", "b", "3"] {
            assert!(!known_tool(exec.path(), tool), "{tool}");
        }
    }

    /// A repository with `f.txt` committed, and `c.txt` conflicted in the index.
    fn repo_with_a_conflict() -> (tempfile::TempDir, Repo) {
        let root = tempfile::tempdir().unwrap();
        let dir = crate::platform::canonical(root.path()).unwrap();
        let git = |args: &[&str], input: &[u8]| {
            use std::io::Write;
            let mut child = crate::test_env::git(&dir)
                .args(args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(input).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8_lossy(&out.stdout).trim_end().to_string()
        };
        git(&["init", "-q"], b"");
        std::fs::write(dir.join("f.txt"), "f\n").unwrap();
        git(&["add", "f.txt"], b"");
        let blob = git(&["hash-object", "-w", "--stdin"], b"x\n");
        let entries: String = (1..=3)
            .map(|n| format!("100644 {blob} {n}\tc.txt\n"))
            .collect();
        git(&["update-index", "--index-info"], entries.as_bytes());
        (root, Repo::open_isolated(&dir).unwrap())
    }

    #[test]
    fn only_no_conflict_reads_as_not_conflicted() {
        let (_root, repo) = repo_with_a_conflict();
        assert_eq!(is_conflicted(&repo, "c.txt").ok(), Some(true));
        assert_eq!(is_conflicted(&repo, "f.txt").ok(), Some(false));
        assert_eq!(is_conflicted(&repo, "none.txt").ok(), Some(false));
        // A read that fails is a failure, not a resolved file.
        std::fs::write(repo.git_dir().join("index"), b"not an index").unwrap();
        assert!(is_conflicted(&repo, "c.txt").is_err());
        assert!(is_conflicted(&repo, "../c.txt").is_err());
        // No index at all is a failure too.
        std::fs::remove_file(repo.git_dir().join("index")).unwrap();
        assert!(is_conflicted(&repo, "c.txt").is_err());
    }

    #[test]
    fn quitting_with_the_tool_open_removes_its_copies_beside_the_file() {
        let (_root, repo) = repo_with_a_conflict();
        let copy = repo.workdir().join("c_BASE_4242.txt");
        // A run still open at exit: its copies go.
        let tidy = Tidy::new(Temporaries::before(&repo, "c.txt", false));
        std::fs::write(&copy, "base\n").unwrap();
        platform::run_exit_tidies();
        assert!(!copy.exists());
        drop(tidy);
        // A run that ended took its clean-up back: nothing is removed at exit.
        let tidy = Tidy::new(Temporaries::before(&repo, "c.txt", false));
        std::fs::write(&copy, "base\n").unwrap();
        drop(tidy);
        platform::run_exit_tidies();
        assert!(copy.exists());
    }

    #[test]
    fn the_files_text_is_kept_only_for_write_to_temp() {
        let (_root, repo) = repo_with_a_conflict();
        assert!(Temporaries::before(&repo, "f.txt", false).kept.is_none());
        let kept = Temporaries::before(&repo, "f.txt", true).kept;
        assert_eq!(kept.map(|(text, _)| text), Some(b"f\n".to_vec()));
    }

    #[test]
    fn every_posix_builtin_is_a_shell_word() {
        for word in [
            // Special built-ins.
            "break", ":", ".", "continue", "eval", "exec", "exit", "export", "readonly", "return",
            "set", "shift", "times", "trap", "unset",
            // Intrinsic (regular) utilities.
            "alias", "bg", "cd", "command", "false", "fc", "fg", "getopts", "hash", "jobs", "kill",
            "newgrp", "pwd", "read", "true", "type", "ulimit", "umask", "unalias", "wait",
            // bash's own.
            "typeset",
        ] {
            assert!(SHELL_WORDS.contains(&word), "{word}");
        }
    }

    // Unix only: it looks for `/bin/sh`.
    #[cfg(unix)]
    #[test]
    fn a_program_is_found_as_the_shell_finds_it() {
        let top = Path::new("/");
        assert!(found("sh", top, Some("/nonexistent:/bin")));
        assert!(!found("sh", top, Some("/nonexistent")));
        assert!(found("exec", top, Some("/nonexistent")));
        assert!(found("/bin/sh", top, None));
        assert!(found("bin/sh", top, None));
        assert!(!found("/bin", top, None));
        assert!(!found("/nonexistent/x", top, Some("/bin")));
    }
}

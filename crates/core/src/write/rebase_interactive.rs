//! Interactive rebase: the commits of the current branch reordered, reworded, squashed,
//! fixed up or dropped, as one step, with no editor window from Git.
//!
//! How Git is steered. The app writes, inside the repository's Git folder and readable by
//! the person only, a folder holding the todo list (`pick`, `reword`, `fixup`, `drop` and
//! full commit ids, nothing else) and one file per new message, named by the id of the
//! line that gets it, holding the exact bytes typed. Git is run as `git rebase
//! --interactive` with two editor commands set through the environment, each a fixed text
//! that names programs by quoted full paths and the app's folders only through variables,
//! so nothing from the repository or the person is ever part of a command:
//!
//! - the sequence editor copies the todo list over the one Git wrote ([`SEQUENCE_EDITOR`]);
//! - the message editor ([`MESSAGE_EDITOR`]) reads the last line of Git's
//!   `rebase-merge/done` (the command being carried out), and when a message file is named
//!   by that line's id, puts its bytes in place of what Git prepared; otherwise it leaves
//!   Git's text alone.
//!
//! `commit.cleanup=verbatim` is given for the run, so Git keeps those bytes as they are: a
//! line starting with the comment character, trailing spaces and blank lines included.
//!
//! The folder starts as `<git dir>/perseus-rebase`. When the run leaves the rebase stopped,
//! it is moved into Git's own `rebase-merge` folder (as `GitPerseus`), which Git deletes when
//! the rebase ends however it ends: finished, aborted or quit, here or in a terminal. When
//! the run finishes, the folder is deleted. A folder left at `perseus-rebase` by an app
//! killed during a run is found by that fixed name: moved into `rebase-merge` by the next
//! continue or skip when the rebase is stopped, else deleted by the next interactive
//! rebase, continue, skip or abort. A writer made for the repository (the app opening it)
//! deletes it when no rebase is in progress; when one is (Git carries on after the app is
//! killed: it runs in its own session), the folder is remembered, in memory, and the first
//! status read that finds no operation in progress deletes it ([`forget_leftover`]).
//!
//! The todo list keeps the dialog's order, oldest first, with each `drop` where the
//! dialog shows it, so Git's own count of the commands done (`rebase-merge/msgnum`) is the
//! dialog's line, counted from the oldest. A commit that becomes empty when replayed is
//! kept, as an empty commit (`--empty=keep`), so lines joined into it join it as shown.
//! Skipping a stopped commit that others are joined into ([`finishing`]) turns the
//! `fixup` lines after it into `drop` lines first: they go with it, as Git would otherwise
//! join them into the commit before it.
//!
//! Continue and skip ([`finishing`]) find that folder in `rebase-merge` and, before Git runs,
//! write the message the stopped commit must keep (the commit's own message for a `pick`,
//! the joined commit's for a `fixup`, unless a typed one is there already), so a commit
//! continued after a conflict keeps exactly the message the dialog showed, and a `reword`
//! after a stop still gets its message without an editor.

use std::path::{Path, PathBuf};

use gix::hash::ObjectId;
use serde::Deserialize;

use crate::platform;
use crate::read::commits::{ChangeKind, parse_oid};
use crate::read::rebase_list::{self, Look, RebaseFrom};
use crate::read::status::OpKind;
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::history_ops::{
    OpOutcome, ensure_not_stopped, read_status, refused, run_may_stop,
};
use crate::write::{GitCmd, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, Repo, Result};

/// What happens to one commit.
#[derive(Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum RebaseAction {
    /// Kept as it is.
    Pick,
    /// Kept, with a new message.
    Reword,
    /// Joined into the commit below, keeping both messages.
    Squash,
    /// Joined into the commit below, keeping only that one's message.
    Fixup,
    /// Left out.
    Drop,
}

/// One line of the dialog.
#[derive(Deserialize, specta::Type, Clone, PartialEq, Eq)]
pub struct RebaseLine {
    /// The commit's full id.
    pub id: String,
    /// What happens to the commit; a `Squash` or `Fixup` needs a kept line below it.
    pub action: RebaseAction,
    /// The new message: on a `Reword` line, and on a line others are squashed into when
    /// the joined message was edited. `None` everywhere else; on a line others are squashed
    /// into, `None` is the commits' own messages joined as the dialog prefilled them
    /// ([`joined_message`]).
    pub message: Option<String>,
}

// A message never reaches a log line: not through a `Debug` print either.
impl std::fmt::Debug for RebaseLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RebaseLine")
            .field("id", &self.id)
            .field("action", &self.action)
            .field("message", &self.message.as_ref().map(|_| "…"))
            .finish()
    }
}

/// What `Rebase` sends: where the dialog was opened from, what it showed (HEAD's commit
/// and the base), and its lines, newest first.
#[derive(Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct RebasePlan {
    /// Where the dialog was opened from; the range is read again from it inside the turn.
    pub from: RebaseFrom,
    /// [`RebaseList::branch`](crate::read::rebase_list::RebaseList::branch) as read.
    pub branch: String,
    /// [`RebaseList::tip`](crate::read::rebase_list::RebaseList::tip) as read.
    pub tip: String,
    /// [`RebaseList::base`](crate::read::rebase_list::RebaseList::base) as read.
    pub base: Option<String>,
    /// The dialog's lines, newest first: every commit of the range exactly once, or the
    /// plan is refused with `CHANGED`.
    pub lines: Vec<RebaseLine>,
}

/// Refused when what the dialog showed is no longer so.
pub const CHANGED: &str = "The branch changed since you opened this. Open it again.";
/// Refused when the working folder has uncommitted changes.
pub const UNCOMMITTED: &str = "Commit or stash your changes first.";
/// Refused when every line is `Drop`.
pub const NOTHING_LEFT: &str = "Nothing would be left.";
/// Refused when a commit whose message is not stored as UTF-8 is to be reworded or joined.
pub const NOT_UTF8: &str = "This commit's message is not stored as UTF-8. It can be picked, moved or dropped, not reworded or joined.";
/// Refused when a new message is empty.
pub const EMPTY_MESSAGE: &str = "A reworded or squashed commit needs a message.";

/// Where a run's folder starts, in the worktree's Git folder.
const STAGING: &str = "perseus-rebase";
/// Where it is kept while the rebase is stopped, in `rebase-merge`.
const KEPT: &str = "perseus";
/// Where the app kept it before its rename (memegit, up to 0.2.5), in `rebase-merge`: read
/// in place of [`KEPT`] while that one is absent ([`kept_dir`]).
const OLD_KEPT: &str = "memegit";
/// The todo list's file in the folder.
const TODO: &str = "todo";

/// The variables the editor commands read.
const TODO_VAR: &str = "PERSEUS_REBASE_TODO";
/// The folder holding one message file per line that gets a new message, named by the
/// line's commit id; read by `message_editor`.
const MESSAGES_VAR: &str = "PERSEUS_REBASE_MESSAGES";
/// Git's `rebase-merge/done`, whose last line names the command being carried out; read
/// by `message_editor`.
const DONE_VAR: &str = "PERSEUS_REBASE_DONE";

/// Git runs an editor command as `sh -c '<command> "$@"' <command> <file>`.
///
/// The sequence editor: copies the app's todo list over Git's.
pub fn sequence_editor() -> String {
    format!("'{}' -- \"${TODO_VAR}\"", platform::COPY_PROGRAM)
}

/// The message editor: when the command Git is carrying out (the last line of
/// `rebase-merge/done`: a command word, a space, a full id) has a message file, puts that
/// file's bytes in place of Git's text; otherwise leaves the text alone.
pub fn message_editor() -> String {
    format!(
        "f() {{ i=$('{sed}' -n '$s/^[a-z]* \\([0-9a-f]\\{{40,64\\}}\\).*$/\\1/p' \"${DONE_VAR}\" \
         2>/dev/null); if [ -n \"$i\" ] && [ -f \"${MESSAGES_VAR}/$i\" ]; then \
         '{cat}' -- \"${MESSAGES_VAR}/$i\" > \"$1\"; fi; }}; f",
        sed = platform::SED_PROGRAM,
        cat = platform::CAT_PROGRAM,
    )
}

/// What every run of an interactive rebase the app started is given: Git keeps each
/// message's bytes as they are and labels them as the UTF-8 they are (whatever
/// `i18n.commitEncoding` the repository sets), and moves no other branch.
fn steering_config() -> Vec<(String, String)> {
    vec![
        ("commit.cleanup".into(), "verbatim".into()),
        ("i18n.commitEncoding".into(), "UTF-8".into()),
        ("rebase.updateRefs".into(), "false".into()),
        ("rebase.rebaseMerges".into(), "false".into()),
    ]
}

impl RepoWriter {
    /// Rebases the current branch's commits as `plan` says, as one step titled `Rebase N
    /// commits of BRANCH interactively`, whose undo puts the branch back where it was (the
    /// `Rebase` step's undo).
    ///
    /// Refused, with nothing run: another operation in progress, uncommitted changes in
    /// tracked files ([`UNCOMMITTED`]; untracked files are allowed, as Git allows them), any
    /// refusal of the dialog's read ([`rebase_list`]), a fresh look at the range that
    /// differs from what `plan` was built on ([`CHANGED`]: HEAD's commit, the base, and the
    /// commits, each listed exactly once), every line `Drop` ([`NOTHING_LEFT`]), a `Squash`
    /// or `Fixup` with no kept line below it, an empty new message ([`EMPTY_MESSAGE`]), and
    /// a message on a line that takes none.
    ///
    /// `Conflicts` when Git stops on a conflict; [`RepoWriter::op_continue`],
    /// [`RepoWriter::op_skip`] and [`RepoWriter::op_abort`] carry on from there.
    pub async fn rebase_interactive(&self, plan: &RebasePlan) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Rebase,
            args: StepArgs::RebaseInteractive {
                count: u32::try_from(plan.lines.len()).unwrap_or(u32::MAX),
            },
        };
        self.step(spec, async |turn| {
            ensure_not_stopped(turn).await?;
            let status = read_status(turn).await?;
            let tracked = |kind: &ChangeKind| *kind != ChangeKind::Untracked;
            if !status.staged.is_empty() || status.unstaged.iter().any(|f| tracked(&f.kind)) {
                return Err(refused(UNCOMMITTED));
            }
            let repo = turn.repo().clone();
            let plan = plan.clone();
            let prepared = crate::steps::engine::blocking(move || prepare(&repo, &plan)).await??;
            let repo = turn.repo();
            let git_dir = repo.git_dir().to_path_buf();
            let staging = git_dir.join(STAGING);
            // From here the folder is this run's: no status read may take it for a leftover.
            leftovers().remove(&git_dir);
            remove_folder(&staging);
            write_folder(&staging, &prepared)?;

            let upstream = prepared.base.map(|id| id.to_string());
            let mut args = vec![
                "rebase",
                "--interactive",
                "--no-autosquash",
                "--no-autostash",
                "--no-rebase-merges",
                "--empty=keep",
            ];
            match &upstream {
                Some(id) => args.extend(["--end-of-options", id.as_str()]),
                None => args.push("--root"),
            }
            let mut cmd = GitCmd::new(args);
            cmd.config = steering_config();
            cmd.hide_subjects = true;
            cmd.extra_env = vec![
                ("GIT_SEQUENCE_EDITOR".into(), sequence_editor()),
                ("GIT_EDITOR".into(), message_editor()),
                (TODO_VAR.into(), path_text(&staging.join(TODO))?),
                (MESSAGES_VAR.into(), path_text(&staging)?),
                (
                    DONE_VAR.into(),
                    path_text(&git_dir.join("rebase-merge/done"))?,
                ),
            ];
            let outcome = run_may_stop(turn, cmd).await;
            // Kept, and the stop recorded, before the failure is told from that record.
            keep_or_remove(&git_dir);
            record_stop(turn).await;
            told(turn, outcome).await
        })
        .await
    }
}

/// The todo list and the messages a run needs, and what it replays onto.
pub(crate) struct Prepared {
    /// The commit the range is replayed onto, from the fresh look; `None`: the range starts
    /// at the root commit (`--root`).
    base: Option<ObjectId>,
    /// The todo list, oldest first: `pick`, `reword`, `fixup` or `drop` and a full commit
    /// id per line, nothing from a message.
    todo: String,
    /// Each new message's exact bytes, by the id of the `reword` line that gets it.
    messages: Vec<(ObjectId, Vec<u8>)>,
}

/// Checks `plan` against a fresh look at the range and turns it into a todo list.
fn prepare(repo: &Repo, plan: &RebasePlan) -> Result<Prepared> {
    let look = rebase_list::look(repo, &plan.from)?;
    if !same(&look, plan) {
        return Err(refused(CHANGED));
    }
    // Git's order: oldest first.
    let lines: Vec<(ObjectId, &RebaseLine)> = plan
        .lines
        .iter()
        .rev()
        .map(|line| (parse_oid(&line.id).expect("checked by same()"), line))
        .collect();
    let invalid = || CoreError::new(ErrorKind::Internal, "The rebase plan is not valid.");

    // Each kept line that is not joined into another starts a group; the lines joined
    // into it follow, with dropped lines between them where the dialog shows them.
    let mut joined_into: Vec<Vec<usize>> = vec![Vec::new(); lines.len()];
    let mut current = None;
    for (i, (id, line)) in lines.iter().enumerate() {
        match line.action {
            RebaseAction::Drop => {}
            RebaseAction::Pick | RebaseAction::Reword => current = Some(i),
            RebaseAction::Squash | RebaseAction::Fixup => match current {
                Some(t) => joined_into[t].push(i),
                None => {
                    return Err(refused(format!(
                        "Commit {} has nothing below it to join into.",
                        id.to_hex_with_len(7)
                    )));
                }
            },
        }
    }
    if current.is_none() {
        return Err(refused(NOTHING_LEFT));
    }

    let gix = repo.gix_for_read()?;
    // A message that is not stored as UTF-8 is never reworded, squashed or squashed into:
    // the app would have to hand Git bytes it cannot read.
    let utf8 = |id: &ObjectId| -> Result<bool> {
        let commit = gix
            .find_commit(*id)
            .map_err(|e| crate::read::read_error("Could not read a commit.", e))?;
        Ok(rebase_list::stored_as_utf8(&commit))
    };
    for (i, (id, line)) in lines.iter().enumerate() {
        let squashed = joined_into[i]
            .iter()
            .any(|j| lines[*j].1.action == RebaseAction::Squash);
        let joins_or_rewords =
            matches!(line.action, RebaseAction::Reword | RebaseAction::Squash) || squashed;
        if joins_or_rewords && !utf8(id)? {
            return Err(refused(NOT_UTF8));
        }
    }
    let mut todo = String::new();
    let mut messages = Vec::new();
    for (i, (id, line)) in lines.iter().enumerate() {
        match line.action {
            RebaseAction::Drop => todo.push_str(&format!("drop {id}\n")),
            RebaseAction::Squash | RebaseAction::Fixup => {
                if line.message.is_some() {
                    return Err(invalid());
                }
                // The message is the target's (as it was, or as typed): every joined line
                // is a fixup to Git.
                todo.push_str(&format!("fixup {id}\n"));
            }
            RebaseAction::Pick | RebaseAction::Reword => {
                let joined = &joined_into[i];
                let squashed = joined
                    .iter()
                    .any(|j| lines[*j].1.action == RebaseAction::Squash);
                let message: Option<Vec<u8>> = match (line.action, squashed, &line.message) {
                    (_, true, Some(m)) | (RebaseAction::Reword, false, Some(m)) => {
                        if m.trim().is_empty() {
                            return Err(refused(EMPTY_MESSAGE));
                        }
                        // Git keeps no leading blank line in a message a `fixup` follows:
                        // the dialog takes them out before sending.
                        if !joined.is_empty() && leading_blank_line(m.as_bytes()) {
                            return Err(invalid());
                        }
                        Some(m.as_bytes().to_vec())
                    }
                    (RebaseAction::Reword, false, None) => return Err(refused(EMPTY_MESSAGE)),
                    (_, true, None) => {
                        let mut ids = vec![*id];
                        ids.extend(
                            joined
                                .iter()
                                .filter(|j| lines[**j].1.action == RebaseAction::Squash)
                                .map(|j| lines[*j].0),
                        );
                        Some(joined_message(&gix, &ids)?)
                    }
                    (_, false, Some(_)) => return Err(invalid()),
                    (_, false, None) => None,
                };
                match message {
                    Some(bytes) => {
                        messages.push((*id, bytes));
                        todo.push_str(&format!("reword {id}\n"));
                    }
                    None => todo.push_str(&format!("pick {id}\n")),
                }
            }
        }
    }
    Ok(Prepared {
        base: look.base,
        todo,
        messages,
    })
}

/// Whether `message` starts with a line holding nothing but white space.
fn leading_blank_line(message: &[u8]) -> bool {
    let line = message.split(|b| *b == b'\n').next().unwrap_or_default();
    message.contains(&b'\n') && line.iter().all(|b| b.is_ascii_whitespace())
}

/// The messages of `ids` (a target, then the commits squashed into it, oldest first),
/// joined as the dialog prefills them: each as stored, its leading blank lines and its
/// trailing white space taken out, a blank line between two, a line break at the end.
fn joined_message(gix: &gix::Repository, ids: &[ObjectId]) -> Result<Vec<u8>> {
    let mut parts = Vec::with_capacity(ids.len());
    for id in ids {
        let commit = gix
            .find_commit(*id)
            .map_err(|e| crate::read::read_error("Could not read a commit.", e))?;
        let raw = commit.message_raw_sloppy().to_vec();
        parts.push(trim_message(&raw).to_vec());
    }
    let mut joined = parts.join(&b"\n\n"[..]);
    joined.push(b'\n');
    Ok(joined)
}

/// `message` without its leading blank lines and its trailing white space.
fn trim_message(mut message: &[u8]) -> &[u8] {
    while leading_blank_line(message) {
        let at = message
            .iter()
            .position(|b| *b == b'\n')
            .expect("a line break");
        message = &message[at + 1..];
    }
    let end = message
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(0, |at| at + 1);
    &message[..end]
}

/// Whether `plan` was built on what `look` reads now: the same HEAD commit and base, and
/// every commit of the range listed exactly once.
fn same(look: &Look, plan: &RebasePlan) -> bool {
    let Ok(tip) = parse_oid(&plan.tip) else {
        return false;
    };
    let base = match &plan.base {
        Some(b) => match parse_oid(b) {
            Ok(id) => Some(id),
            Err(_) => return false,
        },
        None => None,
    };
    if plan.branch != look.branch
        || tip != look.tip
        || base != look.base
        || plan.lines.len() != look.ids.len()
    {
        return false;
    }
    let mut sent = Vec::with_capacity(plan.lines.len());
    for line in &plan.lines {
        match parse_oid(&line.id) {
            Ok(id) => sent.push(id),
            Err(_) => return false,
        }
    }
    sent.sort();
    let mut listed = look.ids.clone();
    listed.sort();
    sent == listed
}

/// Writes the run's folder at `staging`: the todo list and each message, owner-only.
fn write_folder(staging: &Path, prepared: &Prepared) -> Result<()> {
    let failed = |e: std::io::Error| CoreError {
        kind: ErrorKind::Io,
        message: "Could not prepare the rebase in the repository's Git folder.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    };
    platform::create_private_dir_at(staging).map_err(failed)?;
    let written = platform::write_private_file(&staging.join(TODO), prepared.todo.as_bytes())
        .and_then(|()| {
            prepared.messages.iter().try_for_each(|(id, bytes)| {
                platform::write_private_file(&staging.join(id.to_string()), bytes)
            })
        });
    if let Err(e) = written {
        remove_folder(staging);
        return Err(failed(e));
    }
    Ok(())
}

/// After a run: the folder moves into `rebase-merge` while the rebase is stopped, and is
/// removed otherwise. The todo list is not needed after the start: it goes either way.
fn keep_or_remove(git_dir: &Path) {
    let staging = git_dir.join(STAGING);
    if !staging.exists() {
        return;
    }
    let _ = std::fs::remove_file(staging.join(TODO));
    let rebase = git_dir.join("rebase-merge");
    let kept = rebase.join(KEPT);
    if rebase.is_dir() && !kept.exists() && std::fs::rename(&staging, &kept).is_ok() {
        return;
    }
    remove_folder(&staging);
}

/// The folder a stopped rebase the app started keeps its messages and stop record in, in
/// `rebase` (Git's `rebase-merge`): [`KEPT`]; while nothing is there, [`OLD_KEPT`] when it is
/// a folder (not a link), so a rebase memegit 0.2.2 stopped continues with the messages
/// typed in its dialog. Its files are read as the new folder's are.
fn kept_dir(rebase: &Path) -> PathBuf {
    let new = rebase.join(KEPT);
    if std::fs::symlink_metadata(&new).is_err() {
        let old = rebase.join(OLD_KEPT);
        if std::fs::symlink_metadata(&old).is_ok_and(|m| m.is_dir()) {
            return old;
        }
    }
    new
}

/// Removes the folder at `path` and everything in it; a link there is removed itself.
fn remove_folder(path: &Path) {
    let _ = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(_) => Ok(()),
    };
}

/// `path` as the text an environment variable carries.
fn path_text(path: &Path) -> Result<String> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        CoreError::new(
            ErrorKind::Io,
            "GitPerseus cannot rebase interactively in a repository whose path is not text.",
        )
    })
}

/// Removes what an interrupted run left, keeping it for a stopped rebase that run began:
/// see the module's notes. A rebase whose lines do not hold every commit the folder names
/// was begun elsewhere (in a terminal, after a start killed before Git began): the folder
/// is removed, not taken into it. Called before a continue, skip or abort.
pub(crate) fn tidy(git_dir: &Path) {
    let staging = git_dir.join(STAGING);
    if !staging.exists() {
        return;
    }
    if git_dir.join("rebase-merge").is_dir() && !began_with(git_dir, &staging) {
        remove_folder(&staging);
        return;
    }
    keep_or_remove(git_dir);
}

/// Whether the rebase in progress can be the one the folder at `staging` was written for:
/// every commit the folder names (its todo list's lines that are not `drop`, and its
/// message files, which are `reword` lines) is on a line of Git's lists, done or to do,
/// with the same command (Git keeps the full ids and the words the app wrote).
fn began_with(git_dir: &Path, staging: &Path) -> bool {
    let full = |word: &str| -> String {
        match word {
            "p" => "pick",
            "r" => "reword",
            "e" => "edit",
            "s" => "squash",
            "f" => "fixup",
            "d" => "drop",
            w => w,
        }
        .to_string()
    };
    let lines_in = |text: &str| -> Vec<(String, ObjectId)> {
        text.lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let word = full(words.next()?);
                Some((word, ObjectId::from_hex(words.next()?.as_bytes()).ok()?))
            })
            .collect()
    };
    let mut named: Vec<(String, ObjectId)> = std::fs::read_to_string(staging.join(TODO))
        .map(|todo| lines_in(&todo))
        .unwrap_or_default()
        .into_iter()
        .filter(|(word, _)| word != "drop")
        .collect();
    named.extend(
        std::fs::read_dir(staging)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| ObjectId::from_hex(e.file_name().as_encoded_bytes()).ok())
            .map(|id| ("reword".to_string(), id)),
    );
    let rebase = git_dir.join("rebase-merge");
    let mut lines = Vec::new();
    for list in ["done", "git-rebase-todo"] {
        if let Ok(text) = std::fs::read_to_string(rebase.join(list)) {
            lines.extend(lines_in(&text));
        }
    }
    !named.is_empty() && named.iter().all(|line| lines.contains(line))
}

/// The Git folders where a writer found a run's folder left while a rebase was in
/// progress, to be removed once none is.
fn leftovers() -> std::sync::MutexGuard<'static, std::collections::HashSet<PathBuf>> {
    static LEFTOVERS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
        std::sync::OnceLock::new();
    LEFTOVERS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// When a writer is made for a repository (the app opens it): a run's folder left by an
/// app killed during the run is removed when no rebase is in progress, and remembered
/// for [`forget_leftover`] when one is. One `exists` when there is none.
pub(crate) fn tidy_at_open(git_dir: &Path) {
    if !git_dir.join(STAGING).exists() {
        return;
    }
    let mut pending = leftovers();
    if crate::read::status::in_progress(git_dir).is_some() {
        pending.insert(git_dir.to_path_buf());
    } else {
        remove_folder(&git_dir.join(STAGING));
    }
}

/// After a status read that found no operation in progress: removes the folder
/// [`tidy_at_open`] remembered for `git_dir`. Touches the file system only then.
pub(crate) fn forget_leftover(git_dir: &Path) {
    let mut pending = leftovers();
    if pending.remove(git_dir) {
        remove_folder(&git_dir.join(STAGING));
    }
}

/// What a continue or skip of a stopped rebase the app started is given, so Git keeps the
/// messages the dialog showed; nothing for any other operation. Writes the message the
/// stopped commit must keep; the returned [`Finishing`] removes that file once the command
/// ends.
///
/// When the stopped commit goes and the person agreed (`goes`: a skip, or a continue with
/// nothing staged, of a commit Git has not made: see [`joined_after_stop`]), the `fixup`
/// lines joined into it in Git's todo list become `drop` lines first; [`Finishing::ended`] keeps them only when the
/// command ran, and puts the list back otherwise.
pub(crate) fn finishing(repo: &Repo, kind: OpKind, goes: bool, cmd: &mut GitCmd) -> Finishing {
    let mut finish = Finishing::default();
    let git_dir = repo.git_dir();
    tidy(git_dir);
    if kind != OpKind::Rebase {
        return finish;
    }
    let rebase = git_dir.join("rebase-merge");
    let kept = kept_dir(&rebase);
    if !kept.is_dir() {
        return finish;
    }
    let done = rebase.join("done");
    let (Ok(kept_text), Ok(done_text)) = (path_text(&kept), path_text(&done)) else {
        return finish;
    };
    cmd.config = steering_config();
    cmd.hide_subjects = true;
    finish.steered = true;
    finish.done_before = std::fs::read(&done).ok();
    cmd.extra_env = vec![
        ("GIT_EDITOR".into(), message_editor()),
        (MESSAGES_VAR.into(), kept_text),
        (DONE_VAR.into(), done_text),
    ];
    if goes {
        finish.todo = drop_joined_after_stop(git_dir);
    }
    finish.message = message_for_stop(repo, &rebase, &kept);
    finish
}

/// Writes the message the stopped commit keeps when no typed one is there: its own for a
/// `pick` (as Git saves it: see [`as_git_saves`]), the joined commit's for a `fixup`.
fn message_for_stop(repo: &Repo, rebase: &Path, kept: &Path) -> Option<MessageFile> {
    let (command, id) = current_line(&rebase.join("done"))?;
    let file = kept.join(id.to_string());
    if file.exists() {
        return None;
    }
    let gix = repo.gix_for_read().ok()?;
    let bytes = match command.as_str() {
        "pick" | "p" => {
            let commit = gix.find_commit(id).ok()?;
            as_git_saves(&commit, rebase)?
        }
        // The message the joined group keeps is its target's, as Git itself prepared it
        // (converted to UTF-8 when the target is a commit Git kept as it was).
        "fixup" | "f" | "squash" | "s" => git_fixup_message(&gix, rebase)?,
        _ => return None,
    };
    platform::write_private_file(&file, &bytes).ok()?;
    Some(MessageFile(file))
}

/// The message of `commit` as Git saves it when it rewrites the commit, so that what the
/// app hands Git is UTF-8: its bytes when they are UTF-8; with an `encoding` header, the
/// text Git converted for the stop (`rebase-merge/message`, without the conflict list Git
/// adds to it); otherwise each byte that is not part of UTF-8 read as Latin-1, as Git
/// itself does (`verify_utf8`).
fn as_git_saves(commit: &gix::Commit<'_>, rebase: &Path) -> Option<Vec<u8>> {
    let raw = commit.message_raw_sloppy();
    if rebase_list::stored_as_utf8(commit) {
        return Some(raw.to_vec());
    }
    if rebase_list::encoding(commit).is_some() {
        let prepared = std::fs::read(rebase.join("message")).ok()?;
        return without_conflict_list(&prepared).map(<[u8]>::to_vec);
    }
    Some(latin1_where_not_utf8(raw))
}

/// The message Git keeps for a chain of `fixup` lines: the one it wrote for it
/// (`rebase-merge/message-fixup`, the target's message converted to UTF-8); else HEAD's
/// own when it is stored as UTF-8; else none, and Git's prepared message stays.
fn git_fixup_message(gix: &gix::Repository, rebase: &Path) -> Option<Vec<u8>> {
    if let Ok(bytes) = std::fs::read(rebase.join("message-fixup")) {
        return Some(bytes);
    }
    let head = gix.find_commit(gix.head_id().ok()?.detach()).ok()?;
    rebase_list::stored_as_utf8(&head).then(|| head.message_raw_sloppy().to_vec())
}

/// `bytes` with each byte that is not part of a UTF-8 sequence read as Latin-1.
fn latin1_where_not_utf8(mut bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + 8);
    loop {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                out.extend_from_slice(text.as_bytes());
                return out;
            }
            Err(e) => {
                let (good, rest) = bytes.split_at(e.valid_up_to());
                out.extend_from_slice(good);
                let mut buf = [0; 2];
                out.extend_from_slice(char::from(rest[0]).encode_utf8(&mut buf).as_bytes());
                bytes = &rest[1..];
            }
        }
    }
}

/// A message Git prepared for a stop, without the list of conflicted files it adds at the
/// end: a blank line, then `<comment> Conflicts:` and one `<comment>\t<path>` line per
/// file. `None` when it does not end that way.
fn without_conflict_list(prepared: &[u8]) -> Option<&[u8]> {
    let lines: Vec<&[u8]> = prepared.split_inclusive(|b| *b == b'\n').collect();
    let at = lines.iter().rposition(|l| l.ends_with(b" Conflicts:\n"))?;
    let prefix = &lines[at][..lines[at].len() - b" Conflicts:\n".len()];
    if prefix.is_empty() || at == 0 || lines[at - 1] != b"\n" {
        return None;
    }
    let mut listed = lines[at + 1..].iter();
    if !listed.all(|l| l.starts_with(prefix) && l.get(prefix.len()) == Some(&b'\t')) {
        return None;
    }
    let end: usize = lines[..at - 1].iter().map(|l| l.len()).sum();
    Some(&prepared[..end])
}

/// What [`finishing`] set up for one continue or skip: the message file written for it,
/// removed when this is dropped, and Git's todo list as it was before the lines joined into
/// a commit that goes were dropped, put back when this is dropped unless the command ran.
#[derive(Default)]
pub(crate) struct Finishing {
    /// The message file written for the stopped line for this run only, removed when the
    /// command ends.
    message: Option<MessageFile>,
    /// Git's todo list before the joined `fixup` lines became `drop` lines, when they did.
    todo: Option<TodoBefore>,
    /// The run is steered by the app: its failure is told in the app's words.
    steered: bool,
    /// Git's list of done lines before the run: a run that left it as it was made no new
    /// stop, and the stop's record stays.
    done_before: Option<Vec<u8>>,
}

/// Git's todo list (`path`) as it was (`before`) and as written (`written`).
struct TodoBefore {
    /// `rebase-merge/git-rebase-todo`.
    path: PathBuf,
    /// The list before the app changed it, written back when the command did not run.
    before: String,
    /// The list as the app wrote it: it is put back only while the file still holds this.
    written: String,
}

impl Finishing {
    /// The dropped lines stay when the command ran (`ran`); otherwise Git's todo list goes
    /// back to how it was, unless Git has changed it since.
    fn settle(&mut self, ran: bool) {
        let todo = self.todo.take();
        if !ran && let Some(todo) = todo {
            todo.put_back();
        }
    }

    /// After the command run in `turn`, with its `outcome`: when Git carried it out (done,
    /// or stopped again) the dropped lines stay; otherwise the todo list goes back to how
    /// it was, unless Git has changed it since. A run the app steers that stopped anew (Git's
    /// list of done lines changed) has its stop recorded ([`record_stop`]); its failure is
    /// told in the app's words ([`told`]).
    pub(crate) async fn ended(
        mut self,
        turn: &WriteTurn<'_>,
        outcome: Result<OpOutcome>,
    ) -> Result<OpOutcome> {
        self.settle(outcome.is_ok());
        // The message written for this run only is not the stopped line's own.
        drop(self.message.take());
        if self.steered {
            let done = turn.repo().git_dir().join("rebase-merge/done");
            if std::fs::read(done).ok() != self.done_before {
                record_stop(turn).await;
            }
            told(turn, outcome).await
        } else {
            outcome
        }
    }
}

/// Shown when a run the app steers fails and the rebase is still in progress with
/// conflicted files.
pub const NOT_APPLIED: &str =
    "Git could not apply a commit. The rebase is still in progress: continue or abort it.";
/// Shown when a run the app steers fails and the rebase is still in progress with no
/// conflicted file (unstaged changes at Continue, an untracked file in the way, a failing
/// hook, a signing failure). It names those causes and where to see which it was, since
/// Git's words in the detail are filtered of what may hold a message.
pub const STOPPED: &str = "Git stopped the rebase: unstaged changes, an untracked file in the way, a hook or signing can stop it. Run git status in the terminal panel to see why. The rebase is still in progress: continue or abort it.";
/// Shown when Continue at a stop where a hook or signing refused a typed message could
/// not commit it again.
pub const MESSAGE_REFUSED: &str = "Git could not commit the message you typed: a hook or signing refused it. The rebase is still in progress: continue to try again, or abort it.";
/// Shown when Continue at a stop where a hook or signing refused a typed message could
/// not commit it again for another reason than a hook (Git exits 128: signing failed, or
/// something stopped Git); Git's words go in the detail.
pub const AMEND_FAILED: &str = "Git could not commit the message you typed. The rebase is still in progress: continue to try again, or abort it.";
/// Shown when a run the app steers fails and no rebase is in progress.
pub const FAILED: &str = "Git could not carry out the rebase.";

/// What the core sees after a failed run: a rebase in progress with conflicted files,
/// one with none, or no rebase in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum After {
    /// A rebase in progress with conflicted files: told as `NOT_APPLIED`.
    Conflicted,
    /// A rebase in progress with no conflicted file and no refused message: `STOPPED`.
    Stopped,
    /// A rebase in progress whose stop is a refused message (`Stop::MessageRefused`):
    /// `MESSAGE_REFUSED`.
    MessageRefused,
    /// No rebase in progress, or the status could not be read: `FAILED`.
    Ended,
}

/// `outcome` of a run the app steers in `turn`, with a failure told in the app's words
/// for what a fresh status read shows ([`in_own_words`]).
async fn told(turn: &WriteTurn<'_>, outcome: Result<OpOutcome>) -> Result<OpOutcome> {
    if outcome.is_ok() {
        return outcome;
    }
    let after = match read_status(turn).await {
        Ok(s) if s.in_progress.is_some() && !s.conflicted.is_empty() => After::Conflicted,
        Ok(s) if s.in_progress.is_some() && stop(turn.repo()) == Stop::MessageRefused => {
            After::MessageRefused
        }
        Ok(s) if s.in_progress.is_some() => After::Stopped,
        _ => After::Ended,
    };
    in_own_words(outcome, after)
}

/// `outcome`, with a failure of Git's told in the app's words for what the core sees
/// `after` it: Git's text can carry a commit's subject. What Git said, subjects taken out,
/// stays in the error's detail and the operation log. The app's own sentences (an
/// `index.lock` in the way, a refusal) stay as they are.
fn in_own_words(outcome: Result<OpOutcome>, after: After) -> Result<OpOutcome> {
    outcome.map_err(|mut e| {
        if e.kind == ErrorKind::GitFailed && e.message.starts_with("git rebase ") {
            e.message = match after {
                After::Conflicted => NOT_APPLIED,
                After::Stopped => STOPPED,
                After::MessageRefused => MESSAGE_REFUSED,
                After::Ended => FAILED,
            }
            .into();
        }
        e
    })
}

impl Drop for Finishing {
    fn drop(&mut self) {
        // Ended without `settle` (the step was dropped): as when the command did not run.
        self.settle(false);
    }
}

impl TodoBefore {
    /// Writes the list back as it was, unless Git has changed it since it was written.
    fn put_back(self) {
        if std::fs::read_to_string(&self.path).is_ok_and(|now| now == self.written) {
            let _ = std::fs::write(&self.path, self.before);
        }
    }
}

/// What the commit a rebase the app started stopped at is, as the app recorded it when the
/// stop happened ([`record_stop`]) and HEAD still is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// A conflict stop, and HEAD is where the stop left it: Git has not made the stopped
    /// commit (a reset or a stash at the stop changes nothing of this). At Continue, Git
    /// makes it only from what is staged; with nothing staged it goes.
    Unmade,
    /// Git made the stopped commit, but a hook or signing refused the amend that gives it
    /// its typed or joined message, and HEAD is still that commit. Git's own Continue
    /// would go on without the message.
    MessageRefused,
    /// Anything else: HEAD moved since the stop (a commit by hand, say), a stop of another
    /// kind, no record (the app was killed during the run), a record of another line, or a
    /// rebase the app did not start.
    Other,
}

/// The file in the app's folder that records the stop: `<kind> <line id> <HEAD id>`.
const STOP_RECORD: &str = "stop";

/// The [`Stop`] of the rebase in progress in `repo`.
pub(crate) fn stop(repo: &Repo) -> Stop {
    stop_and_head_moved(repo).0
}

/// [`stop`], and whether HEAD moved since the stop was recorded: the same line stopped,
/// but HEAD is another commit (a commit made by hand at the stop, say). One read of the
/// record and of HEAD; false when there is no record. The one reader of the record: the
/// stop is other unless the record's line is the line stopped now and its HEAD is HEAD.
pub(crate) fn stop_and_head_moved(repo: &Repo) -> (Stop, bool) {
    let rebase = repo.git_dir().join("rebase-merge");
    let Ok(text) = std::fs::read_to_string(kept_dir(&rebase).join(STOP_RECORD)) else {
        return (Stop::Other, false);
    };
    let mut words = text.split_whitespace();
    let (Some(kind), Some(line), Some(head)) = (words.next(), words.next(), words.next()) else {
        return (Stop::Other, false);
    };
    let now_line = current_line(&rebase.join("done")).map(|(_, id)| id.to_string());
    if now_line.as_deref() != Some(line) {
        return (Stop::Other, false);
    }
    let now_head = head_id(repo).map(|id| id.to_string());
    if now_head.as_deref() != Some(head) {
        return (Stop::Other, now_head.is_some());
    }
    let stop = match kind {
        "conflict" => Stop::Unmade,
        "refused" => Stop::MessageRefused,
        _ => Stop::Other,
    };
    (stop, false)
}

/// HEAD's commit id, through the repository library (a reftable repository's `HEAD` file
/// is a stub).
fn head_id(repo: &Repo) -> Option<ObjectId> {
    Some(repo.gix_for_read().ok()?.head_id().ok()?.detach())
}

/// After a run the app steers in `turn` stops: records, in the app's folder, which line
/// stopped, the kind of stop seen now and HEAD's id, for [`stop`] to decide from later.
/// The kind says whether Git made the stopped line's commit: conflicted files, a conflict
/// stop (not made); none, and the stopped line carries a typed or joined message that Git
/// made the commit for (HEAD is a commit of that line's, and Git did not put the line back
/// to run again), the message was refused; none, not refused, and Git's `MERGE_MSG` there
/// for the pending commit (rerere staged a resolution, or the commit failed without a
/// conflict), a conflict stop too; anything else, other.
/// Nothing is recorded when no rebase the app started is in progress; a record that
/// cannot be made is removed, so the stop reads as other.
pub(crate) async fn record_stop(turn: &WriteTurn<'_>) {
    let repo = turn.repo();
    let rebase = repo.git_dir().join("rebase-merge");
    let kept = kept_dir(&rebase);
    if !kept.is_dir() {
        return;
    }
    let file = kept.join(STOP_RECORD);
    let _ = std::fs::remove_file(&file);
    let Ok(status) = read_status(turn).await else {
        return;
    };
    if status.in_progress != Some(OpKind::Rebase) {
        return;
    }
    let (Some((_, line)), Some(head)) = (current_line(&rebase.join("done")), head_id(repo)) else {
        return;
    };
    // `MERGE_MSG` is read here only, at the moment of the stop: a later reset or stash
    // removes it, but cannot have happened yet.
    let merge_msg = repo.git_dir().join("MERGE_MSG").exists();
    let kind = if !status.conflicted.is_empty() {
        "conflict"
    } else if refused_now(repo, &rebase, line, head, merge_msg) {
        "refused"
    } else if merge_msg {
        // Git left the pending commit's message and made no commit: rerere resolved the
        // conflict and staged it, or the commit failed without a conflict.
        "conflict"
    } else {
        "other"
    };
    let _ = platform::write_private_file(&file, format!("{kind} {line} {head}\n").as_bytes());
}

/// Whether the stop of `line`, with nothing conflicted, is a refused message: the line
/// carries a typed or joined message (the app's file for it), Git did not put the line back
/// to run again (an untracked file in the way, say), and HEAD (`head`) is the commit Git
/// made for it before the amend: the line's own commit (Git fast-forwarded it), or, when
/// Git left no `MERGE_MSG` (`merge_msg`: a commit Git made removes it), one with its
/// message and author. With `MERGE_MSG` there Git made no commit, and HEAD is the commit
/// before, which may share the line's message and author.
fn refused_now(
    repo: &Repo,
    rebase: &Path,
    line: ObjectId,
    head: ObjectId,
    merge_msg: bool,
) -> bool {
    if !kept_dir(rebase).join(line.to_string()).is_file() || rescheduled(rebase, line) {
        return false;
    }
    if head == line {
        return true;
    }
    if merge_msg {
        return false;
    }
    let Ok(gix) = repo.gix_for_read() else {
        return false;
    };
    let (Ok(made), Ok(own)) = (gix.find_commit(head), gix.find_commit(line)) else {
        return false;
    };
    made.message_raw_sloppy() == own.message_raw_sloppy()
        && matches!((made.author(), own.author()), (Ok(a), Ok(b)) if a == b)
}

/// Whether Git put `line` back at the top of its todo list to run it again.
fn rescheduled(rebase: &Path, line: ObjectId) -> bool {
    let Ok(todo) = std::fs::read_to_string(rebase.join("git-rebase-todo")) else {
        return false;
    };
    let first = todo
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'));
    first.and_then(|l| l.split_whitespace().nth(1)) == Some(line.to_string().as_str())
}

/// Whether a skip of the stopped commit of a rebase the app started drops commits joined
/// into it with it: Git has not made the commit ([`Stop::Unmade`]; a commit made already
/// stays, and Git folds the joined ones into it) and Git's todo list goes on with `fixup`
/// lines (and `drop` lines between them) right after a stop at a `pick` or `reword`. A
/// continue drops them too when nothing is staged.
pub(crate) fn joined_after_stop(repo: &Repo) -> bool {
    joined_after(repo, stop(repo))
}

/// [`joined_after_stop`], given the [`Stop`] already read.
pub(crate) fn joined_after(repo: &Repo, stop: Stop) -> bool {
    stop == Stop::Unmade
        && !joined_lines(&repo.git_dir().join("rebase-merge"))
            .unwrap_or_default()
            .is_empty()
}

/// The command that gives the commit a rebase the app started stopped at its typed
/// message, when a hook or signing refused it ([`Stop::MessageRefused`]): `git commit
/// --amend` with the app's message file, hooks and signing running as at the stop, the
/// message's bytes kept as they are; `None` at any other stop. Exit code 1 (a hook's
/// refusal) is accepted, for the caller to tell.
pub(crate) fn amend_refused_message(repo: &Repo) -> Option<GitCmd> {
    if stop(repo) != Stop::MessageRefused {
        return None;
    }
    let rebase = repo.git_dir().join("rebase-merge");
    let (_, id) = current_line(&rebase.join("done"))?;
    let file = kept_dir(&rebase).join(id.to_string());
    let file = file.to_str()?.to_string();
    // `--only` with no path: the message only; what the person staged stays staged.
    let mut cmd = GitCmd::new(["commit", "--amend", "--only", "--allow-empty", "-F"]);
    cmd.args.push(file);
    cmd.config = steering_config();
    cmd.hide_subjects = true;
    cmd.ok_codes = vec![0, 1];
    Some(cmd)
}

/// The indexes, in Git's todo list, of the `fixup` lines joined into the stopped commit.
fn joined_lines(rebase: &Path) -> Option<Vec<usize>> {
    let (command, _) = current_line(&rebase.join("done"))?;
    if !matches!(command.as_str(), "pick" | "p" | "reword" | "r") {
        return Some(Vec::new());
    }
    let todo = std::fs::read_to_string(rebase.join("git-rebase-todo")).ok()?;
    let mut joined = Vec::new();
    for (i, line) in todo.lines().enumerate() {
        let word = line.split_whitespace().next().unwrap_or("");
        match word {
            "" => {}
            w if w.starts_with('#') => {}
            "drop" | "d" => {}
            "fixup" | "f" | "squash" | "s" => joined.push(i),
            _ => break,
        }
    }
    Some(joined)
}

/// Turns the `fixup` lines joined into the stopped commit into `drop` lines; returns the
/// list as it was.
fn drop_joined_after_stop(git_dir: &Path) -> Option<TodoBefore> {
    let rebase = git_dir.join("rebase-merge");
    let joined = joined_lines(&rebase).filter(|j| !j.is_empty())?;
    let path = rebase.join("git-rebase-todo");
    let todo = std::fs::read_to_string(&path).ok()?;
    let mut text = String::with_capacity(todo.len());
    for (i, line) in todo.split_inclusive('\n').enumerate() {
        if joined.contains(&i) {
            let rest = line
                .trim_start()
                .split_once(char::is_whitespace)
                .map_or("\n", |(_, r)| r);
            let rest = rest.trim_start_matches([' ', '\t']);
            // `fixup -C id` or `fixup -c id`: the option goes too.
            let rest = match rest.split_once(' ') {
                Some((opt, id)) if opt == "-C" || opt == "-c" => id,
                _ => rest,
            };
            text.push_str("drop ");
            text.push_str(rest);
        } else {
            text.push_str(line);
        }
    }
    std::fs::write(&path, &text).ok()?;
    Some(TodoBefore {
        path,
        before: todo,
        written: text,
    })
}

/// The command word and id of the last line of Git's `done` file: the command the rebase
/// stopped at.
fn current_line(done: &Path) -> Option<(String, ObjectId)> {
    let text = std::fs::read_to_string(done).ok()?;
    let line = text.lines().rev().find(|l| !l.trim().is_empty())?;
    let mut words = line.split_whitespace();
    let command = words.next()?.to_string();
    let id = words.next()?;
    let id = ObjectId::from_hex(id.as_bytes()).ok()?;
    Some((command, id))
}

/// A message file written for one continue or skip, removed when dropped.
pub(crate) struct MessageFile(PathBuf);

impl Drop for MessageFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The interface (`src/features/actions/pairActions.ts`) knows that an
    /// operation is still in progress by the END of the core's sentence. Every sentence
    /// that can reach that notice must end exactly so; reword the start only.
    #[test]
    fn every_still_in_progress_sentence_ends_as_the_interface_reads_it() {
        const ENDING: &str = "still in progress: continue or abort it.";
        let wrapped = crate::write::history_ops::still_in_progress(
            crate::CoreError::new(crate::ErrorKind::GitFailed, "Git could not apply it."),
            OpKind::Rebase,
        );
        for sentence in [wrapped.message.as_str(), STOPPED, NOT_APPLIED] {
            assert!(sentence.ends_with(ENDING), "{sentence}");
        }
    }

    #[test]
    fn the_editor_commands_hold_no_path_but_the_programs_quoted() {
        assert_eq!(sequence_editor(), "'/bin/cp' -- \"$PERSEUS_REBASE_TODO\"");
        let editor = message_editor();
        assert!(editor.contains("'/usr/bin/sed' -n"));
        assert!(editor.contains("'/bin/cat' -- \"$PERSEUS_REBASE_MESSAGES/$i\""));
        assert!(!editor.contains(".git"));
    }

    /// A Git folder with a stopped rebase the app started: stopped at a `pick` with one
    /// `fixup` joined into it.
    fn stopped() -> (tempfile::TempDir, PathBuf, String) {
        let dir = tempfile::tempdir().unwrap();
        let git = dir.path().to_path_buf();
        let rebase = git.join("rebase-merge");
        std::fs::create_dir_all(rebase.join(KEPT)).unwrap();
        std::fs::write(rebase.join("done"), format!("pick {}\n", "a".repeat(40))).unwrap();
        let todo = format!("fixup {}\npick {}\n", "b".repeat(40), "c".repeat(40));
        std::fs::write(rebase.join("git-rebase-todo"), &todo).unwrap();
        (dir, git, todo)
    }

    #[test]
    fn the_drops_stay_only_when_the_command_ran() {
        let read =
            |git: &Path| std::fs::read_to_string(git.join("rebase-merge/git-rebase-todo")).unwrap();
        let dropped = format!("drop {}\npick {}\n", "b".repeat(40), "c".repeat(40));
        // It failed: the list is as it was.
        let (_dir, git, todo) = stopped();
        let mut finish = Finishing {
            message: None,
            todo: drop_joined_after_stop(&git),
            steered: false,
            done_before: None,
        };
        assert_eq!(read(&git), dropped);
        finish.settle(false);
        assert_eq!(read(&git), todo);
        // It ran: the drops stay.
        let (_dir, git, _) = stopped();
        let mut finish = Finishing {
            message: None,
            todo: drop_joined_after_stop(&git),
            steered: false,
            done_before: None,
        };
        finish.settle(true);
        assert_eq!(read(&git), dropped);
        // It failed after Git changed the list: Git's list stays.
        let (_dir, git, _) = stopped();
        let mut finish = Finishing {
            message: None,
            todo: drop_joined_after_stop(&git),
            steered: false,
            done_before: None,
        };
        std::fs::write(git.join("rebase-merge/git-rebase-todo"), "pick x\n").unwrap();
        finish.settle(false);
        assert_eq!(read(&git), "pick x\n");
    }

    #[test]
    fn a_steered_failure_is_told_in_the_apps_words() {
        let git = |message: &str| {
            Err(CoreError {
                kind: ErrorKind::GitFailed,
                message: message.into(),
                detail: None,
                log_entry: None,
                access: None,
            })
        };
        let message = |o: Result<OpOutcome>| o.unwrap_err().message;
        let typed = "git rebase failed: error: could not apply 1a... Typed";
        assert_eq!(
            message(in_own_words(git(typed), After::Conflicted)),
            NOT_APPLIED
        );
        assert_eq!(message(in_own_words(git(typed), After::Stopped)), STOPPED);
        assert_eq!(message(in_own_words(git(typed), After::Ended)), FAILED);
        let lock = "Git could not lock the index: the file index.lock exists.";
        assert_eq!(message(in_own_words(git(lock), After::Stopped)), lock);
        let own = Err(refused("Own words."));
        assert_eq!(message(in_own_words(own, After::Ended)), "Own words.");
    }

    #[test]
    fn a_prepared_message_loses_only_the_conflict_list_git_added() {
        assert_eq!(
            without_conflict_list(b"two  \n# kept\n\n# Conflicts:\n#\ta\n#\tb c\n"),
            Some(&b"two  \n# kept\n"[..])
        );
        assert_eq!(
            without_conflict_list(b"two\n\n; Conflicts:\n;\ta\n"),
            Some(&b"two\n"[..])
        );
        assert_eq!(without_conflict_list(b"two\n# Conflicts:\n#\ta\n"), None);
        assert_eq!(without_conflict_list(b"two\n"), None);
        assert_eq!(
            latin1_where_not_utf8(b"\xe9t\xc3\xa9"),
            "\u{e9}t\u{e9}".as_bytes()
        );
    }

    #[test]
    fn a_line_debug_print_holds_no_message() {
        let line = RebaseLine {
            id: "a".repeat(40),
            action: RebaseAction::Reword,
            message: Some("secret words".into()),
        };
        assert!(!format!("{line:?}").contains("secret"));
    }
}

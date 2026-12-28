//! The kinds that need both references and files: reset mixed and hard, apply and pop
//! stash. Their undo is composed of the actions `refs.rs` and `files.rs` build, each with
//! its own check, in the order each planner below gives; the one action of its own is the
//! restore of the tracked files an apply or pop changed, checked with
//! [`files::paths_as_left`].
//!
//! Planners read only the two records, plus HEAD's tree before an apply or pop (one tree
//! lookup per changed tracked path); everything else is in the actions' checks.

use std::collections::BTreeSet;

use gix::ObjectId;
use gix::object::tree::EntryKind;

use crate::steps::engine::{Action, ActionRun, PlanCtx, Planned, Refusal};
use crate::steps::files::{self, PathState, SavedKind};
use crate::steps::record::HeadRecord;
use crate::steps::spec::StepArgs;
use crate::steps::{CannotUndo, StepKind, UndoLine, refs};

/// The stash's reference.
const STASH: &str = "refs/stash";

/// The undo of a reset (mixed, hard), apply or pop step.
pub(crate) fn plan(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    match ctx.spec.kind {
        StepKind::ResetMixed => undo_reset_mixed(ctx),
        StepKind::ResetHard => undo_reset_hard(ctx),
        StepKind::StashApply | StepKind::StashPop => undo_apply(ctx),
        _ => Err(Refusal::Cannot(CannotUndo::NotSupported)),
    }
}

/// Reset mixed: the branch back with `update-ref`, then the staging area.
fn undo_reset_mixed(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    Ok(Planned {
        lines: vec![refs::moved_line(ctx), files::staging_line()],
        actions: vec![refs::move_head_back(ctx)?, files::put_index_back(ctx)?],
        notes: files::notes(ctx),
        commit_message: None,
    })
}

/// Reset hard: the branch and its files back with `reset --keep`, then the staging area,
/// then removal of what Git wrote where no file was before the step (a deleted tracked
/// file `reset --keep` checks out again, a file where the person's folder was), then the
/// saved content, then removal of what the reset brought back where nothing was.
fn undo_reset_hard(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    if !ctx.after.files.rewritten.is_empty() {
        return undo_stopped_reset_hard(ctx);
    }
    let mut actions = vec![
        refs::reset_keep_back(ctx)?,
        files::put_index_back_after_git(ctx)?,
    ];
    actions.extend(files::remove_left_by_git(ctx)?);
    actions.extend(files::write_content_back(ctx)?);
    actions.extend(files::remove_created(ctx)?);
    let mut lines = vec![refs::moved_line(ctx), files::staging_line()];
    lines.extend(files::content_line(ctx));
    lines.extend(files::created_line(ctx, "reset"));
    Ok(Planned {
        lines,
        actions,
        notes: files::notes(ctx),
        commit_message: None,
    })
}

/// A hard reset Git stopped part-way, HEAD not moved: the staging area, then the tracked
/// files it rewrote restored from it with `git restore --worktree` (they were as HEAD has
/// them before the step), then the saved content, then removal of what it created where
/// nothing was.
fn undo_stopped_reset_hard(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let rewritten = &ctx.after.files.rewritten;
    if ctx.before.head != ctx.after.head {
        return Err(Refusal::Cannot(CannotUndo::NotSupported));
    }
    if ctx
        .after
        .files
        .left_as
        .iter()
        .any(|(path, _)| rewritten.contains(path))
    {
        // `git restore` would remove that folder with whatever is in it now.
        return Err(Refusal::Cannot(CannotUndo::NotSupported));
    }
    let mut actions = vec![files::put_index_back(ctx)?, restore(ctx, rewritten)];
    actions.extend(files::write_content_back(ctx)?);
    actions.extend(files::remove_created(ctx)?);
    let mut lines = vec![UndoLine {
        text: format!(
            "Puts back the {} the stopped reset changed:",
            files_word(rewritten.len())
        ),
        paths: rewritten.clone(),
    }];
    lines.push(files::staging_line());
    lines.extend(files::content_line(ctx));
    lines.extend(files::created_line(ctx, "reset"));
    Ok(Planned {
        lines,
        actions,
        notes: files::notes(ctx),
        commit_message: None,
    })
}

/// Apply, pop: the staging area, then the tracked files the step changed restored from it
/// with `git restore --worktree` (literal paths, from standard input), then removal of the
/// files it created; for a pop whose entry is gone, the entry stored again.
fn undo_apply(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let restored = to_restore(ctx)?;
    let created = created(ctx);
    let mut actions = vec![files::put_index_back(ctx)?];
    if !restored.is_empty() {
        actions.push(restore(ctx, &restored));
    }
    actions.extend(files::remove_created(ctx)?);

    let mut lines = Vec::new();
    let changed: Vec<String> = restored
        .iter()
        .chain(&created)
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    if !changed.is_empty() {
        lines.push(UndoLine {
            text: format!(
                "Puts back the {} the stash changed:",
                files_word(changed.len())
            ),
            paths: changed,
        });
    }
    lines.push(files::staging_line());

    let mut notes = files::notes(ctx);
    if ctx.spec.kind == StepKind::StashPop
        && let Some((commit, message)) = dropped(ctx)
    {
        actions.push(refs::stash_store(
            commit,
            &message,
            ctx.after.refs.value(STASH),
        ));
        // `git stash store` puts the entry back at the top of the list.
        let text = match ctx.spec.args {
            StepArgs::Stash { index: 0, .. } => format!("Brings back the stash “{message}”."),
            _ => format!("Brings back the stash “{message}”, as stash@{{0}}."),
        };
        lines.push(UndoLine {
            text,
            paths: Vec::new(),
        });
        notes.push(format!("stash: {commit} {message}"));
    }
    Ok(Planned {
        lines,
        actions,
        notes,
        commit_message: None,
    })
}

/// `1 file`, `3 files`.
fn files_word(n: usize) -> String {
    match n {
        1 => "1 file".into(),
        n => format!("{n} files"),
    }
}

/// The entry a pop dropped (commit, message): the before list's entry at the step's
/// index, when the after list holds that commit fewer times (a pop that conflicts keeps
/// it).
fn dropped(ctx: &PlanCtx<'_>) -> Option<(ObjectId, String)> {
    let StepArgs::Stash { index, .. } = &ctx.spec.args else {
        return None;
    };
    let (commit, message) = ctx
        .before
        .refs
        .stash
        .get(usize::try_from(*index).ok()?)?
        .clone();
    let count = |list: &[(ObjectId, String)]| list.iter().filter(|(id, _)| *id == commit).count();
    (count(&ctx.after.refs.stash) < count(&ctx.before.refs.stash)).then_some((commit, message))
}

/// The paths the step created: saved absent before, present after.
fn created(ctx: &PlanCtx<'_>) -> Vec<String> {
    ctx.before
        .files
        .content
        .iter()
        .filter(|saved| saved.was == PathState::Absent)
        .filter(|saved| {
            ctx.after.files.paths.iter().any(|(path, state)| {
                *path == saved.path && matches!(state, PathState::Present { .. })
            })
        })
        .map(|saved| saved.path.clone())
        .collect()
}

/// The tracked paths (in the index before the step) whose state after the step differs
/// from their index entry, which is the entry of HEAD's tree before the step: the step was
/// recorded only from a tree with no staged or unstaged change. A gitlink is left alone,
/// as Git leaves it.
///
/// A path the step left as a folder, beneath a file or as something else is refused:
/// `git restore` would remove that folder with whatever is in it now, or the file above
/// the path.
fn to_restore(ctx: &PlanCtx<'_>) -> std::result::Result<Vec<String>, Refusal> {
    let tracked = &ctx.after.files.tracked_before;
    if tracked.is_empty() {
        return Ok(Vec::new());
    }
    let (HeadRecord::Branch { id, .. } | HeadRecord::Detached(id)) = &ctx.before.head else {
        // An unborn branch has no tree, and a clean one no index entry.
        return Err(Refusal::Cannot(CannotUndo::NotSupported));
    };
    let unreadable = |e: &dyn std::fmt::Display| {
        Refusal::Failed(crate::read::read_error("Could not read the repository.", e))
    };
    let gix = ctx.repo.gix_for_read().map_err(Refusal::Failed)?;
    let Some(commit) = gix.try_find_object(*id).map_err(|e| unreadable(&e))? else {
        return Err(Refusal::Cannot(CannotUndo::DataGone));
    };
    let tree = commit
        .try_into_commit()
        .map_err(|e| unreadable(&e))?
        .tree()
        .map_err(|e| unreadable(&e))?;
    let mut out = Vec::new();
    for path in tracked {
        let entry = tree
            .lookup_entry_by_path(path)
            .map_err(|e| unreadable(&e))?
            .map(|e| (e.mode().kind(), e.object_id()));
        if matches!(entry, Some((EntryKind::Commit, _))) {
            continue;
        }
        let after = ctx
            .after
            .files
            .paths
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, state)| *state);
        let same = match (after, entry) {
            (Some(PathState::Present { kind, id }), Some((mode, oid))) => {
                id == oid
                    && matches!(
                        (kind, mode),
                        (SavedKind::File, EntryKind::Blob)
                            | (SavedKind::Executable, EntryKind::BlobExecutable)
                            | (SavedKind::Link, EntryKind::Link)
                    )
            }
            _ => false,
        };
        if same {
            continue;
        }
        if ctx.after.files.left_as.iter().any(|(p, _)| p == path) {
            return Err(Refusal::Cannot(CannotUndo::NotSupported));
        }
        out.push(path.clone());
    }
    Ok(out)
}

/// `git restore --worktree --no-recurse-submodules --pathspec-from-file=- --pathspec-file-nul
/// --` with `paths`,
/// NUL-separated, on standard input and every pathspec literal; checked: each path is as
/// the step left it.
fn restore(ctx: &PlanCtx<'_>, paths: &[String]) -> Action {
    let (check, guard) = files::paths_as_left(ctx, paths);
    let late = files::paths_late(ctx, paths);
    let mut stdin = Vec::new();
    for path in paths {
        stdin.extend_from_slice(path.as_bytes());
        stdin.push(0);
    }
    Action {
        run: ActionRun::Git {
            args: [
                "restore",
                "--worktree",
                "--no-recurse-submodules",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
                "--",
            ]
            .map(String::from)
            .to_vec(),
            stdin: Some(stdin),
            literal: true,
            logged_as: None,
        },
        check,
        guard,
        late: Some(late),
    }
}

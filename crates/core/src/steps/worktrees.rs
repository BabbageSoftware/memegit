//! The undo of adding and removing a worktree.
//!
//! Undo of an add removes the worktree (without force: Git refuses one with changes), and
//! the branch when the step made it, once the worktree is clean and its HEAD is still
//! where the step left it. Undo of a removal brings the branch back at its commit with
//! its settings (when the step deleted it) and adds the worktree again at the same
//! folder; the files that were not committed there do not come back.

use std::path::Path;
use std::sync::Arc;

use gix::ObjectId;

use crate::Repo;
use crate::read::worktrees;
use crate::steps::engine::{PlanCtx, Planned, Refusal};
use crate::steps::refs::{
    Shared, WorktreeRecord, action, all, current_status, data, failed, git, line,
    no_branch_settings, not_supported, nothing_to_check, planned, ref_at, short,
};
use crate::steps::spec::StepArgs;
use crate::write::preview::PreviewKey;

/// The worktree listed at `path`, byte for byte, as a step records it.
pub(crate) fn listed(gix: &gix::Repository, path: &str) -> Option<WorktreeRecord> {
    worktrees::list(gix)
        .into_iter()
        .find(|w| w.path == path)
        .map(|w| WorktreeRecord {
            head: w
                .head
                .as_deref()
                .and_then(|h| ObjectId::from_hex(h.as_bytes()).ok()),
            branch: w.branch,
            locked: w.locked,
        })
}

/// The worktree at `path` is listed, unlocked, with `branch` checked out at `head`.
fn worktree_as_left(path: String, branch: Option<String>, head: ObjectId) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let Some(now) = listed(&gix, &path) else {
            return Err(Refusal::Moved(format!(
                "There is no worktree at {path} now."
            )));
        };
        if now.locked {
            return Err(Refusal::Moved(format!(
                "The worktree at {path} is locked now."
            )));
        }
        if now.branch != branch || now.head != Some(head) {
            return Err(Refusal::Moved(format!(
                "The worktree at {path} has moved since this step."
            )));
        }
        Ok(())
    })
}

/// The worktree at `path` has no uncommitted changes.
fn worktree_clean(path: String) -> Shared {
    Arc::new(move |_: &Repo| {
        let other = Repo::open(Path::new(&path)).map_err(failed)?;
        let status = current_status(&other)?;
        if status.staged.is_empty() && status.unstaged.is_empty() && status.conflicted.is_empty() {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "The worktree at {path} has changes that are not committed; undo would lose them."
        )))
    })
}

/// No worktree is listed at `path`, and nothing but an empty folder is there.
fn folder_free(path: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        let folder = Path::new(&path);
        let empty_or_absent = match folder.symlink_metadata() {
            Err(_) => true,
            Ok(meta) => {
                meta.is_dir() && std::fs::read_dir(folder).is_ok_and(|mut e| e.next().is_none())
            }
        };
        if listed(&gix, &path).is_none() && empty_or_absent {
            return Ok(());
        }
        Err(Refusal::Moved(format!(
            "{path} is in use now; the worktree cannot be added there again."
        )))
    })
}

/// Branch `name` is checked out in no worktree.
fn checked_out_nowhere(name: String) -> Shared {
    Arc::new(move |repo: &Repo| {
        let gix = repo.gix_for_read().map_err(failed)?;
        match worktrees::list(&gix)
            .into_iter()
            .find(|w| w.branch.as_deref() == Some(name.as_str()))
        {
            None => Ok(()),
            Some(w) => Err(Refusal::Moved(format!(
                "{name} is checked out in the worktree at {} now.",
                w.path
            ))),
        }
    })
}

/// Add worktree: `git worktree remove` (never forced), then the branch the step made.
pub(super) fn undo_add(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::WorktreeAdd {
        folder,
        branch,
        created,
    } = &ctx.spec.args
    else {
        return not_supported();
    };
    let Some(WorktreeRecord {
        head: Some(head), ..
    }) = &ctx.after.refs.worktree
    else {
        return not_supported();
    };
    let full = format!("refs/heads/{branch}");
    let checks = all(vec![
        ref_at(full.clone(), ctx.after.refs.value(&full)),
        worktree_as_left(folder.clone(), Some(branch.clone()), *head),
        worktree_clean(folder.clone()),
    ]);
    let mut actions = vec![action(
        git(
            PreviewKey::WorktreeRemove,
            &["worktree", "remove", "--", folder],
        ),
        checks,
    )];
    // Ignored files are not refused by `git worktree remove`: they go with the folder.
    let mut lines = vec![line(format!(
        "Removes the worktree at {folder}, with everything in it."
    ))];
    if *created {
        actions.push(action(
            git(
                PreviewKey::BranchDeleteForce,
                &["branch", "-D", "--end-of-options", branch],
            ),
            nothing_to_check(),
        ));
        lines.push(line(format!("Deletes the branch {branch}.")));
    }
    Ok(planned(lines, actions))
}

/// Remove worktree: the branch again at its commit with its settings (when the step
/// deleted it), then `git worktree add` at the same folder.
pub(super) fn undo_remove(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal> {
    let StepArgs::WorktreeRemove {
        path,
        branch,
        delete_branch,
        changed,
        submodules,
    } = &ctx.spec.args
    else {
        return not_supported();
    };
    let Some(WorktreeRecord {
        head: Some(head), ..
    }) = &ctx.before.refs.worktree
    else {
        return not_supported();
    };
    let head = *head;
    let mut actions = Vec::new();
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    let mut add_checks = vec![folder_free(path.clone()), data(vec![head])];
    match branch {
        Some(name) if *delete_branch => {
            let full = format!("refs/heads/{name}");
            let Some(id) = ctx.before.refs.value(&full) else {
                return not_supported();
            };
            let mut checks = vec![ref_at(full, None), data(vec![id])];
            if !ctx.before.refs.branch_config.is_empty() {
                checks.push(no_branch_settings(name.clone()));
            }
            actions.push(action(
                git(
                    PreviewKey::BranchCreate,
                    &["branch", "--end-of-options", name, &id.to_string()],
                ),
                all(checks),
            ));
            for (key, value) in &ctx.before.refs.branch_config {
                // A setting written without a value means `true`.
                let value = value.as_deref().unwrap_or("true");
                actions.push(action(
                    git(PreviewKey::UndoConfigAdd, &["config", "--add", key, value]),
                    nothing_to_check(),
                ));
            }
            notes.push(format!("branch {name}: {id}"));
            lines.push(line(format!(
                "Brings back the branch {name} at {}, with its settings.",
                short(&id)
            )));
        }
        Some(name) => {
            let full = format!("refs/heads/{name}");
            add_checks.push(ref_at(full.clone(), ctx.before.refs.value(&full)));
            add_checks.push(checked_out_nowhere(name.clone()));
        }
        None => notes.push(format!("worktree {path}: {head}")),
    }
    let add = match branch {
        Some(name) => git(
            PreviewKey::WorktreeAdd,
            &["worktree", "add", "--", path, name],
        ),
        None => git(
            PreviewKey::UndoWorktreeAddDetach,
            &["worktree", "add", "--detach", "--", path, &head.to_string()],
        ),
    };
    // The add's checks run with every other check, before the first action.
    actions.push(action(add, all(add_checks)));
    lines.push(line(format!("Adds the worktree at {path} again.")));
    if *changed > 0 {
        lines.push(line(
            "Files that were not committed in it do not come back.",
        ));
    }
    match *submodules {
        0 => {}
        1 => lines.push(line("1 submodule checked out in it does not come back.")),
        n => lines.push(line(format!(
            "{n} submodules checked out in it do not come back."
        ))),
    }
    Ok(Planned {
        notes,
        ..planned(lines, actions)
    })
}

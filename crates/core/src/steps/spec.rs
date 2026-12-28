//! What a step is a call of: its kind and arguments, the title made from them, and which
//! public write method files which kinds.

use crate::read::status::OpKind;
use crate::steps::StepKind;
use crate::steps::record::HeadRecord;
use crate::write::history_ops::op_name;
use crate::write::preview::{OPERATIONS, PreviewKey};
use crate::write::worktree_ops::folder_name;

/// One call of a write method: what kind of step it is and what it was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StepSpec {
    /// The kind of step: picks its recorders, its planner and its title.
    pub kind: StepKind,
    /// What the call was asked to do, as the step keeps it: a remote's, tag's or remote
    /// branch's name only when it passes its name rule (else empty), an address only when
    /// the address gate accepted it. Each variant says what it keeps.
    pub args: StepArgs,
}

/// The arguments a step's title, records and undo need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StepArgs {
    /// Nothing the title, records or undo need.
    None,
    /// Stage, unstage, discard: the paths as given (a folder entry ends in `/`).
    Paths(Vec<String>),
    /// Stage or unstage lines, take a side, mark resolved: one path.
    Path(String),
    /// A commit's or amend's message, or a stash's.
    Message(String),
    /// A branch created.
    Create {
        /// The new branch's name, as given.
        name: String,
        /// What it starts at, as given.
        start: String,
        /// HEAD is switched to it too: its undo then switches back first, and needs HEAD
        /// where the step left it.
        checkout: bool,
    },
    /// A switch to a branch.
    Switch {
        /// The branch's name, as given.
        name: String,
    },
    /// A commit id: cherry-pick, revert, check out.
    Commit(String),
    /// A local branch renamed.
    Rename {
        /// Its name before, as given.
        old: String,
        /// Its new name, as given.
        new: String,
    },
    /// A local branch deleted.
    Delete {
        /// Its name, as given.
        name: String,
        /// Deleted even when not merged (`git branch -D`).
        force: bool,
    },
    /// What a merge merges or a rebase rebases onto, as given.
    Rev(String),
    /// An interactive rebase of this many commits.
    RebaseInteractive {
        /// How many commits.
        count: u32,
    },
    /// A cherry-pick of a run of this many commits.
    CherryPickRun {
        /// How many commits.
        count: u32,
    },
    /// A reset of HEAD's branch.
    Reset {
        /// The target commit, as given.
        oid: String,
    },
    /// An apply, pop or drop of one stash entry.
    Stash {
        /// The entry's place in the list when the write was asked for (`stash@{index}`).
        index: u32,
        /// The entry's commit id, as given; the records read the stash's paths from it.
        oid: String,
    },
    /// An undo.
    Undo {
        /// The number of the step it undoes.
        step: u32,
        /// It finishes a partly undone step: set by the wrapper inside the write turn, from
        /// the timeline as it is there, never from the interface.
        finish: bool,
    },
    /// A remote's name and the address it is added with, as checked.
    RemoteAdd {
        /// The new remote's name; empty when outside the remote-name rule.
        name: String,
        /// The address only when the address gate accepted it (`GithubRemote::parse`),
        /// which holds no password or token; empty when refused.
        url: String,
    },
    /// A fetch of every remote (`fetch_all`), one run per remote.
    FetchAll,
    /// The remote made active, as given; empty when outside the remote-name rule.
    RemoteSetActive {
        /// The remote's name, or empty.
        name: String,
    },
    /// A remote renamed: its name and the new one, as given; each empty when outside the
    /// remote-name rule.
    RemoteRename {
        /// The remote's name before, or empty.
        old: String,
        /// Its new name, or empty.
        new: String,
    },
    /// The remote whose address is changed, that is removed, or that is fetched alone
    /// (`fetch_remote`), as given; empty when outside the remote-name rule. Never an
    /// address: an address is not kept in a step.
    Remote {
        /// The remote's name, or empty.
        name: String,
    },
    /// A new worktree's folder (resolved, as listed once added), its branch, and whether
    /// the step makes that branch.
    WorktreeAdd {
        /// The worktree's folder, resolved, as listed once added.
        folder: String,
        /// The branch checked out there.
        branch: String,
        /// The step makes that branch: its undo deletes it too.
        created: bool,
    },
    /// The linked worktree removed, as listed; its branch then, whether the step deletes
    /// it, and how many uncommitted files and checked-out submodules the confirmation
    /// named (lost for good).
    WorktreeRemove {
        /// The worktree's folder, as listed.
        path: String,
        /// The branch checked out there, if one was.
        branch: Option<String>,
        /// The step deletes that branch too.
        delete_branch: bool,
        /// How many uncommitted files the confirmation named.
        changed: u32,
        /// How many checked-out submodules the confirmation named.
        submodules: u32,
    },
    /// The branch a push or a pull of a named branch acts on, as given; empty when there
    /// was no such branch when the step started.
    Branch(String),
    /// An annotated tag: its name, as given, empty when it is not a tag name (see
    /// [`is_tag_name`](crate::is_tag_name)); and what it tags, as given.
    Tag {
        /// The tag's name, or empty.
        name: String,
        /// What it tags, as given.
        target: String,
    },
    /// A push of one tag: its name, as given; empty when it is not a tag name.
    PushTag {
        /// The tag's name, or empty.
        name: String,
    },
    /// A fetch of a pull request's head into `pr/NUMBER` (`pr_fetch`).
    PullHead {
        /// The pull request's number.
        number: u32,
    },
    /// A pull request merged on GitHub: its number and its base, empty when the list did
    /// not keep one. Never its title.
    PullMerge {
        /// The pull request's number.
        number: u32,
        /// Its base branch, or empty.
        base: String,
    },
    /// A branch deleted on a remote: the remote, empty when outside the remote-name rule,
    /// and the branch's name there, empty when not a branch name.
    RemoteBranch {
        /// The remote's name, or empty.
        remote: String,
        /// The branch's name on the remote, or empty.
        name: String,
    },
    /// An upstream set: the local branch, empty when there was no such branch when the
    /// step started; the remote, empty when outside the remote-name rule; and the branch on
    /// it, empty when not a branch name.
    Upstream {
        /// The local branch, or empty.
        branch: String,
        /// The remote's name, or empty.
        remote: String,
        /// The branch on the remote, or empty.
        name: String,
    },
}

/// The step's title. `head`: where HEAD was when the step started; `op`: the operation in
/// progress then; `undone`: for an undo, the title of the step it undoes.
pub(crate) fn title(
    spec: &StepSpec,
    head: &HeadRecord,
    op: Option<OpKind>,
    undone: Option<&str>,
) -> String {
    use StepKind as K;
    let b = head.branch_or_head();
    let path = || match &spec.args {
        StepArgs::Path(p) => p.as_str(),
        _ => "",
    };
    let paths = || match &spec.args {
        StepArgs::Paths(p) if p.len() == 1 => p[0].clone(),
        StepArgs::Paths(p) => format!("{} files", p.len()),
        _ => String::new(),
    };
    let text = |args: &StepArgs| match args {
        StepArgs::Message(m) | StepArgs::Commit(m) | StepArgs::Rev(m) => m.clone(),
        StepArgs::Reset { oid } => oid.clone(),
        StepArgs::Create { name, .. }
        | StepArgs::Switch { name }
        | StepArgs::Delete { name, .. } => name.clone(),
        _ => String::new(),
    };
    let op = op.map_or("operation", op_name);
    let reset = |mode: &str| format!("Reset {b} to {} ({mode})", rev(&text(&spec.args)));
    match spec.kind {
        K::Stage => format!("Stage {}", paths()),
        K::Unstage => format!("Unstage {}", paths()),
        K::Discard => format!("Discard {}", paths()),
        K::StageLines => format!("Stage lines in {}", path()),
        K::UnstageLines => format!("Unstage lines in {}", path()),
        K::Commit => format!("Commit: {}", summary(&text(&spec.args))),
        K::Amend => format!("Amend: {}", summary(&text(&spec.args))),
        K::BranchCreate => format!("Create branch {}", text(&spec.args)),
        K::Switch => format!("Switch to {}", text(&spec.args)),
        K::CheckoutDetached => format!("Check out {}", rev(&text(&spec.args))),
        K::BranchRename => match &spec.args {
            StepArgs::Rename { old, new } => format!("Rename {old} to {new}"),
            _ => "Rename".into(),
        },
        K::BranchDelete => format!("Delete branch {}", text(&spec.args)),
        K::SetUpstream => match &spec.args {
            StepArgs::Upstream {
                branch,
                remote,
                name,
            } if !branch.is_empty() && !remote.is_empty() && !name.is_empty() => {
                format!("Set upstream of {branch} to {remote}/{name}")
            }
            _ => "Set an upstream".into(),
        },
        K::UnsetUpstream => match &spec.args {
            StepArgs::Branch(name) if !name.is_empty() => format!("Remove upstream of {name}"),
            _ => "Remove an upstream".into(),
        },
        K::Merge => format!("Merge {} into {b}", rev(&text(&spec.args))),
        K::Pull => format!("Pull {b}"),
        K::PullBranch => match &spec.args {
            StepArgs::Branch(name) if !name.is_empty() => format!("Pull {name}"),
            _ => "Pull a branch".into(),
        },
        K::Rebase => match spec.args {
            StepArgs::RebaseInteractive { count: 1 } => {
                format!("Rebase 1 commit of {b} interactively")
            }
            StepArgs::RebaseInteractive { count } => {
                format!("Rebase {count} commits of {b} interactively")
            }
            _ => format!("Rebase {b} onto {}", rev(&text(&spec.args))),
        },
        K::CherryPick => match spec.args {
            StepArgs::CherryPickRun { count } => format!("Cherry-pick {count} commits"),
            _ => format!("Cherry-pick {}", rev(&text(&spec.args))),
        },
        K::Revert => format!("Revert {}", rev(&text(&spec.args))),
        K::ResetSoft => reset("soft"),
        K::ResetMixed => reset("mixed"),
        K::ResetHard => reset("hard"),
        K::StashSave => "Stash changes".into(),
        K::StashApply => "Apply stash".into(),
        K::StashPop => "Pop stash".into(),
        K::StashDrop => "Drop stash".into(),
        K::TakeOurs => format!("Take ours: {}", path()),
        K::TakeTheirs => format!("Take theirs: {}", path()),
        K::MarkResolved => format!("Mark resolved: {}", path()),
        K::MergeTool => format!("Merge tool: {}", path()),
        K::Continue => format!("Continue the {op}"),
        K::Skip => format!("Skip this commit of the {op}"),
        K::Abort => format!("Abort the {op}"),
        K::Fetch => match &spec.args {
            StepArgs::FetchAll => "Fetch all remotes".into(),
            StepArgs::PullHead { number } => format!("Fetch #{number}"),
            StepArgs::Remote { name } if !name.is_empty() => format!("Fetch {name}"),
            StepArgs::Remote { .. } => "Fetch a remote".into(),
            _ => "Fetch".into(),
        },
        K::Push => match &spec.args {
            // A named branch: the branch pushed, not HEAD's.
            StepArgs::Branch(name) if !name.is_empty() => format!("Push {name}"),
            StepArgs::Branch(_) => "Push a branch".into(),
            // A name outside the rule is kept empty: see `RepoWriter::push_tag`.
            StepArgs::PushTag { name } if !name.is_empty() => format!("Push tag {name}"),
            StepArgs::PushTag { .. } => "Push a tag".into(),
            _ => format!("Push {b}"),
        },
        K::MatchUpstreams => match &spec.args {
            StepArgs::Remote { name } if !name.is_empty() => {
                format!("Match branches with {name} by name")
            }
            _ => "Match branches by name".into(),
        },
        K::DeleteRemoteBranch => match &spec.args {
            StepArgs::RemoteBranch { remote, name } if !remote.is_empty() && !name.is_empty() => {
                format!("Delete {remote}/{name}")
            }
            _ => "Delete a remote branch".into(),
        },
        K::RemoteAdd => match &spec.args {
            // A name outside the rule is kept empty: see `RepoWriter::remote_add`.
            StepArgs::RemoteAdd { name, .. } if !name.is_empty() => format!("Add remote {name}"),
            _ => "Add remote".into(),
        },
        K::RemoteSetActive => match &spec.args {
            // A name outside the rule is kept empty: see `RepoWriter::remote_set_active`.
            StepArgs::RemoteSetActive { name } if !name.is_empty() => {
                format!("Make {name} the active remote")
            }
            _ => "Change the active remote".into(),
        },
        K::RemoteRename => match &spec.args {
            // A name outside the rule is kept empty: see `RepoWriter::remote_rename`.
            StepArgs::RemoteRename { old, new } if !old.is_empty() && !new.is_empty() => {
                format!("Rename remote {old} to {new}")
            }
            _ => "Rename a remote".into(),
        },
        K::RemoteSetAddress => match &spec.args {
            StepArgs::Remote { name } if !name.is_empty() => format!("Change address of {name}"),
            _ => "Change a remote's address".into(),
        },
        K::RemoteRemove => match &spec.args {
            StepArgs::Remote { name } if !name.is_empty() => format!("Remove remote {name}"),
            _ => "Remove a remote".into(),
        },
        K::WorktreeAdd => match &spec.args {
            StepArgs::WorktreeAdd { folder, .. } => {
                format!("Add worktree {}", folder_name(folder))
            }
            _ => "Add worktree".into(),
        },
        K::WorktreeRemove => match &spec.args {
            StepArgs::WorktreeRemove { path, .. } => {
                format!("Remove worktree {}", folder_name(path))
            }
            _ => "Remove worktree".into(),
        },
        K::FlowSetup => "Set up git flow".into(),
        K::Tag => match &spec.args {
            // A name outside the rule is kept empty: see `RepoWriter::tag_create`.
            StepArgs::Tag { name, target } if !name.is_empty() => {
                format!("Tag {} as {name}", rev(target))
            }
            _ => "Make a tag".into(),
        },
        K::PullRequestMerge => match &spec.args {
            StepArgs::PullMerge { number, base } if !base.is_empty() => {
                format!("Merge #{number} into {base} on GitHub")
            }
            StepArgs::PullMerge { number, .. } => format!("Merge #{number} on GitHub"),
            _ => "Merge a pull request on GitHub".into(),
        },
        K::Undo => {
            let finish = matches!(spec.args, StepArgs::Undo { finish: true, .. });
            let undone = match (undone, &spec.args) {
                (Some(title), _) => title.to_string(),
                (None, StepArgs::Undo { step, .. }) => format!("step {step}"),
                (None, _) => String::new(),
            };
            if finish {
                format!("Finish undo: {undone}")
            } else {
                format!("Undo: {undone}")
            }
        }
    }
}

/// A revision as a title shows it: a branch, remote branch or tag by its short name, a
/// full commit id by its first 7 characters, anything else as given.
pub(crate) fn rev(rev: &str) -> String {
    if let Some(short) = ["refs/heads/", "refs/remotes/", "refs/tags/"]
        .iter()
        .find_map(|prefix| rev.strip_prefix(prefix))
    {
        return short.to_string();
    }
    if rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        return rev[..7].to_string();
    }
    rev.to_string()
}

/// A commit message's summary: its first line that is not blank, without `\r`.
fn summary(message: &str) -> String {
    message
        .split('\n')
        .map(|line| line.replace('\r', ""))
        .find(|line| !line.trim().is_empty())
        .unwrap_or_default()
}

/// Each public write method that is a step, with the kinds it files.
pub(crate) const STEPS: &[(&str, &[StepKind])] = &[
    ("branch_create", &[StepKind::BranchCreate]),
    ("branch_switch", &[StepKind::Switch]),
    ("remote_branch_switch", &[StepKind::Switch]),
    ("checkout_detached", &[StepKind::CheckoutDetached]),
    ("branch_rename", &[StepKind::BranchRename]),
    ("branch_delete", &[StepKind::BranchDelete]),
    ("set_upstream", &[StepKind::SetUpstream]),
    ("unset_upstream", &[StepKind::UnsetUpstream]),
    ("match_upstreams", &[StepKind::MatchUpstreams]),
    ("commit", &[StepKind::Commit, StepKind::Amend]),
    ("op_continue", &[StepKind::Continue]),
    ("op_skip", &[StepKind::Skip]),
    ("op_abort", &[StepKind::Abort]),
    ("conflict_take", &[StepKind::TakeOurs, StepKind::TakeTheirs]),
    ("conflict_mark_resolved", &[StepKind::MarkResolved]),
    ("conflict_merge_tool", &[StepKind::MergeTool]),
    ("merge", &[StepKind::Merge]),
    ("rebase", &[StepKind::Rebase]),
    ("rebase_interactive", &[StepKind::Rebase]),
    ("cherry_pick", &[StepKind::CherryPick]),
    ("cherry_pick_run", &[StepKind::CherryPick]),
    ("revert", &[StepKind::Revert]),
    (
        "reset",
        &[
            StepKind::ResetSoft,
            StepKind::ResetMixed,
            StepKind::ResetHard,
        ],
    ),
    (
        "reset_to",
        &[
            StepKind::BranchCreate,
            StepKind::StashSave,
            StepKind::ResetHard,
        ],
    ),
    ("stage", &[StepKind::Stage]),
    ("unstage", &[StepKind::Unstage]),
    ("stage_lines", &[StepKind::StageLines]),
    ("unstage_lines", &[StepKind::UnstageLines]),
    ("discard", &[StepKind::Discard]),
    ("fetch_all", &[StepKind::Fetch]),
    ("fetch_remote", &[StepKind::Fetch]),
    ("pull", &[StepKind::Pull]),
    ("pull_branch", &[StepKind::PullBranch]),
    ("push", &[StepKind::Push]),
    ("delete_remote_branch", &[StepKind::DeleteRemoteBranch]),
    ("remote_add", &[StepKind::RemoteAdd]),
    ("remote_set_active", &[StepKind::RemoteSetActive]),
    ("remote_rename", &[StepKind::RemoteRename]),
    ("remote_set_address", &[StepKind::RemoteSetAddress]),
    ("remote_remove", &[StepKind::RemoteRemove]),
    ("stash_save", &[StepKind::StashSave]),
    ("stash_apply", &[StepKind::StashApply]),
    ("stash_pop", &[StepKind::StashPop]),
    ("stash_drop", &[StepKind::StashDrop]),
    ("worktree_add", &[StepKind::WorktreeAdd]),
    ("worktree_remove", &[StepKind::WorktreeRemove]),
    ("flow_setup", &[StepKind::FlowSetup]),
    ("flow_merge", &[StepKind::Merge]),
    ("flow_delete", &[StepKind::BranchDelete]),
    ("tag_create", &[StepKind::Tag]),
    ("pr_fetch", &[StepKind::Fetch]),
    ("pr_merge_record", &[StepKind::PullRequestMerge]),
    ("push_tag", &[StepKind::Push]),
    ("undo_run", &[StepKind::Undo]),
];

/// Public write methods that are not steps: a read on the writer that takes no write turn
/// (`push_target`), the conflict editor's save (the editor has its own undo), and the
/// background fetch of auto fetch (which must never reach the timeline or the receipt).
#[cfg(any(test, feature = "test-support"))]
pub(crate) const NOT_A_STEP: &[&str] = &["push_target", "file_write", "background_fetch"];

/// Public functions in `src/write/` with no repository (a clone, and the checkout that
/// follows a clone the sign-in answered), or that write nothing (the plan of a run that
/// talks to a server): never steps.
#[cfg(any(test, feature = "test-support"))]
pub(crate) const FREE_FUNCTIONS: &[&str] =
    &["clone", "clone_with_start", "net_plan", "check_out_cloned"];

/// The names in [`STEPS`], [`NOT_A_STEP`] and [`FREE_FUNCTIONS`], for the test that
/// every public write method is one of them.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub fn step_lists() -> (Vec<&'static str>, Vec<&'static str>, Vec<&'static str>) {
    (
        STEPS.iter().map(|(name, _)| *name).collect(),
        NOT_A_STEP.to_vec(),
        FREE_FUNCTIONS.to_vec(),
    )
}

/// The preview keys of the methods that file `kind` (`fetch_all` and `fetch_remote` both
/// file a fetch): its main command is the first command that matches one of their templates.
pub(crate) fn main_keys(kind: StepKind) -> Vec<PreviewKey> {
    STEPS
        .iter()
        .filter(|(_, kinds)| kinds.contains(&kind))
        .flat_map(|(method, _)| {
            OPERATIONS
                .iter()
                .filter(move |(name, _)| name == method)
                .flat_map(|(_, keys)| keys.iter().copied())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gix::ObjectId;

    fn spec(kind: StepKind, args: StepArgs) -> StepSpec {
        StepSpec { kind, args }
    }

    fn on_main() -> HeadRecord {
        HeadRecord::Branch {
            name: "main".into(),
            id: ObjectId::null(gix::hash::Kind::Sha1),
        }
    }

    fn t(kind: StepKind, args: StepArgs) -> String {
        title(&spec(kind, args), &on_main(), None, None)
    }

    fn files(list: &[&str]) -> StepArgs {
        StepArgs::Paths(list.iter().map(|p| p.to_string()).collect())
    }

    const ID: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";

    #[test]
    fn titles_follow_the_design_table() {
        use StepKind as K;
        let path = || StepArgs::Path("src/a.ts".into());
        assert_eq!(t(K::Stage, files(&["src/a.ts"])), "Stage src/a.ts");
        assert_eq!(t(K::Stage, files(&["a", "b", "c"])), "Stage 3 files");
        assert_eq!(t(K::Unstage, files(&["a", "b", "c"])), "Unstage 3 files");
        assert_eq!(t(K::Discard, files(&["dir/"])), "Discard dir/");
        assert_eq!(t(K::Discard, files(&["a", "b", "c"])), "Discard 3 files");
        assert_eq!(t(K::StageLines, path()), "Stage lines in src/a.ts");
        assert_eq!(t(K::UnstageLines, path()), "Unstage lines in src/a.ts");
        assert_eq!(
            t(K::Commit, StepArgs::Message("\n\nfix typo\r\nbody".into())),
            "Commit: fix typo"
        );
        assert_eq!(
            t(K::Amend, StepArgs::Message("fix typo".into())),
            "Amend: fix typo"
        );
        assert_eq!(
            t(
                K::BranchCreate,
                StepArgs::Create {
                    name: "feat".into(),
                    start: "main".into(),
                    checkout: false
                }
            ),
            "Create branch feat"
        );
        assert_eq!(
            t(
                K::Switch,
                StepArgs::Switch {
                    name: "origin/x".into()
                }
            ),
            "Switch to origin/x"
        );
        assert_eq!(
            t(K::CheckoutDetached, StepArgs::Commit(ID.into())),
            "Check out a1b2c3d"
        );
        assert_eq!(
            t(
                K::BranchRename,
                StepArgs::Rename {
                    old: "feat".into(),
                    new: "feature".into()
                }
            ),
            "Rename feat to feature"
        );
        assert_eq!(
            t(
                K::BranchDelete,
                StepArgs::Delete {
                    name: "feat".into(),
                    force: true
                }
            ),
            "Delete branch feat"
        );
        assert_eq!(
            t(K::Merge, StepArgs::Rev("refs/heads/feat".into())),
            "Merge feat into main"
        );
        let detached = HeadRecord::Detached(ObjectId::null(gix::hash::Kind::Sha1));
        assert_eq!(
            title(
                &spec(K::Merge, StepArgs::Rev("refs/remotes/origin/x".into())),
                &detached,
                None,
                None
            ),
            "Merge origin/x into HEAD"
        );
        assert_eq!(t(K::Pull, StepArgs::None), "Pull main");
        assert_eq!(
            t(K::Rebase, StepArgs::Rev("feat".into())),
            "Rebase main onto feat"
        );
        assert_eq!(
            t(K::Rebase, StepArgs::RebaseInteractive { count: 4 }),
            "Rebase 4 commits of main interactively"
        );
        assert_eq!(
            t(K::Rebase, StepArgs::RebaseInteractive { count: 1 }),
            "Rebase 1 commit of main interactively"
        );
        assert_eq!(
            t(K::CherryPick, StepArgs::Commit(ID.into())),
            "Cherry-pick a1b2c3d"
        );
        assert_eq!(
            t(K::CherryPick, StepArgs::CherryPickRun { count: 4 }),
            "Cherry-pick 4 commits"
        );
        assert_eq!(t(K::Revert, StepArgs::Commit(ID.into())), "Revert a1b2c3d");
        let reset = || StepArgs::Reset { oid: ID.into() };
        assert_eq!(t(K::ResetSoft, reset()), "Reset main to a1b2c3d (soft)");
        assert_eq!(t(K::ResetMixed, reset()), "Reset main to a1b2c3d (mixed)");
        assert_eq!(t(K::ResetHard, reset()), "Reset main to a1b2c3d (hard)");
        assert_eq!(t(K::StashSave, StepArgs::None), "Stash changes");
        let stash = || StepArgs::Stash {
            index: 0,
            oid: ID.into(),
        };
        assert_eq!(t(K::StashApply, stash()), "Apply stash");
        assert_eq!(t(K::StashPop, stash()), "Pop stash");
        assert_eq!(t(K::StashDrop, stash()), "Drop stash");
        assert_eq!(t(K::TakeOurs, path()), "Take ours: src/a.ts");
        assert_eq!(t(K::TakeTheirs, path()), "Take theirs: src/a.ts");
        assert_eq!(t(K::MarkResolved, path()), "Mark resolved: src/a.ts");
        let during = |kind, op| title(&spec(kind, StepArgs::None), &on_main(), Some(op), None);
        assert_eq!(during(K::Continue, OpKind::Rebase), "Continue the rebase");
        assert_eq!(
            during(K::Skip, OpKind::CherryPick),
            "Skip this commit of the cherry-pick"
        );
        assert_eq!(during(K::Abort, OpKind::Merge), "Abort the merge");
        assert_eq!(t(K::Continue, StepArgs::None), "Continue the operation");
        assert_eq!(t(K::Fetch, StepArgs::None), "Fetch");
        assert_eq!(t(K::Fetch, StepArgs::FetchAll), "Fetch all remotes");
        assert_eq!(
            t(
                K::Fetch,
                StepArgs::Remote {
                    name: "fork".into()
                }
            ),
            "Fetch fork"
        );
        assert_eq!(
            t(
                K::DeleteRemoteBranch,
                StepArgs::RemoteBranch {
                    remote: "origin".into(),
                    name: "x".into()
                }
            ),
            "Delete origin/x"
        );
        assert_eq!(
            t(
                K::SetUpstream,
                StepArgs::Upstream {
                    branch: "feat".into(),
                    remote: "origin".into(),
                    name: "feat".into()
                }
            ),
            "Set upstream of feat to origin/feat"
        );
        assert_eq!(
            t(K::UnsetUpstream, StepArgs::Branch("feat".into())),
            "Remove upstream of feat"
        );
        assert_eq!(
            t(
                K::MatchUpstreams,
                StepArgs::Remote {
                    name: "origin".into()
                }
            ),
            "Match branches with origin by name"
        );
        assert_eq!(
            t(
                K::MatchUpstreams,
                StepArgs::Remote {
                    name: String::new()
                }
            ),
            "Match branches by name"
        );
        assert_eq!(t(K::Push, StepArgs::None), "Push main");
        assert_eq!(t(K::Push, StepArgs::Branch("feat".into())), "Push feat");
        assert_eq!(t(K::Push, StepArgs::Branch(String::new())), "Push a branch");
        assert_eq!(
            t(K::PullBranch, StepArgs::Branch("feat".into())),
            "Pull feat"
        );
        assert_eq!(
            t(K::PullBranch, StepArgs::Branch(String::new())),
            "Pull a branch"
        );
        assert_eq!(
            t(
                K::RemoteAdd,
                StepArgs::RemoteAdd {
                    name: "origin".into(),
                    url: "https://github.com/o/r.git".into()
                }
            ),
            "Add remote origin"
        );
        assert_eq!(
            t(
                K::RemoteSetActive,
                StepArgs::RemoteSetActive {
                    name: "fork".into()
                }
            ),
            "Make fork the active remote"
        );
        assert_eq!(
            t(
                K::RemoteSetActive,
                StepArgs::RemoteSetActive {
                    name: String::new()
                }
            ),
            "Change the active remote"
        );
        assert_eq!(
            t(
                K::RemoteRename,
                StepArgs::RemoteRename {
                    old: "origin".into(),
                    new: "up".into()
                }
            ),
            "Rename remote origin to up"
        );
        assert_eq!(
            t(
                K::RemoteRename,
                StepArgs::RemoteRename {
                    old: "origin".into(),
                    new: String::new()
                }
            ),
            "Rename a remote"
        );
        let remote = |name: &str| StepArgs::Remote { name: name.into() };
        assert_eq!(
            t(K::RemoteSetAddress, remote("origin")),
            "Change address of origin"
        );
        assert_eq!(
            t(K::RemoteSetAddress, remote("")),
            "Change a remote's address"
        );
        assert_eq!(t(K::RemoteRemove, remote("origin")), "Remove remote origin");
        assert_eq!(t(K::RemoteRemove, remote("")), "Remove a remote");
        assert_eq!(t(K::FlowSetup, StepArgs::None), "Set up git flow");
        let tag = |name: &str, target: &str| StepArgs::Tag {
            name: name.into(),
            target: target.into(),
        };
        assert_eq!(
            t(K::Tag, tag("1.4.0", "refs/heads/main")),
            "Tag main as 1.4.0"
        );
        assert_eq!(t(K::Tag, tag("", "refs/heads/main")), "Make a tag");
        let push_tag = |name: &str| StepArgs::PushTag { name: name.into() };
        assert_eq!(t(K::Push, push_tag("1.4.0")), "Push tag 1.4.0");
        assert_eq!(t(K::Push, push_tag("")), "Push a tag");
        let undo = |finish| {
            title(
                &spec(K::Undo, StepArgs::Undo { step: 4, finish }),
                &on_main(),
                None,
                Some("Discard 3 files"),
            )
        };
        assert_eq!(undo(false), "Undo: Discard 3 files");
        assert_eq!(undo(true), "Finish undo: Discard 3 files");
    }

    #[test]
    fn main_keys_come_from_the_methods_preview_list() {
        assert_eq!(main_keys(StepKind::Stage), &[PreviewKey::Stage]);
        assert_eq!(
            main_keys(StepKind::Amend),
            &[PreviewKey::Commit, PreviewKey::CommitAmend]
        );
        // An undo's main command is its first action (`MainRule::FirstAction`); its keys
        // are the undo commands' templates.
        assert!(main_keys(StepKind::Undo).contains(&PreviewKey::UndoMoveBranch));
        // A pull request's fetch (`pr_fetch`) files a fetch too.
        assert_eq!(
            main_keys(StepKind::Fetch),
            &[
                PreviewKey::Fetch,
                PreviewKey::Fetch,
                PreviewKey::Fetch,
                PreviewKey::PrFetchHead
            ]
        );
    }
}

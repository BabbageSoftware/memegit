//! The Git command each write variant runs, as a template for the interface's previews:
//! the logged command with its variable arguments as placeholders in angle brackets
//! (`<branch>`, `<commit>`, `<paths>`). Every literal word the core passes is kept,
//! safety flags included, so a preview, the receipt and the operation log show the same
//! text. One exception, decided only when a run starts: a fetch, push or clone the GitHub
//! sign-in answers (see [`crate::write::net`]) is logged with the sign-in's settings as
//! more `-c` options after the remote options (and, for a fetch,
//! `--no-recurse-submodules`); its template shows the run without them. Such a clone also
//! runs `--no-checkout --no-recurse-submodules` and is followed by a second run,
//! [`PreviewKey::CloneCheckout`]. `tests/it/preview.rs` runs each variant and checks its
//! logged command against its template with [`matches`].

use serde::{Deserialize, Serialize};

use crate::write::runner::split_display;

/// `git` with the options remote operations place before their subcommand (remote_ops'
/// `NO_PROGRAM_TRANSPORTS`), then `$rest`.
macro_rules! remote {
    ($rest:literal) => {
        concat!(
            "git -c protocol.ext.allow=never -c protocol.fd.allow=never ",
            $rest
        )
    };
}

/// One variant of a write operation: where the core chooses between commands, each
/// choice is its own key.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PreviewKey {
    /// One remote fetched, removing branches gone from it: Fetch all and Fetch (one run per
    /// remote), the fetch of a pull, the background fetch, a pull request's checkout.
    Fetch,
    /// A branch pushed to its upstream or where the person chose, never forced.
    Push,
    /// `PreviewKey::Push` that also makes the destination the branch's upstream.
    PushSetUpstream,
    /// A forced push, only with a lease: the remote branch is replaced only if it is still
    /// at the commit the person confirmed.
    PushForce,
    /// `PreviewKey::PushForce` that also makes the destination the branch's upstream.
    PushForceSetUpstream,
    /// A branch deleted on the remote, with a lease on the commit last fetched.
    DeleteRemoteBranch,
    /// A clone of a checked address into the chosen folder.
    Clone,
    /// A branch made at a start point, not switched to (also an undo that brings a
    /// deleted branch back, and the branch a reset keeps): from the remote branch of its own
    /// name, it tracks it as Git's configuration says.
    BranchCreate,
    /// A branch made at the remote branch of its own name and switched to, tracking it as
    /// Git's configuration says.
    BranchCreateSwitch,
    /// A branch made at any other start point, not switched to, with no upstream.
    BranchCreateNoTrack,
    /// A branch made at any other start point and switched to, with no upstream.
    BranchCreateSwitchNoTrack,
    /// A switch to an existing local branch.
    SwitchLocal,
    /// A switch to a new local branch made tracking a remote branch.
    SwitchTrack,
    /// HEAD detached at a commit.
    CheckoutDetached,
    /// A local branch renamed (also an undo that names it back).
    BranchRename,
    /// A merged local branch deleted (`-d`: Git refuses one not merged).
    BranchDelete,
    /// A local branch deleted whether merged or not (`-D`): a confirmed delete, a flow
    /// finish, a worktree removed with its branch, an undo.
    BranchDeleteForce,
    /// A branch's upstream set to a remote branch this repository has.
    UpstreamSet,
    /// One of the two upstream settings written for a remote branch the next push makes.
    UpstreamConfig,
    /// A branch's upstream removed.
    UpstreamUnset,
    // `FastForward::Never` and `FastForward::WhenPossible`.
    /// A merge that never fast-forwards (`--no-ff`): a merge commit, unless there is
    /// nothing to merge.
    Merge,
    /// A merge that fast-forwards when it can (`--ff`); also a pull's merge in that mode.
    MergeFastForward,
    /// A pull's merge that only fast-forwards (`--ff-only`); also a pull into a branch with
    /// no commits.
    MergeFastForwardOnly,
    /// The current branch rebased onto another (also a pull's rebase).
    Rebase,
    /// An interactive rebase onto a base commit, steered with no editor window.
    RebaseInteractive,
    /// An interactive rebase of a range that starts at the root commit (`--root`).
    RebaseInteractiveRoot,
    /// One commit cherry-picked.
    CherryPick,
    /// A run of commits cherry-picked as one step.
    CherryPickRun,
    /// One commit reverted.
    Revert,
    /// A soft reset: the branch moves, changes stay staged.
    ResetSoft,
    /// A mixed reset: the branch moves, changes stay unstaged.
    ResetMixed,
    /// A hard reset: the branch moves and uncommitted changes are lost.
    ResetHard,
    /// Local changes, untracked files included, saved to a new stash entry.
    StashSave,
    /// `PreviewKey::StashSave` with a message.
    StashSaveMessage,
    /// A stash entry applied and kept.
    StashApply,
    /// A stash entry applied and removed.
    StashPop,
    /// A stash entry removed.
    StashDrop,
    /// A commit of the index, its message on standard input.
    Commit,
    /// The last commit amended, also with nothing new staged.
    CommitAmend,
    /// Paths staged, read from standard input.
    Stage,
    /// Paths unstaged back to HEAD, read from standard input.
    Unstage,
    /// Paths unstaged on a branch with no commits yet.
    UnstageUnborn,
    /// Chosen lines staged by a proven patch on standard input.
    StageLines,
    /// Chosen lines unstaged by a proven patch on standard input.
    UnstageLines,
    /// Tracked files returned to their index content (also an undo's restore).
    DiscardTracked,
    /// Untracked files deleted, ignored ones named included (`-x`).
    DiscardFiles,
    /// Untracked folders deleted, their ignored files kept (`-d`).
    DiscardFolders,
    /// A stopped merge continued.
    MergeContinue,
    /// A stopped rebase continued.
    RebaseContinue,
    /// Continue at a stop where a hook or signing refused the typed message: this amend of
    /// the message runs first, then [`PreviewKey::RebaseContinue`].
    RebaseContinueAmend,
    /// A stopped cherry-pick continued.
    CherryPickContinue,
    /// A stopped revert continued.
    RevertContinue,
    /// The stopped commit of a rebase skipped.
    RebaseSkip,
    /// The stopped commit of a cherry-pick skipped.
    CherryPickSkip,
    /// The stopped commit of a revert skipped.
    RevertSkip,
    /// A stopped merge aborted.
    MergeAbort,
    /// A stopped rebase aborted.
    RebaseAbort,
    /// A stopped cherry-pick aborted.
    CherryPickAbort,
    /// A stopped revert aborted.
    RevertAbort,
    /// A conflicted file resolved by taking our side (stage 2).
    TakeOurs,
    /// A conflicted file resolved by taking their side (stage 3).
    TakeTheirs,
    /// A conflicted file resolved by deleting it.
    TakeDeletion,
    /// A conflicted file marked resolved as it is in the working tree.
    MarkResolved,
    // Without and with `-c mergetool.keepBackup=false` (no backup asked for).
    /// A conflicted file opened in the merge tool, Git's backup setting kept.
    MergeTool,
    /// `PreviewKey::MergeTool` with no backup copy left.
    MergeToolNoBackup,
    /// Undo: a branch moved back, only if it is still where the step left it.
    UndoMoveBranch,
    /// Undo: a detached HEAD moved back, only if it is still where the step left it.
    UndoMoveDetached,
    /// Undo: a branch whose first commit the step made deleted again.
    UndoDeleteFirstCommit,
    /// Undo: the branch reset back, keeping local changes (`--keep`).
    UndoResetKeep,
    /// Undo: the branch the step switched from switched back to.
    UndoSwitch,
    /// Undo: HEAD detached again at the commit the step left.
    UndoSwitchDetach,
    /// Undo: one setting of a deleted branch or worktree's branch added back.
    UndoConfigAdd,
    /// Undo: a setting the step wrote removed from the repository's own configuration.
    UndoConfigUnset,
    /// Undo: the stash entry the step made applied, with its index, and removed.
    UndoStashPop,
    /// Undo: a dropped or popped stash entry stored again.
    UndoStashStore,
    /// A remote added with an address the GitHub gate accepted.
    RemoteAdd,
    /// Undo: the remote the step added removed.
    UndoRemoteRemove,
    /// The active remote written to `perseus.activeRemote` (also by a rename, and by an
    /// undo).
    RemoteSetActive,
    /// `perseus.activeRemote` removed (a removal of the active remote, or an undo).
    UndoActiveRemoteUnset,
    /// A linked worktree added for an existing branch (also an undo).
    WorktreeAdd,
    /// A linked worktree added with a new branch.
    WorktreeAddCreate,
    /// A linked worktree removed (also an undo of an add).
    WorktreeRemove,
    /// A linked worktree removed with `--force`: only for what the removal dialog named
    /// (uncommitted files, submodules).
    WorktreeRemoveForce,
    /// Undo: a removed worktree added back with a detached HEAD.
    UndoWorktreeAddDetach,
    /// The fetch of one branch's upstream, for a pull of a branch not checked out.
    PullBranchFetch,
    /// A branch not checked out moved to the commit pulled, only from the commit it was at
    /// (also an undo).
    PullBranchMove,
    /// A remote renamed (also an undo).
    RemoteRename,
    /// A remote's address changed (also an undo).
    RemoteSetAddress,
    /// A remote removed.
    RemoteRemove,
    /// Undo: one setting of a removed remote added back.
    UndoRemoteConfigAdd,
    /// Undo: a removed remote's branches made again, the list on standard input.
    UndoRefsCreate,
    /// Undo: a removed remote's symbolic reference (`origin/HEAD`) made again.
    UndoSymbolicRef,
    /// One git flow setting written to the repository's own configuration.
    FlowConfig,
    /// An annotated tag made, its message on standard input.
    TagCreate,
    /// One tag pushed to the active remote, never forced.
    PushTag,
    /// Undo: the tag the step made deleted, only if it is still that tag.
    UndoTagDelete,
    /// The second run of a clone the GitHub sign-in answers: its files checked out.
    CloneCheckout,
    /// A fork's pull request head fetched into `pr/<number>`.
    PrFetchHead,
}

impl PreviewKey {
    /// Every key, in declaration order: [`PreviewKey::LISTED`], whose length it takes.
    pub const ALL: [PreviewKey; PreviewKey::LISTED.len()] = {
        let mut all = [PreviewKey::Fetch; PreviewKey::LISTED.len()];
        let mut i = 0;
        while i < all.len() {
            all[i] = PreviewKey::LISTED[i];
            i += 1;
        }
        all
    };

    /// Every key, in declaration order; a new key is added here, at its place. A key left
    /// out fails the test `all_is_every_key_once_in_declaration_order`.
    const LISTED: &[PreviewKey] = &[
        PreviewKey::Fetch,
        PreviewKey::Push,
        PreviewKey::PushSetUpstream,
        PreviewKey::PushForce,
        PreviewKey::PushForceSetUpstream,
        PreviewKey::DeleteRemoteBranch,
        PreviewKey::Clone,
        PreviewKey::BranchCreate,
        PreviewKey::BranchCreateSwitch,
        PreviewKey::BranchCreateNoTrack,
        PreviewKey::BranchCreateSwitchNoTrack,
        PreviewKey::SwitchLocal,
        PreviewKey::SwitchTrack,
        PreviewKey::CheckoutDetached,
        PreviewKey::BranchRename,
        PreviewKey::BranchDelete,
        PreviewKey::BranchDeleteForce,
        PreviewKey::UpstreamSet,
        PreviewKey::UpstreamConfig,
        PreviewKey::UpstreamUnset,
        PreviewKey::Merge,
        PreviewKey::MergeFastForward,
        PreviewKey::MergeFastForwardOnly,
        PreviewKey::Rebase,
        PreviewKey::RebaseInteractive,
        PreviewKey::RebaseInteractiveRoot,
        PreviewKey::CherryPick,
        PreviewKey::CherryPickRun,
        PreviewKey::Revert,
        PreviewKey::ResetSoft,
        PreviewKey::ResetMixed,
        PreviewKey::ResetHard,
        PreviewKey::StashSave,
        PreviewKey::StashSaveMessage,
        PreviewKey::StashApply,
        PreviewKey::StashPop,
        PreviewKey::StashDrop,
        PreviewKey::Commit,
        PreviewKey::CommitAmend,
        PreviewKey::Stage,
        PreviewKey::Unstage,
        PreviewKey::UnstageUnborn,
        PreviewKey::StageLines,
        PreviewKey::UnstageLines,
        PreviewKey::DiscardTracked,
        PreviewKey::DiscardFiles,
        PreviewKey::DiscardFolders,
        PreviewKey::MergeContinue,
        PreviewKey::RebaseContinue,
        PreviewKey::RebaseContinueAmend,
        PreviewKey::CherryPickContinue,
        PreviewKey::RevertContinue,
        PreviewKey::RebaseSkip,
        PreviewKey::CherryPickSkip,
        PreviewKey::RevertSkip,
        PreviewKey::MergeAbort,
        PreviewKey::RebaseAbort,
        PreviewKey::CherryPickAbort,
        PreviewKey::RevertAbort,
        PreviewKey::TakeOurs,
        PreviewKey::TakeTheirs,
        PreviewKey::TakeDeletion,
        PreviewKey::MarkResolved,
        PreviewKey::MergeTool,
        PreviewKey::MergeToolNoBackup,
        PreviewKey::UndoMoveBranch,
        PreviewKey::UndoMoveDetached,
        PreviewKey::UndoDeleteFirstCommit,
        PreviewKey::UndoResetKeep,
        PreviewKey::UndoSwitch,
        PreviewKey::UndoSwitchDetach,
        PreviewKey::UndoConfigAdd,
        PreviewKey::UndoConfigUnset,
        PreviewKey::UndoStashPop,
        PreviewKey::UndoStashStore,
        PreviewKey::RemoteAdd,
        PreviewKey::UndoRemoteRemove,
        PreviewKey::RemoteSetActive,
        PreviewKey::UndoActiveRemoteUnset,
        PreviewKey::WorktreeAdd,
        PreviewKey::WorktreeAddCreate,
        PreviewKey::WorktreeRemove,
        PreviewKey::WorktreeRemoveForce,
        PreviewKey::UndoWorktreeAddDetach,
        PreviewKey::PullBranchFetch,
        PreviewKey::PullBranchMove,
        PreviewKey::RemoteRename,
        PreviewKey::RemoteSetAddress,
        PreviewKey::RemoteRemove,
        PreviewKey::UndoRemoteConfigAdd,
        PreviewKey::UndoRefsCreate,
        PreviewKey::UndoSymbolicRef,
        PreviewKey::FlowConfig,
        PreviewKey::TagCreate,
        PreviewKey::PushTag,
        PreviewKey::UndoTagDelete,
        PreviewKey::CloneCheckout,
        PreviewKey::PrFetchHead,
    ];

    /// The logged command with its variable arguments as placeholders.
    pub fn template(self) -> &'static str {
        match self {
            // remote_ops
            PreviewKey::Fetch => remote!("fetch --prune --progress -- <remote>"),
            PreviewKey::PullBranchFetch => {
                remote!("fetch --progress --write-fetch-head -- <remote> <refspec>")
            }
            PreviewKey::PullBranchMove => {
                "git update-ref --no-deref -m <reason> <ref> <new-commit> <old-commit>"
            }
            PreviewKey::Push => {
                remote!("push --progress --porcelain --no-follow-tags -- <remote> <refspec>")
            }
            PreviewKey::PushSetUpstream => remote!(
                "push --progress --porcelain --no-follow-tags --set-upstream -- <remote> <refspec>"
            ),
            PreviewKey::PushForce => remote!(
                "push --progress --porcelain --no-follow-tags --force-with-lease=<lease> -- <remote> <refspec>"
            ),
            PreviewKey::PushForceSetUpstream => remote!(
                "push --progress --porcelain --no-follow-tags --set-upstream --force-with-lease=<lease> -- <remote> <refspec>"
            ),
            PreviewKey::DeleteRemoteBranch => remote!(
                "push --progress --porcelain --force-with-lease=refs/heads/<name>:<commit> -- <remote> \
                 :refs/heads/<name>"
            ),
            PreviewKey::Clone => remote!("clone --progress -- <url> <folder>"),
            // branch_ops
            PreviewKey::BranchCreate => "git branch --end-of-options <name> <start>",
            PreviewKey::BranchCreateSwitch => "git switch --create <name> --end-of-options <start>",
            PreviewKey::BranchCreateNoTrack => {
                "git branch --no-track --end-of-options <name> <start>"
            }
            PreviewKey::BranchCreateSwitchNoTrack => {
                "git switch --create <name> --no-track --end-of-options <start>"
            }
            PreviewKey::SwitchLocal => "git switch --no-guess --end-of-options <branch>",
            PreviewKey::SwitchTrack => {
                "git switch --create <branch> --track --end-of-options <remote-branch>"
            }
            PreviewKey::CheckoutDetached => "git switch --detach --end-of-options <commit>",
            PreviewKey::BranchRename => "git branch --move --end-of-options <branch> <new-name>",
            PreviewKey::BranchDelete => "git branch -d --end-of-options <branch>",
            PreviewKey::BranchDeleteForce => "git branch -D --end-of-options <branch>",
            PreviewKey::UpstreamSet => "git branch --set-upstream-to=<remote-branch> -- <branch>",
            PreviewKey::UpstreamConfig => "git config --local --replace-all -- <key> <value>",
            PreviewKey::UpstreamUnset => "git branch --unset-upstream -- <branch>",
            // history_ops
            PreviewKey::Merge => "git merge --no-ff --no-edit --end-of-options <branch>",
            PreviewKey::MergeFastForward => "git merge --ff --no-edit --end-of-options <branch>",
            PreviewKey::MergeFastForwardOnly => {
                "git merge --ff-only --no-edit --end-of-options <branch>"
            }
            PreviewKey::Rebase => "git rebase --end-of-options <branch>",
            PreviewKey::RebaseInteractive => {
                "git rebase --interactive --no-autosquash --no-autostash --no-rebase-merges --empty=keep --end-of-options <commit>"
            }
            PreviewKey::RebaseInteractiveRoot => {
                "git rebase --interactive --no-autosquash --no-autostash --no-rebase-merges --empty=keep --root"
            }
            PreviewKey::CherryPick => "git cherry-pick --end-of-options <commit>",
            PreviewKey::CherryPickRun => "git cherry-pick --end-of-options <commits>",
            PreviewKey::Revert => "git revert --no-edit --end-of-options <commit>",
            PreviewKey::ResetSoft => "git reset --quiet --soft --end-of-options <commit> --",
            PreviewKey::ResetMixed => "git reset --quiet --mixed --end-of-options <commit> --",
            PreviewKey::ResetHard => {
                "git reset --quiet --hard --no-recurse-submodules --end-of-options <commit> --"
            }
            // stash_ops
            PreviewKey::StashSave => "git stash push --include-untracked --",
            PreviewKey::StashSaveMessage => {
                "git stash push --include-untracked --message=<message> --"
            }
            PreviewKey::StashApply => "git stash apply <stash>",
            PreviewKey::StashPop => "git stash pop <stash>",
            PreviewKey::StashDrop => "git stash drop <stash>",
            // commit_ops
            PreviewKey::Commit => "git commit -F -",
            PreviewKey::CommitAmend => "git commit -F - --amend --allow-empty",
            // index_ops
            PreviewKey::Stage => "git add --all --pathspec-from-file=- --pathspec-file-nul --",
            PreviewKey::Unstage => {
                "git restore --staged --pathspec-from-file=- --pathspec-file-nul --"
            }
            PreviewKey::UnstageUnborn => {
                "git reset --quiet --pathspec-from-file=- --pathspec-file-nul --"
            }
            PreviewKey::StageLines => {
                "git apply --cached --whitespace=nowarn --no-ignore-whitespace -"
            }
            PreviewKey::UnstageLines => {
                "git apply --cached --whitespace=nowarn --no-ignore-whitespace --reverse -"
            }
            PreviewKey::DiscardTracked => {
                "git restore --worktree --pathspec-from-file=- --pathspec-file-nul --"
            }
            PreviewKey::DiscardFiles => "git clean -f -q -x -- <paths>",
            PreviewKey::DiscardFolders => "git clean -f -q -d -- <paths>",
            // conflict_ops
            PreviewKey::MergeContinue => "git merge --continue",
            PreviewKey::RebaseContinue => "git rebase --continue",
            PreviewKey::RebaseContinueAmend => "git commit --amend --only --allow-empty -F <file>",
            PreviewKey::CherryPickContinue => "git cherry-pick --continue",
            PreviewKey::RevertContinue => "git revert --continue",
            PreviewKey::RebaseSkip => "git rebase --skip",
            PreviewKey::CherryPickSkip => "git cherry-pick --skip",
            PreviewKey::RevertSkip => "git revert --skip",
            PreviewKey::MergeAbort => "git merge --abort",
            PreviewKey::RebaseAbort => "git rebase --abort",
            PreviewKey::CherryPickAbort => "git cherry-pick --abort",
            PreviewKey::RevertAbort => "git revert --abort",
            PreviewKey::TakeOurs => "git checkout-index --force --stage=2 -- <path>",
            PreviewKey::TakeTheirs => "git checkout-index --force --stage=3 -- <path>",
            PreviewKey::TakeDeletion => "git --literal-pathspecs rm --quiet --force -- <path>",
            PreviewKey::MarkResolved => "git update-index --add --remove -- <path>",
            // merge_tool_ops
            PreviewKey::MergeTool => "git mergetool --no-prompt --tool=<tool> -- <path>",
            PreviewKey::MergeToolNoBackup => {
                "git -c mergetool.keepBackup=false mergetool --no-prompt --tool=<tool> -- <path>"
            }
            // steps (undo)
            PreviewKey::UndoMoveBranch => {
                "git update-ref -m <reason> <ref> <new-commit> <old-commit>"
            }
            PreviewKey::UndoMoveDetached => {
                "git update-ref --no-deref -m <reason> HEAD <new-commit> <old-commit>"
            }
            PreviewKey::UndoDeleteFirstCommit => "git update-ref -m <reason> -d <ref> <old-commit>",
            PreviewKey::UndoResetKeep => {
                "git reset --quiet --keep --no-recurse-submodules --end-of-options <commit> --"
            }
            PreviewKey::UndoSwitch => {
                "git switch --no-overwrite-ignore --no-recurse-submodules --no-guess --end-of-options <branch>"
            }
            PreviewKey::UndoSwitchDetach => {
                "git switch --no-overwrite-ignore --no-recurse-submodules --detach --end-of-options <commit>"
            }
            PreviewKey::UndoConfigAdd => "git config --local --add -- <key> <value>",
            PreviewKey::UndoConfigUnset => "git config --local --unset-all -- <key>",
            PreviewKey::UndoStashPop => "git stash pop --index <stash>",
            PreviewKey::UndoStashStore => "git stash store --message=<message> <commit>",
            // remote_ops (configuration)
            PreviewKey::RemoteAdd => "git remote add -- <name> <url>",
            PreviewKey::UndoRemoteRemove => "git remote remove -- <name>",
            PreviewKey::RemoteSetActive => {
                "git config --local --replace-all -- perseus.activeRemote <name>"
            }
            PreviewKey::UndoActiveRemoteUnset => {
                "git config --local --unset-all -- perseus.activeRemote"
            }
            // remote_manage
            PreviewKey::RemoteRename => "git remote rename -- <old> <new>",
            PreviewKey::RemoteSetAddress => "git remote set-url -- <name> <url>",
            PreviewKey::RemoteRemove => "git remote remove -- <name>",
            PreviewKey::UndoRemoteConfigAdd => "git config --local --add -- <key> <value>",
            PreviewKey::UndoRefsCreate => "git update-ref -m <reason> -z --stdin",
            PreviewKey::UndoSymbolicRef => "git symbolic-ref -m <reason> -- <ref> <target>",
            // worktree_ops
            PreviewKey::WorktreeAdd => "git worktree add -- <folder> <branch>",
            PreviewKey::WorktreeAddCreate => "git worktree add -b <name> -- <folder> <start>",
            PreviewKey::WorktreeRemove => "git worktree remove -- <folder>",
            PreviewKey::WorktreeRemoveForce => "git worktree remove --force -- <folder>",
            PreviewKey::UndoWorktreeAddDetach => "git worktree add --detach -- <folder> <commit>",
            // flow_ops
            PreviewKey::FlowConfig => "git config --local --replace-all -- <key> <value>",
            // tag_ops
            PreviewKey::TagCreate => {
                "git tag -a --cleanup=whitespace -F - --end-of-options <name> <rev>^{commit}"
            }
            PreviewKey::PushTag => remote!(
                "push --progress --porcelain --no-follow-tags -- <remote> \
                 refs/tags/<name>:refs/tags/<name>"
            ),
            PreviewKey::UndoTagDelete => {
                "git update-ref -m <reason> -d refs/tags/<name> <tag-object>"
            }
            PreviewKey::CloneCheckout => "git reset --hard --quiet",
            // pull_ops
            PreviewKey::PrFetchHead => remote!(
                "fetch --progress -- <remote> refs/pull/<number>/head:refs/heads/pr/<number>"
            ),
        }
    }
}

/// A key and its template, as the interface reads them.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct PreviewTemplate {
    /// The write variant: the key the interface asks for a preview by.
    pub key: PreviewKey,
    /// Its template: `PreviewKey::template`.
    pub template: String,
}

/// Every key's template, in [`PreviewKey::ALL`] order.
pub fn templates() -> Vec<PreviewTemplate> {
    PreviewKey::ALL
        .into_iter()
        .map(|key| PreviewTemplate {
            key,
            template: key.template().to_string(),
        })
        .collect()
}

/// Whether `command`, as the operation log records it, is an instance of `template`.
///
/// Both are compared word by word, `command` split with [`split_display`]. A template
/// word that is wholly a placeholder (`<paths>`) matches one or more consecutive
/// arguments; a word that mixes literal text and placeholders (`--message=<message>`)
/// matches one argument holding the literal parts in order, each placeholder standing for
/// at least one character; any other word must equal its argument.
pub fn matches(template: &str, command: &str) -> bool {
    let Some(args) = split_display(command) else {
        return false;
    };
    let words: Vec<&str> = std::iter::once("git")
        .chain(args.iter().map(String::as_str))
        .collect();
    let pattern: Vec<&str> = template.split(' ').collect();
    match_words(&pattern, &words)
}

/// Whether the template words `pattern` match the command's words `words`, all of them,
/// a whole placeholder taking one or more words.
fn match_words(pattern: &[&str], words: &[&str]) -> bool {
    let Some((first, pattern)) = pattern.split_first() else {
        return words.is_empty();
    };
    if is_placeholder(first) {
        return (1..=words.len()).any(|taken| match_words(pattern, &words[taken..]));
    }
    words
        .split_first()
        .is_some_and(|(word, words)| match_word(first, word) && match_words(pattern, words))
}

/// `<name>`: a placeholder and nothing else.
fn is_placeholder(word: &str) -> bool {
    word.len() > 2
        && word.starts_with('<')
        && word.ends_with('>')
        && !word[1..word.len() - 1].contains(['<', '>'])
}

/// One template word against one argument.
fn match_word(pattern: &str, arg: &str) -> bool {
    if !pattern.contains('<') {
        return pattern == arg;
    }
    match_parts(&parts(pattern), arg)
}

/// A template word cut into literal text (`Some`) and placeholders (`None`).
fn parts(word: &str) -> Vec<Option<&str>> {
    let mut parts = Vec::new();
    let mut rest = word;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        if open > 0 {
            parts.push(Some(&rest[..open]));
        }
        parts.push(None);
        rest = &rest[open + close + 1..];
    }
    if !rest.is_empty() {
        parts.push(Some(rest));
    }
    parts
}

/// Whether `arg` is the literal parts of `parts` in order, each placeholder standing for at
/// least one character.
fn match_parts(parts: &[Option<&str>], arg: &str) -> bool {
    match parts.split_first() {
        None => arg.is_empty(),
        Some((Some(literal), parts)) => arg
            .strip_prefix(literal)
            .is_some_and(|rest| match_parts(parts, rest)),
        Some((None, parts)) => arg
            .char_indices()
            .map(|(at, c)| at + c.len_utf8())
            .any(|end| match_parts(parts, &arg[end..])),
    }
}

/// Each public async method in `src/write/` that runs Git, with the keys it may run.
pub const OPERATIONS: &[(&str, &[PreviewKey])] = &[
    (
        "branch_create",
        &[
            PreviewKey::BranchCreate,
            PreviewKey::BranchCreateSwitch,
            PreviewKey::BranchCreateNoTrack,
            PreviewKey::BranchCreateSwitchNoTrack,
        ],
    ),
    (
        "branch_switch",
        &[PreviewKey::SwitchLocal, PreviewKey::SwitchTrack],
    ),
    (
        "remote_branch_switch",
        &[PreviewKey::SwitchLocal, PreviewKey::SwitchTrack],
    ),
    ("checkout_detached", &[PreviewKey::CheckoutDetached]),
    ("branch_rename", &[PreviewKey::BranchRename]),
    (
        "branch_delete",
        &[PreviewKey::BranchDelete, PreviewKey::BranchDeleteForce],
    ),
    (
        "set_upstream",
        &[PreviewKey::UpstreamSet, PreviewKey::UpstreamConfig],
    ),
    ("unset_upstream", &[PreviewKey::UpstreamUnset]),
    // One `git branch --set-upstream-to` per branch matched.
    ("match_upstreams", &[PreviewKey::UpstreamSet]),
    ("commit", &[PreviewKey::Commit, PreviewKey::CommitAmend]),
    (
        "op_continue",
        &[
            PreviewKey::MergeContinue,
            PreviewKey::RebaseContinue,
            PreviewKey::RebaseContinueAmend,
            PreviewKey::CherryPickContinue,
            PreviewKey::RevertContinue,
        ],
    ),
    (
        "op_skip",
        &[
            PreviewKey::RebaseSkip,
            PreviewKey::CherryPickSkip,
            PreviewKey::RevertSkip,
        ],
    ),
    (
        "op_abort",
        &[
            PreviewKey::MergeAbort,
            PreviewKey::RebaseAbort,
            PreviewKey::CherryPickAbort,
            PreviewKey::RevertAbort,
        ],
    ),
    (
        "conflict_take",
        &[
            PreviewKey::TakeOurs,
            PreviewKey::TakeTheirs,
            PreviewKey::TakeDeletion,
        ],
    ),
    ("conflict_mark_resolved", &[PreviewKey::MarkResolved]),
    (
        "conflict_merge_tool",
        &[PreviewKey::MergeTool, PreviewKey::MergeToolNoBackup],
    ),
    ("merge", &[PreviewKey::Merge, PreviewKey::MergeFastForward]),
    ("rebase", &[PreviewKey::Rebase]),
    (
        "rebase_interactive",
        &[
            PreviewKey::RebaseInteractive,
            PreviewKey::RebaseInteractiveRoot,
        ],
    ),
    ("cherry_pick", &[PreviewKey::CherryPick]),
    ("cherry_pick_run", &[PreviewKey::CherryPickRun]),
    ("revert", &[PreviewKey::Revert]),
    (
        "reset",
        &[
            PreviewKey::ResetSoft,
            PreviewKey::ResetMixed,
            PreviewKey::ResetHard,
        ],
    ),
    // The new branch, the stash (only with uncommitted changes), then the hard reset.
    (
        "reset_to",
        &[
            PreviewKey::BranchCreate,
            PreviewKey::StashSaveMessage,
            PreviewKey::ResetHard,
        ],
    ),
    ("stage", &[PreviewKey::Stage]),
    ("unstage", &[PreviewKey::Unstage, PreviewKey::UnstageUnborn]),
    ("stage_lines", &[PreviewKey::StageLines]),
    ("unstage_lines", &[PreviewKey::UnstageLines]),
    (
        "discard",
        &[
            PreviewKey::DiscardTracked,
            PreviewKey::DiscardFiles,
            PreviewKey::DiscardFolders,
        ],
    ),
    ("clone", &[PreviewKey::Clone]),
    ("clone_with_start", &[PreviewKey::Clone]),
    // After a clone the sign-in answered, which ran with `--no-checkout`.
    ("check_out_cloned", &[PreviewKey::CloneCheckout]),
    // One run per remote.
    ("fetch_all", &[PreviewKey::Fetch]),
    ("fetch_remote", &[PreviewKey::Fetch]),
    // Fetch all, run in the background: no step, no prompt.
    ("background_fetch", &[PreviewKey::Fetch]),
    // The upstream's remote fetched, then the merge or rebase onto its branch.
    (
        "pull",
        &[
            PreviewKey::Fetch,
            PreviewKey::MergeFastForward,
            PreviewKey::MergeFastForwardOnly,
            PreviewKey::Rebase,
        ],
    ),
    (
        "pull_branch",
        &[
            PreviewKey::PullBranchFetch,
            PreviewKey::PullBranchMove,
            PreviewKey::Fetch,
            PreviewKey::MergeFastForward,
            PreviewKey::MergeFastForwardOnly,
            PreviewKey::Rebase,
        ],
    ),
    (
        "push",
        &[
            PreviewKey::Push,
            PreviewKey::PushSetUpstream,
            PreviewKey::PushForce,
            PreviewKey::PushForceSetUpstream,
        ],
    ),
    ("delete_remote_branch", &[PreviewKey::DeleteRemoteBranch]),
    (
        "stash_save",
        &[PreviewKey::StashSave, PreviewKey::StashSaveMessage],
    ),
    ("stash_apply", &[PreviewKey::StashApply]),
    ("stash_pop", &[PreviewKey::StashPop]),
    ("stash_drop", &[PreviewKey::StashDrop]),
    ("remote_add", &[PreviewKey::RemoteAdd]),
    ("remote_set_active", &[PreviewKey::RemoteSetActive]),
    (
        "remote_rename",
        &[PreviewKey::RemoteRename, PreviewKey::RemoteSetActive],
    ),
    ("remote_set_address", &[PreviewKey::RemoteSetAddress]),
    (
        "remote_remove",
        &[PreviewKey::RemoteRemove, PreviewKey::UndoActiveRemoteUnset],
    ),
    (
        "worktree_add",
        &[PreviewKey::WorktreeAdd, PreviewKey::WorktreeAddCreate],
    ),
    (
        "worktree_remove",
        &[
            PreviewKey::WorktreeRemove,
            PreviewKey::WorktreeRemoveForce,
            PreviewKey::BranchDeleteForce,
        ],
    ),
    ("flow_setup", &[PreviewKey::FlowConfig]),
    // The finish's merge: always `--no-ff`.
    ("flow_merge", &[PreviewKey::Merge]),
    ("flow_delete", &[PreviewKey::BranchDeleteForce]),
    ("tag_create", &[PreviewKey::TagCreate]),
    ("push_tag", &[PreviewKey::PushTag]),
    // A pull request's checkout: its remote's branches, or a fork's head as `pr/N`.
    ("pr_fetch", &[PreviewKey::Fetch, PreviewKey::PrFetchHead]),
    (
        "undo_run",
        &[
            PreviewKey::UndoMoveBranch,
            PreviewKey::UndoMoveDetached,
            PreviewKey::UndoDeleteFirstCommit,
            PreviewKey::UndoResetKeep,
            PreviewKey::UndoSwitch,
            PreviewKey::UndoSwitchDetach,
            PreviewKey::UndoConfigAdd,
            PreviewKey::UndoConfigUnset,
            PreviewKey::UndoStashPop,
            PreviewKey::UndoStashStore,
            PreviewKey::UndoRemoteRemove,
            PreviewKey::RemoteSetActive,
            PreviewKey::UndoActiveRemoteUnset,
            PreviewKey::BranchDeleteForce,
            PreviewKey::BranchRename,
            PreviewKey::BranchCreate,
            PreviewKey::DiscardTracked,
            PreviewKey::WorktreeAdd,
            PreviewKey::WorktreeRemove,
            PreviewKey::UndoWorktreeAddDetach,
            PreviewKey::PullBranchMove,
            PreviewKey::RemoteRename,
            PreviewKey::RemoteSetAddress,
            PreviewKey::UndoRemoteConfigAdd,
            PreviewKey::UndoRefsCreate,
            PreviewKey::UndoSymbolicRef,
            PreviewKey::UndoTagDelete,
        ],
    ),
];

/// Public async methods in `src/write/` that run no working Git command.
pub const NO_PREVIEW: &[&str] = &["push_target", "file_write", "net_plan", "pr_merge_record"];

#[cfg(test)]
mod tests {
    use super::*;

    /// The key declared at `index` (serde's variant index); `None` past the last.
    fn declared(index: usize) -> Option<PreviewKey> {
        use serde::de::IntoDeserializer;
        use serde::de::value::{Error, U32Deserializer};
        let index: U32Deserializer<Error> = u32::try_from(index).ok()?.into_deserializer();
        PreviewKey::deserialize(index).ok()
    }

    #[test]
    fn all_is_every_key_once_in_declaration_order() {
        for (i, key) in PreviewKey::ALL.into_iter().enumerate() {
            assert_eq!(Some(key), declared(i), "PreviewKey::ALL[{i}]");
        }
        assert_eq!(
            declared(PreviewKey::ALL.len()),
            None,
            "a key declared last is missing from PreviewKey::ALL"
        );
    }

    #[test]
    fn matches_literal_words_and_placeholders() {
        assert!(matches(
            "git stash apply <stash>",
            "git stash apply 'stash@{0}'"
        ));
        assert!(matches(
            "git clean -f -q -x -- <paths>",
            "git clean -f -q -x -- a.txt 'b c.txt'"
        ));
        // A placeholder stands for one or more arguments.
        assert!(!matches(
            "git clean -f -q -x -- <paths>",
            "git clean -f -q -x --"
        ));
        assert!(!matches(
            "git merge --no-edit --end-of-options <branch>",
            "git merge --end-of-options x"
        ));
        assert!(matches(
            "git stash push --include-untracked --message=<message> --",
            "git stash push --include-untracked '--message=two words' --"
        ));
        assert!(!matches(
            "git stash push --include-untracked --message=<message> --",
            "git stash push --include-untracked --message= --"
        ));
        assert!(matches(
            "git -c a=b clone --progress -- <url> <folder>",
            "git -c a=b clone --progress -- https://h/r.git /tmp/r"
        ));
    }

    #[test]
    fn templates_hold_every_key_once() {
        let t = templates();
        assert_eq!(t.len(), 98);
        assert_eq!(
            t.iter()
                .map(|p| p.key)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            98
        );
        assert!(t.iter().all(|p| p.template.starts_with("git ")));
    }
}

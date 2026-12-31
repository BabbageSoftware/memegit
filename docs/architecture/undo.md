# The undo engine

Each write the person starts on an open repository is a step in the repository's timeline, except
the few listed below, and Cmd+Z undoes the newest step that can be undone. The code is in
`crates/core/src/steps/`. The writes it wraps are on [writes.md](writes.md); how the timeline
reaches the interface is on [state-and-events.md](state-and-events.md).

## What a step is

A step is one call of a public write method of `RepoWriter`. `steps/spec.rs` says what a step is a
call of: `StepSpec` holds its `StepKind` and its `StepArgs`, and `spec::title` makes the title from
them. `spec::STEPS` lists each public write method with the kinds it files. `NOT_A_STEP` lists the
public write methods that are not steps: `push_target` (a read, which takes no write turn: it reads
in-process and runs no Git), `file_write` (the conflict editor's save, which has its own undo) and
`background_fetch` (which must never reach the timeline or the receipt). `FREE_FUNCTIONS` lists the
public functions with no repository (a clone and the checkout after it) or that write nothing
(`net_plan`). `every_public_write_method_is_a_step_or_listed` (`crates/core/tests/it/steps.rs`)
fails when a public write method is in no list.

The timeline (`Timeline` in `steps/mod.rs`) keeps the newest `MAX_STEPS` (30) steps. It lives
in the repository's `RepoWriter`, which exists once per open tab, so the steps end with the
tab. A continue, skip or abort joins the open step of the operation it finishes when the
timeline has one (`RepoWriter::joined` in `steps/wrap.rs`); with none (the operation was not
started here), it files a step of its own.

## Wrapping: how a write becomes a step

`RepoWriter::step` (and `step_cancellable`, `run_step`) in `steps/wrap.rs` is the wrapper every
public write method that is a step goes through. In one write turn it:

1. Closes the steps of an operation that ended outside the app (`close_ended_outside`).
2. Redeems the promise a confirmation was given, if any (`UndoStore::redeem`): a promise
   holds for the one write it was given for.
3. Takes the before-record (`record::before`), on the blocking pool. A recorder that panics
   counts as a recording that failed.
4. Refuses the write before it runs when `wrap::refusal` says so (below).
5. Runs the method inside a `StepScope` (`steps/scope.rs`), a task-local value, so every log
   entry the call makes is tagged with the step's number. The step's main command is the
   first entry its rule accepts: the first command matching one of the kind's preview
   templates, or for an undo its first action.
6. Takes the after-record (`record::after`). A recorder that panics after the body ran must
   not hide the body's result: the write happened, so its answer is returned, and the step
   cannot be undone.
7. Decides the step's state (`first_state`), files it, drops steps over the limit, and tells
   the listener once the turn is free.

An undo that changed nothing takes no place in the timeline (`Timeline::skip`).

## What a record holds, and where it is kept

`steps/record.rs`: a `Record` holds HEAD (`HeadRecord`: on a branch at a commit, on an unborn
branch, or detached), the operation in progress, and per kind the references (`RefsRecord`,
`steps/refs.rs`) and the files (`FilesRecord`, `steps/files.rs`).

- **References** are read in-process: the branch HEAD is on, the branches and the stash the
  arguments name, upstream settings, `perseus.activeRemote`, a worktree. The reference planners read
  only the two records and single references or objects (`refs.rs` module comment).
- **The index** is copied as a file into the undo folder (a clone on APFS), with the index's
  modification time, because Git re-reads a file only when its entry is not older than the
  index (`files::copy_index`).
- **File content** is saved as the bytes on disk, read without following a symbolic link (a
  link as its target text), written into the object store as unreachable blobs. No Git
  command and no filter runs for it. Undo writes those bytes back itself.
- **Remote settings** (`steps/remotes.rs`) and **upstream settings** (`steps/upstreams.rs`)
  are kept with the step, in memory, and end with the tab.

Where the copies live: `UndoStore` keeps index copies in
`<git dir>/perseus/undo/<pid>-<random>/` (`UNDO_DIR`), as `<step>-<phase>.index`. Every
writer has a folder of its own, so two writers on one repository (two instances of the app,
or a tab reopened while a command of the old one still runs) never read or remove each
other's copies. `UndoStore::sweep` removes folders named for a process that no longer exists,
never a folder of a live process and never one whose name is not `<pid>-…`. A file or link in
the shared folder is removed as an entry, never followed. It sweeps the folder the app used
before its rename, `<git dir>/memegit/undo/` (`OLD_UNDO_DIR`, memegit up to 0.2.5), by the same
rule, when that folder and its parent are folders and not links; nothing is ever written there.
Undo copies do not outlive the writer that made them, so nothing an old copy kept is undone from.

Limits: one step copies at most `MAX_COPY_BYTES` (256 MiB) and `MAX_COPY_FILES` (5,000) files.
Above either, the step cannot be undone.

What is protected from Git's garbage collection is narrow. Only the step kinds `refs::holds_gc`
lists set the flag: a stash drop or pop, a branch delete, a remote removal, a worktree removal,
the three resets, an amend, a rebase and a pull. While a kept step with the flag can be undone or
finished (not while its operation is still open), every Git command run through that
repository's write turn (`WriteTurn::run_as`) gets `gc.auto=0` and `maintenance.auto=false`
(`Timeline::holds_gc`, `GitCmd::hold_gc`), and the log says once: `GitPerseus keeps Git's automatic
gc off in this repository while this step can be undone`. What is held is that setting, not an
object:

- The content a discard or a conflict step (take ours, take theirs, the merge tool) saves, and
  blobs named only by an index copy (stage, unstage, staging or unstaging lines, mark resolved,
  stash apply), are not held. They rely on Git's prune age alone.
- A garbage collection or maintenance run by another program, by hand or on Git's own schedule
  is not held either.

Should a gc remove an object anyway, the undo's check refuses with `Cannot be undone: the data is
gone (Git removed it).` rather than undo part of the step.

## The checks: what an undo compares with

The engine is `steps/engine.rs`. It finds the step Cmd+Z means, runs the generic checks and
the kind's planner, runs every action's check, then runs the actions in order, inside the turn
of an `Undo` step. Nothing in the engine knows what a kind's undo does.

**The rule: a check compares the repository with what the step recorded, never with the state
as it is now.** Each `Action` carries a `Check`: `Ok` when what the action would overwrite is
still what the step left (its after-record). The references checks say it in their comment
(`refs::Shared`): "Each check here compares the repository with values the step recorded,
which the earlier actions of the same undo never change." The `files.rs` module comment adds
that the in-process work itself never compares, "because in a hard-reset undo `reset --keep`
changes the index and the files before it runs".

The generic checks (`generic_checks`) come first:

- HEAD is where the step left it (`HeadRecord::same_place` with the after-record), unless the
  kind's undo touches neither HEAD's branch nor the files (`head_free`):
  `You are <now> now; this step was made <then>.`
- No operation is in progress, unless the step was made during that same one:
  `A <operation> is in progress. Abort it to go back to where it started, or finish it.`
- The operation a step was made during is still in progress:
  `Cannot be undone: part of the finished <operation>.`
- No sparse checkout or split index: `Cannot be undone: not supported here.`

Then `prepare` runs the planner and every action's check up front, before the first action.
None runs between actions. When a check refuses, the sentence says what moved, for example
`main has moved since this step (it was a1b2c3d, it is now d4e5f6a).` or `Files Git does not
track are where the undo would write: <paths>. Move them away first.`

The commands an undo runs refuse to overwrite work by themselves too: `update-ref` with the
expected old value, `reset --keep`, `switch --no-overwrite-ignore`, `stash pop --index`,
`stash store` (`refs.rs` module comment).

No undo reaches into a submodule, whatever `submodule.recurse` says: undo keeps no copy of
the work inside one. `reset --keep`, `switch` and `restore --worktree` are run with
`--no-recurse-submodules` (each has had it since Git 2.23 or earlier, before the oldest Git
GitPerseus supports, 2.35), and every Git command an undo runs gets `submodule.recurse=false`
through the environment from the runner, as every command but a fetch, a push and a few others
does ([writes.md](writes.md#no-command-reaches-into-a-submodule)), which covers those with no
such flag (`stash pop`, `worktree add`). An index put-back compares the entries again once it
holds `index.lock`, so a `git add` made after the check is never overwritten
(`files::put_index_back`).

### An undo that stops half-way

`engine::run` runs the actions in order. A Git command that fails is taken as having changed
nothing. In-process work says itself whether it changed anything, and one that panicked counts
as a change. When the first action fails and changed nothing, the step stays undoable from the
start. Otherwise the step becomes `PartlyUndone` and the error reads `The undo stopped
half-way: <action> failed: <cause>. Press ⌘Z to finish it.`

For the actions still to run, each `Guard` captures, from the repository as it is at the stop,
the check the action must pass later (`recapture`). A finish then checks against the state the
stop left, and skips the HEAD check, since its first actions may have moved HEAD.

When a guard cannot capture its check (an error or a panic), the step is stuck. A finish then
checks that action by its `LateCheck` (`retake`). Its comment states the rule: "None of them
takes the state as it is now as its baseline, so a change made since the stop is refused." A
late check accepts what the step left, or, for the action that failed, what the undo puts back
(`files::paths_late`). In a hard-reset undo it also accepts the state the undo's own
`reset --keep` left (the commit's tree), "Never the state as it is now". While the late checks
refuse, the finish says `STUCK_FILES`, `STUCK_STAGING` or `STUCK_MOVED`, and the person may drop
the step.

### Dropping a stuck step

`RepoWriter::undo_drop` gives up a partly undone step whose checks could not be captured. The
step then cannot be undone (`Cannot be undone: its undo stopped half-way and the step was
dropped.`). The repository's working files, index and references do not change, but the saved
content and staging area it had not put back are given up: `UndoStore::remove_step`
(`steps/record.rs`) deletes the step's copies from the writer's folder under
`<git dir>/perseus/undo/`.

**What a confirmation must name:** the drop's confirmation names the paths and whether the
staging area are given up (`UndoPlan::gives_up`, `UndoPlan::gives_up_staging`). Inside the
turn, what the drop gives up is looked at again. When that is more (a path not named, or the
staging area not named), nothing is dropped: `This step changed while you were asked. Look
again.` The named paths come from outside: they are only compared, never acted on or shown.

## How each kind is undone

`engine::planner` maps each kind to `refs::plan`, `files::plan` or `mixed::plan`; the kinds with
nothing to undo have none.

| Kinds | Undo |
| --- | --- |
| Commit, Amend, ResetSoft | The branch back with `update-ref`; the changes stay staged. An undone commit's message goes back to the commit box when it is empty. |
| Merge, Pull, Rebase, CherryPick, Revert | The branch and its files back with `reset --keep`; for rebase and pull, every other branch it moved back with `update-ref`. |
| PullBranch | The branch back with `update-ref --no-deref`, once it is still a branch of its own, still where the pull left it, and checked out nowhere. What was fetched stays. |
| BranchCreate | Switch back if it switched, then delete the branch. |
| Switch, CheckoutDetached | Back to where HEAD was with `switch --no-overwrite-ignore`; a branch the switch created is deleted. |
| BranchRename | `git branch --move <new> <old>`. |
| BranchDelete | The branch again at its commit, then each of its settings. |
| Tag | The tag deleted with `update-ref`, only while it is still the tag object the step made. |
| StashSave | `git stash pop --index` of the entry the step made, once its paths are as the step left them. |
| StashDrop | The entry stored again, as the newest (`git stash store`). |
| SetUpstream, UnsetUpstream | The branch's `remote` and `merge` settings back, once they are still what the step left. |
| MatchUpstreams | Removes the upstreams it set that are still as it set them; leaves every other branch. |
| RemoteAdd | `git remote remove -- <name>`, refused when the remote's branches or any setting naming it exist now. |
| RemoteSetActive | `perseus.activeRemote` back to what it was, once it still holds what the step wrote. |
| RemoteRename, RemoteSetAddress, RemoteRemove | See `steps/remotes.rs`: rename back, set the old address again, or write the remote's settings, branches and upstreams again. |
| WorktreeAdd, WorktreeRemove | See `steps/worktrees.rs`: remove the worktree (never forced), or add it again; uncommitted files do not come back. |
| Stage, Unstage, StageLines, UnstageLines, MarkResolved | The staging area put back from the index copy. |
| TakeOurs, TakeTheirs, MergeTool, Discard | The saved file content written back, the files the step created removed, then the staging area put back. |
| ResetMixed, ResetHard, StashApply, StashPop | Composed of the actions above, each with its own check (`steps/mixed.rs`). A hard reset that Git stopped part-way (cancelled or failed after it rewrote files, before it moved HEAD) records the tracked files that now differ (`FilesRecord::rewritten`), so it is filed as one that can be undone: the undo puts the staging area back, restores those files from it with `git restore --worktree`, then the saved copies. |

Fetch, Push, DeleteRemoteBranch, Undo, Continue, Skip, Abort, FlowSetup and PullRequestMerge
have no planner.

For a step that made commits on HEAD's branch, `refs::published_check` refuses once those
commits are on the branch's upstream and were not when the step ended. The upstream is read
when the check runs, so one set after the step counts.

## When a step cannot be undone

A step's state is `UndoState`: `CanBeUndone`, `Undone`, `PartlyUndone`, `InProgress` (the open
step of an operation that stopped), or `Cannot(CannotUndo)`. `first_state` in `steps/wrap.rs`
decides it when the step is filed. The sentence comes from `engine::cannot_sentence`; the
timeline's shorter phrase comes from `cannotText` in `src/features/steps/words.ts`.

| `CannotUndo` | Sentence |
| --- | --- |
| `LeftThisMachine` | `Cannot be undone: it left this machine.` |
| `NothingToUndo` | `Nothing to undo: this step changed nothing.` |
| `UndoOfUndo` | `An undo cannot be undone.` |
| `PartOfFinished` | `Cannot be undone: part of the finished <operation>.` |
| `Aborted` | `Cannot be undone: the <operation> was aborted.` |
| `EndedBy` | `Cannot be undone: ended by <title>.` |
| `MadeDuringOperation` | `Cannot be undone: made while a <operation> was in progress.` |
| `NotStartedHere` | `Cannot be undone: the <operation> was not started here.` |
| `TooLarge` | `Cannot be undone: the changes were too large to keep a copy (<n> MB).` |
| `TooManyFiles` | `Cannot be undone: the changes were too many files to keep a copy (<n> files; GitPerseus keeps at most 5000).` |
| `UncommittedChanges` | `Cannot be undone: there were uncommitted changes.` |
| `DataGone` | `Cannot be undone: the data is gone (Git removed it).` |
| `NotSupported` | `Cannot be undone: not supported here.` |
| `NoCopy` | `Cannot be undone: GitPerseus could not keep what undo needs.` |
| `AddressHeldPassword` | `Cannot be undone: a setting of the remote held a password, so GitPerseus did not keep it.` |
| `ChangedInSettings` | `Cannot be undone here: change it in Git flow settings.` |
| `NameOutsideRule` | `Cannot be undone: the remote's name is outside GitPerseus's name rule, so GitPerseus kept nothing to undo it by.` |
| `SettingNotText` | `Cannot be undone: a setting of the remote is not text, so GitPerseus could not keep it as it is.` |
| `UpstreamNotKept` | `Cannot be undone: the earlier upstream was not one GitPerseus can put back.` |
| `OnGithub` | `Cannot be undone: it was done on GitHub.` |
| `Dropped` | `Cannot be undone: its undo stopped half-way and the step was dropped.` |
| `FetchedPullRequest` | `Cannot be undone: it fetched the pull request into a branch of its own; delete that branch if you no longer want it.` |

`TooManyFiles` prints the limit from `MAX_COPY_FILES` without a thousands separator.

## What Cmd+Z means, and scope

The timeline is per repository tab. `Timeline::target` picks the newest step that can be undone
or finished. A step that blocks hides the steps below it: a push (`Everything before the push is
published; undo stops here.`) or an open operation. A partly undone step below a block is still
offered, since finishing only completes work already half done. With nothing to undo the
sentence is `Nothing to undo in this repository.`, or with steps dropped by the limit `Nothing
to undo in this repository: older steps are not kept (only the newest 30).` The interface says
`A push came after this setting; undo stops at the push.` in place of the push sentence when the
blocked step only changed a setting (`refusalText`, `words.ts`).

`RepoWriter::undo_plan` shows what the undo would do with every check run, takes no write turn
and changes nothing. `RepoWriter::undo_run` (`write/undo_ops.rs`) runs it as an `Undo` step;
inside the turn the target must still be the same step, else `The newest step changed. Press ⌘Z
again.` Every check runs again there.

## Confirmations and promises

`RepoWriter::undo_cover` answers a confirmation: will the write it asks about be undoable? No
while an operation is in progress or in a sparse checkout or split index; for a discard or hard
reset, its copy set must fit the limits. A yes is kept as a promise (`UndoStore::promise`, at
most 8), used by the one write it covers.

`record::refuses_without_record` names the kinds whose write is refused when what undo needs
cannot be kept, because their confirmation may have promised undo: Discard (only when it did),
ResetHard, BranchDelete, StashDrop, RemoteRemove. The refusal is `GitPerseus could not keep what
undo needs, so nothing was changed.` followed by the cause. A promised write that would not be
undoable after all (an operation stopped, or undo became unsupported, after the confirmation)
is refused the same way.

## What is never recorded

Records keep setting values in five places, and only two of them ask whether a value may hold a
password or a token. (A record of file content keeps the person's files as they were, whatever
they hold.) The question is `write::remote_address::setting_holds_secret(key, value)`
(`holds_secret_in` with the setting's `SettingKind`):

- An address, and every setting that is not a ref name or refspec, holds a secret when its user
  part is not a sign-in name, or when it is an HTTP(S) or FTP(S) address with a query or
  fragment.
- `branch.<b>.merge`, `remote.<n>.fetch`, `remote.<n>.push` and `remote.<n>.followRemoteHEAD`
  hold a secret only when they hold `://` with an `@` after it.
- A key that cannot be classified is read as an address: the safe side.

Where it is asked:

- **A remote's settings.** For a remote's change of address or removal, `remotes::kept_settings`
  asks it over every value of the remote's section and of the settings removed with it, not only
  the addresses. If any may hold a secret, none is kept and the step cannot be undone
  (`AddressHeldPassword`). The sentence does not name the address, since the secret may be in
  any setting. A remote name outside `is_remote_name` is not kept either (`NameOutsideRule`),
  since it may be an address pasted into the wrong field. A step's record and title keep a remote
  name only through `remote_ops::kept_remote`.
- **Upstream settings.** `refs::upstream_config` (set and unset upstream) and
  `upstreams::upstream_entries` (match upstreams) keep `branch.<b>.remote` and `branch.<b>.merge`
  only when the value is text, passes this question and passes the shape rule
  (`upstream_value_passes`).

Where it is not asked:

- **A deleted branch's settings.** For a branch delete, and for the branch a worktree removal
  deletes, the record keeps every `branch.<name>.*` entry of the repository's file
  (`refs::kept_branch_config`). Only `remote` and `merge` are tested, by the shape rule alone; an
  upstream that fails it is left out. Every other entry (`pushRemote`, `description`, …) is kept
  as it is (a value that is not text is written back with each invalid sequence, one or more
  bytes, replaced by U+FFFD; an entry written without a value comes back as `KEY = true`, which
  for a string key such as `pushRemote` changes its meaning), and the undo writes it back with
  `git config --local --add -- KEY VALUE`, one per entry in file order
  (`refs::branch_settings_back`, used by `refs.rs` `undo_delete` and `worktrees.rs`
  `undo_remove`). Like a remote's setting, it goes through `put_back`: the log, the plan and
  any error show the value as `<value>`, the key only. A key that is not `branch.<name>.<var>`
  of exactly that branch, with a variable name Git reads, makes the undo not supported before
  anything is written.
- **An added remote's section.** For a remote add, the record keeps the new remote's section
  (`refs::section_config`), to compare with when undoing; the undo removes the remote and writes
  none of it back.
- **The active remote.** For a remote add and a change of the active remote, the record keeps the
  `perseus.activeRemote` values of the repository's file (`refs::active_remote_values`). It asks
  no secret question, but keeps a value only when it passes `is_remote_name` and names a
  configured remote; any other value is kept as absent.

How a stored value is written back: a remote's setting, and a deleted branch's setting, is put
back with `put_back` in `steps/remotes.rs`, with `--local` and after `--`, and the log, the plan
and any error show the value as `<value>`, the key only (`ActionRun::Git::logged_as`). Git's
own output for the command, kept in the log and shown as an error's detail, carries no value
either: Git's tracing is off for every run the runner starts (`runner::TRACE_VARS`). An
upstream setting is written with `--local`, after `--`, and logged as run.

The rule for a change: a new record field that holds text read from the configuration or from
the interface goes through `setting_holds_secret` (or the kind's own name rule) before it is
kept, and the step says why when it keeps nothing. The full list of secret rules is on
[security.md](security.md).

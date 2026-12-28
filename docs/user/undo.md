# Undo

Every write you start in a repository is one step.
⌘Z (Ctrl+Z on Windows and Linux) undoes the newest step that can be undone, after showing you
what it will do.
The operation log lists the recent steps and the Git commands GitPerseus ran.

## Undo the last step

1. Press ⌘Z.
   You can also choose **Undo** in the toolbar, **Undo** on the step in the operation log, or
   "Undo: <step>…" in the [command palette](command-palette.md).
2. Read the undo dialog.
   Its title names the step, for example "Undo: Commit: fix typo".
   It says what will be put back, and lists the files.
   Under **Commands** it lists the Git commands the undo will run.
3. Choose **Undo**, or **Cancel**.

The focus starts on **Undo**, so ⌘Z then Enter undoes.
While the undo runs, the left end of the status bar says "Undoing <step>".
While another write of the repository runs, ⌘Z opens nothing and a notice says
"Wait for “<name>” to finish."; the Undo buttons are disabled meanwhile.
When the undo finishes, you see "Undone: <step>".

If GitPerseus cannot undo the step, the dialog says why and offers only **Close**.
The focus is then on **Close**.
The sentences are listed below, under each case.
When a check finds the step cannot be undone, the dialog says "Cannot be undone:" and the reason,
as a sentence, for example "Cannot be undone: it left this machine." or "Cannot be undone: part of
the finished rebase."

If another step was filed after the dialog opened, choosing **Undo** gives "The newest step
changed. Press ⌘Z again."
Nothing is undone; press ⌘Z again to see the new plan.

To undo more, press ⌘Z again: each press offers the newest step left that can be undone.
There is no redo, and ⌘⇧Z does nothing.
An undo is itself a step, but "An undo cannot be undone."

## When ⌘Z does nothing

⌘Z is left alone, so it works as usual, when:

- you are typing in a text field, the commit box, a diff or the conflict editor;
- the focus is in the terminal or in a menu;
- a dialog, a question or the command palette is open;
- no repository is open.

## What can be undone

Most steps can be undone: staging, commits and amends, branch changes, merges, rebases,
cherry-picks, reverts, resets, discards, stashes and changes to remotes.

A reset that asks what happens to your work can be up to three steps: a new branch, a stash,
then the reset.
Each ⌘Z undoes one of them, the reset first (see
[Undo a reset](history-actions.md#undo-a-reset)).

GitPerseus keeps only the newest 30 steps of each repository.
Steps end when you close the repository's tab.
With nothing left, the dialog says "Nothing to undo in this repository." or "Nothing to undo in
this repository: older steps are not kept (only the newest 30)."

### Undo stops at a push

A push has left your machine, so it cannot be taken back, and neither can anything before it:
"Everything before the push is published; undo stops here."
When the step below the push only changed a setting, such as an upstream, a remote or git flow,
the sentence is "A push came after this setting; undo stops at the push."

### Undo waits for an operation

While a merge, rebase, cherry-pick or revert is in progress, the steps made during it that stay
undoable can still be undone, newest first: staging and unstaging files or lines, taking a side,
marking a file resolved (accepting an automatic resolution included) and resolving with the merge
tool.
Undoing the accept of an automatic resolution, or a side taken on a file resolved automatically,
leaves the file conflicted and resolved automatically again, with **Accept** and **Put the
conflict back** offered while it still holds what was written.
When none of those is left, the dialog says "A <operation> is in progress. Abort it to go back to
where it started, or finish it."

### Undo checks that nothing changed since

Before it puts anything back, the undo checks that the files and the staging area are as the step
left them.
If something changed since, it refuses and names what changed, for example "These files changed
after this step: <files>." or "The staging area changed after this step."
Put those files back as they were, or keep the step as it is.

### Limits on files

To undo a discard, a hard reset or a conflict resolution, GitPerseus keeps a copy of the files it
changes.
It keeps at most 5,000 files and 256 MiB per step.
A bigger step cannot be undone.
The question before a discard or a hard reset says so, for example "This cannot be undone: the
changes are too many files to keep a copy (<n> files)."
The size in these sentences is in MiB rounded up, so a step just over the limit shows "(257 MB)".

If the files grow past that limit after the question promised undo, GitPerseus changes nothing.
You see "What undo needs is <n> files, more than the 5000 it keeps a copy of." or "What undo
needs is larger than it keeps."

### Git's garbage collection

After some steps, the Git commands GitPerseus runs in that repository do not start Git's automatic
garbage collection while the step can still be undone.
These steps are: dropping or popping a stash, deleting a branch, removing a remote, removing a
worktree, a reset, amending a commit, a rebase and a pull.
The operation log's line "GitPerseus keeps Git's automatic gc off in this repository while this step
can be undone" means this: the commands GitPerseus runs leave gc off.

Some steps save data that gets no such protection: discarding changes, taking one side of a
conflict or using the merge tool, and the steps that save a copy of the staging area (staging or
unstaging files or lines, marking resolved, applying a stash).
Their saved data is kept only as long as Git's own clean-up leaves it.
A Git command you run yourself, in the terminal panel or outside GitPerseus, or a clean-up Git runs
on its own schedule, can also remove the data an undo needs.
The undo then refuses with "Cannot be undone: the data is gone (Git removed it)."

## What a step's row says

In the operation log, a step's row says where it stands:

- nothing: this is the step ⌘Z undoes now, and it has an **Undo** button;
- "undone";
- "partly undone": an undo stopped half-way; the button says **Finish undo**;
- "in progress": the step started an operation that has not finished;
- "Failed": the step's command failed.

A step that can be undone, but not yet, says why:

- "undo the step above first";
- "finish or abort the <operation> first";
- "everything before the push is published; undo stops here";
- "a push came after this setting; undo stops at the push".

## Steps that cannot be undone

A step that cannot be undone says "cannot be undone:" and the reason.
Two say it in their own words: "nothing to undo" (a fetch, or a step that failed and changed
nothing) and "aborted: nothing to undo" (the operation was aborted).

The reasons:

- "left this machine": a push, or a branch deleted on a remote.
- "an undo cannot be undone": the step was an undo.
- "there were uncommitted changes": a stash was applied or popped over uncommitted changes.
- "the data is gone (Git removed it)": Git removed something the undo needs.
- "not supported here": for example, the repository uses a sparse checkout or a split index.
- "GitPerseus could not keep a copy": GitPerseus could not save what the undo needs.
- "too many files to keep a copy (<n> files)" or "too large to keep a copy (<n> MB)": see
  [Limits on files](#limits-on-files).
- "it was done on GitHub": a pull request merged on GitHub.
- "change it in Git flow settings": git flow was set up; change it in
  [Settings](settings.md#git-flow).

Reasons that come from an operation (a merge, rebase, cherry-pick or revert):

- "made while a <operation> was in progress": the step ran during the operation.
  Staging, unstaging and resolving files during the operation can still be undone.
- "part of the finished <operation>": the operation it belonged to has finished.
- "the <operation> was not started here": a continue, skip or abort of an operation that was not
  started in GitPerseus.
- The row "ended by <step>: cannot be undone": another step, or another program, ended the
  operation this step started.

Reasons that come from remotes:

- "a setting of the remote held a password, so GitPerseus did not keep it".
- "the remote's name is outside GitPerseus's name rule, so GitPerseus kept nothing to undo it by".
- "a setting of the remote is not text, so GitPerseus could not keep it as it is".
- "the earlier upstream was not one GitPerseus can put back".
- "it fetched the pull request into a branch of its own; delete that branch if you no longer want
  it".

## When an undo stops half-way

If an undo cannot finish, the step shows "partly undone".
Press ⌘Z again to finish it: the dialog's title then starts with "Finish undo:", and the status bar says
"Finishing undo of <step>".

Finishing is refused while things are not as the undo left them:

- "The undo stopped half-way, so it can be finished only once that is again as the step or the
  undo left it; or drop the step."
  A sentence saying what changed comes before it.
- "The staging area changed after the undo stopped half-way. Put it back as it was then (unstage
  what you staged since), and press ⌘Z again."
- "GitPerseus could not look at the files where the undo stopped, so it cannot finish it yet. Press
  ⌘Z again once they can be read, or drop the step."
- "GitPerseus could not look at the staging area where the undo stopped, so it cannot finish it yet.
  Press ⌘Z again once it can be read, or drop the step."
- "GitPerseus could not look at the files where the undo stopped, so it does not finish it."

When GitPerseus cannot check the finish, the dialog offers **Drop step** next to **Close**.
Dropping a step gives up what it had saved, so it can no longer be undone.
The question is "Drop the step “<step>”?", the button is **Drop step**, and it can say:

- "Dropping this step gives up the changes it had saved and not yet put back: <n> files."
- "It also gives up the staging area this step had saved: what was staged then cannot be put back."
- "This step can then no longer be undone. Nothing in the repository changes."

While the drop runs the button says "Dropping…".
Afterwards you see "Dropped: <step>. It can no longer be undone."
The step's row then says "cannot be undone: its undo stopped half-way and the step was dropped".

A drop can be refused:

- "This step changed while you were asked. Look again."
  The dialog then shows the plan as it is now.
- "Nothing was dropped: this step's undo is not stuck."

## Read the operation log

1. Choose **Operation log** in the bottom panel's strip.
   If the panel is collapsed, choose ▴ first.
2. Read the steps, newest first.

Each step row shows its time, its title, how long it took and its state.
An undone step's title is struck through.

Click a step to see the Git commands it ran.
Commands that belong to no step, such as background fetches, show as rows of their own.
A background fetch is marked "automatic".

Each command row shows its time, the command, and how it ended: its duration, "exit <code>", or
"did not finish".
Click it to see "$" and the command, then its output, or "(no output)".

With no Git command run yet, the log says "No Git command has run yet."

### What the log keeps

- The newest 500 commands.
- At most 64 KiB of output per command: the start and the end.
- No secrets: secrets GitPerseus knows of are replaced with "[redacted]", and credentials in
  addresses are removed.
- Control and direction characters are shown as their code, such as `[U+202E]`.

The log lasts while GitPerseus runs.
Commands you type in the terminal are not in it.

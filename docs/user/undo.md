# Undo

Every write you start in a repository is one step.
⌘Z undoes the newest step that can be undone, after showing you what it will do.
The operation log lists every step and every Git command memegit ran.

## Undo the last step

1. Press ⌘Z.
   You can also choose **Undo** in the toolbar, **Undo** on the step in the operation log, or
   "Undo: <step>…" in the [command palette](command-palette.md).
2. Read the undo dialog.
   Its title names the step, for example "Undo: Commit: fix typo".
   It says what will be put back, and lists the files.
   Under **Commands** it lists the Git commands the undo will run.
3. Choose **Undo**, or **Cancel**.

The focus starts on **Undo**.
When the undo finishes, you see "Undone: <step>".

To undo more, press ⌘Z again: each press undoes the next older step.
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

memegit keeps only the newest 30 steps of each repository.
Steps end when you close the repository's tab.
With nothing left, ⌘Z says "Nothing to undo in this repository." or "Nothing to undo in this
repository: older steps are not kept (only the newest 30)."

Undo stops at a push.
A push has left your machine, so it cannot be taken back, and neither can anything before it:
"Everything before the push is published; undo stops here."

Undo also waits while a merge, rebase, cherry-pick or revert is in progress:
"A <operation> is in progress. Abort it to go back to where it started, or finish it."

To undo a discard, a hard reset or a conflict resolution, memegit keeps a copy of the files it
changes.
It keeps at most 5,000 files and 256 MiB per step.
A bigger step cannot be undone.
The question before a discard or a hard reset says so, for example "This cannot be undone: the
changes are too many files to keep a copy (<n> files)."

If the files grow past that limit after the question promised undo, memegit changes nothing.
You see "What undo needs is <n> files, more than the 5000 it keeps a copy of." or "What undo
needs is larger than it keeps."

While a step can still be undone, memegit keeps Git's automatic garbage collection off in that
repository, so the data the undo needs is not removed.

## Steps that cannot be undone

The operation log shows why a step cannot be undone.
These are the reasons:

- "left this machine": a push, or a branch deleted on a remote.
- "nothing to undo": a fetch, or a step that failed and changed nothing.
- "an undo cannot be undone": the step was an undo.
- "there were uncommitted changes": a stash was applied or popped over uncommitted changes.
- "the data is gone (Git removed it)": Git removed something the undo needs.
- "not supported here": for example, the repository uses a sparse checkout or a split index.
- "memegit could not keep a copy": memegit could not save what the undo needs.
- "it was done on GitHub": a pull request merged on GitHub.
- "change it in Git flow settings": git flow was set up; change it in
  [Settings](settings.md#git-flow).
- "made while a <operation> was in progress": the step ran during a merge, rebase, cherry-pick or
  revert.
- "part of the finished <operation>": the operation it belonged to has finished.
- "aborted: nothing to undo": the operation was aborted.
- "too many files to keep a copy" or "too large to keep a copy": see the limits above.

Changes to remotes have reasons of their own.
A remote whose settings held a password: "a setting of the remote held a password, so memegit did
not keep it".
A pull request fetched into its own branch: "it fetched the pull request into a branch of its own;
delete that branch if you no longer want it".

## When an undo stops half-way

If an undo cannot finish, the step shows "partly undone".
Press ⌘Z again to finish it: the dialog's title then starts with "Finish undo:".

If memegit cannot finish it, the dialog shows why, with **Close** and, when possible,
**Drop step**.
Dropping a step gives up what it had saved, so it can no longer be undone.
The question is "Drop the step “<step>”?", the button is **Drop step**, and it can say:

- "Dropping this step gives up the changes it had saved and not yet put back: <n> files."
- "It also gives up the staging area this step had saved: what was staged then cannot be put back."
- "This step can then no longer be undone. Nothing in the repository changes."

Afterwards you see "Dropped: <step>. It can no longer be undone."

## Read the operation log

1. Choose **Operation log** in the bottom panel's strip.
   If the panel is collapsed, choose ▴ first.
2. Read the steps, newest first.

Each step row shows its time, its title, how long it took and its state.
An undone step's title is struck through.
A failed step says "Failed".
The step that ⌘Z would undo has an **Undo** button, or **Finish undo** when it is partly undone.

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
- No secrets: secrets memegit knows of are replaced with "[redacted]", and credentials in
  addresses are removed.
- Control and direction characters are shown as their code, such as `[U+202E]`.

The log lasts while memegit runs.

# Stashes

A stash puts your uncommitted changes aside and leaves a clean working tree.
You can bring the changes back later, on the same branch or on another.

## Stash your changes

1. Choose **Stash** in the toolbar.
   The dialog "Stash all changes" opens.
2. Optionally, type a **Message (optional)**.
3. Choose **Stash**.

The dialog says "Untracked files are stashed too. Ignored files are not."
GitPerseus runs `git stash push --include-untracked`.
Staged changes, unstaged changes and untracked files all go into the stash.

With nothing to stash, you see "There are no local changes to stash." and no stash is made.

## See your stashes

Stashes are listed in the **Stashes** section of the references panel, newest first.
Each line shows the stash's number and its message.
Stash 0 is the newest.

- Click a stash to show its commit in the graph.
- Type in the panel's filter field to find a stash by its message.

## Bring changes back

- **Pop** in the toolbar pops the newest stash.
  It is disabled with "No stash to pop" when there is none.

For any stash, right-click it in the **Stashes** section, or choose **⋯** at the end of its line
("Actions for stash N"):

- **Apply stash N** "Restores its changes and keeps the stash".
- **Pop stash N** "Restores its changes and drops the stash, unless they conflict".

When the changes conflict with your working tree, the stash is kept, apply or pop alike.
The conflict banner shows; see [Conflicts](conflicts.md).

From the [command palette](command-palette.md) you can also choose "Apply a stash…",
"Pop a stash…" or "Drop a stash…", then pick the stash.

## Drop a stash

Dropping deletes a stash without applying it.

1. Open the stash's menu.
2. Choose **Drop stash N…**.
3. Read the question "Drop stash N?" and choose **Drop**.

The body says "The stash “<message>” is deleted without being applied."
It then says the changes saved in it are removed, or lost when the drop cannot be undone.

## Undo

Stash, apply, pop and drop are steps you can undo with ⌘Z (Ctrl+Z on Windows and Linux).
An apply or a pop made while you had uncommitted changes cannot be undone: "Cannot be undone: there
were uncommitted changes."
See [Undo](undo.md).

## When a stash action is refused

- "There is no stash entry N."
  The stash is gone.
- "A <operation> is in progress. Continue or abort it first."
  Apply and pop wait until the merge, rebase, cherry-pick or revert is finished or aborted.
- "Some files have unresolved conflicts. Resolve them first."
- "The stash list changed. Refresh and try again."
  Another stash was saved or dropped since the list was read, so GitPerseus did nothing.
  GitPerseus never acts on a different stash than the one you chose.

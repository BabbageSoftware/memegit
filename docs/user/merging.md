# Merging

A merge brings the commits of another branch, a remote branch or a tag into the current
branch.

## Merge from a menu

1. Right-click the branch (or remote branch, or tag) you want to bring in, in the left panel or
   in the graph.
2. Choose `Merge NAME into CURRENT`.

From the palette, choose `Merge into CURRENT…`, then the branch.
See [The command palette](command-palette.md).

The merge entries are not offered in a repository with no commit yet.

## Merge by dragging

1. Press on a branch's line in the left panel, or its pill in the graph, and move the pointer.
   A chip with the branch's name follows the pointer.
2. Drop it on the working row (the row pinned above the graph) or on the current branch's name.
   The drop opens a menu named `NAME and CURRENT`.
3. Choose `Merge NAME into CURRENT` or `Rebase CURRENT onto NAME`.

A drop never runs anything by itself: it always opens the menu.
Press Escape, right-click, or switch away from the window to end a drag without a drop.

### Drop on another branch

Drop a branch, a remote branch or a tag on a local branch that is not the current one.
Over a branch that takes the drop, the chip reads `NAME → TARGET`.
The menu then offers two-step entries:

- `Switch to TARGET, then merge NAME into it`
- `Switch to TARGET, then rebase it onto NAME`
- `Switch to TARGET, then merge CURRENT into it`, which merges the branch you are on now into
  the target

Their tip says: `Two steps: the switch and the action. Each can be undone on its own.`
The second step runs only when the switch succeeded.
When the switch ran and the second step did not, a notice says, for example, `You are on
TARGET now: the switch ran, “Merging NAME” did not. Undo (⌘Z) switches back.` (Ctrl+Z on Windows and Linux)
When the second step stopped and is still in progress, the notice says to abort it first,
then undo.

A tag that has the same name as a local branch is named `tag NAME` in these entries.

## Fast-forward

By default every merge makes a merge commit, even when the current branch has nothing of its
own.
So the merged branch stays visible in the history.

To change this, open [Settings](settings.md), section **General**, row **Merging**, and tick
**Fast-forward merges when possible**.
Its help says: `Off: a merge always makes a merge commit, so the merged branch stays visible in
the history. On: when the current branch has nothing of its own, it just moves forward.`

The app tells Git explicitly which way to merge.
Your own Git setting for fast-forward merges is not read.
A merge commit takes Git's default message; you are not asked for one.

## What you see before a merge

When a merge entry has the focus in a menu, or while you drag over the working row or the
current branch, the app shows what the merge would do.
The working row shows one sentence, and the graph marks the commits it would touch.

The sentences:

- `Merge: CURRENT already contains NAME. Nothing would change.`
- `Merge: CURRENT would move forward 3 commits to NAME, with no merge commit.`
- `Merge: a new merge commit would join NAME into CURRENT, bringing in 3 commits.`
- `Merge: no preview for this one.`

The same works for a rebase; see [Rebase](rebase.md).
Until the fast-forward setting is known, a merge shows no preview.
Closing the menu clears the preview.

## What you see after a merge

The merge is one step: its receipt appears in the status bar and it can be undone.
See [Notifications](notifications.md) and [Undo](undo.md).

Merging something that is already merged changes nothing.

## When a merge stops

A merge that meets conflicts stops.
The conflict banner appears under the toolbar: `The merge stopped.` and the number of
conflicted files left.
Resolve them, then press **Continue**, or press **Abort**.
See [Conflicts](conflicts.md).

While a merge, rebase, cherry-pick or revert is stopped, no other merge can start.

## If something goes wrong

- `A merge is in progress. Continue or abort it first.`
  (Or rebase, cherry-pick, revert.)
  Finish the stopped operation from the conflict banner.
- `Some files have unresolved conflicts. Resolve them first.`
  Files are still conflicted, for example after applying a stash.
  Resolve them in the working changes.
- `There is no branch, tag or commit named "NAME".`
  The branch was deleted or renamed meanwhile.
- `"NAME" does not point at a commit.`
  The reference does not lead to a commit and cannot be merged.
- `Wait for “WRITE” to finish.`
  Wait for the running change to finish.
- When Git refuses because the merge would overwrite your uncommitted changes, the notice shows
  Git's own words.
  Commit or stash your changes first; see [Stashes](stashes.md).

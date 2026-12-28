# Rebase

A rebase replays the commits of the current branch on top of another branch.
An interactive rebase lets you reorder, reword, squash, fix up or drop the commits of the
current branch first.

## Rebase onto a branch

1. Right-click a branch, a remote branch or a tag, in the left panel or in the graph.
2. Choose `Rebase CURRENT onto NAME`.

You can also drag the branch onto the working row and choose `Rebase CURRENT onto NAME` in the
drop menu.
See [Merging](merging.md) for dragging.
From the palette, choose `Rebase CURRENT onto…`.

Merge commits on the current branch are not replayed as merges.
The commits they brought in are replayed one by one, so the result is a straight line.

When the entry has the focus, the working row shows what the rebase would do:

- `Rebase: CURRENT is already on top of NAME. Nothing would change.`
- `Rebase: CURRENT would move forward 3 commits to NAME.`
- `Rebase: up to 3 commits of CURRENT would be copied onto NAME.`

A rebase is one step, and it can be undone.
See [Undo](undo.md).

## Open the interactive rebase

- `Rebase interactively onto NAME…` on a branch's or a tag's menu: replays the current branch's
  commits that NAME does not have, onto NAME.
- `Rebase interactively from here…` on a commit's menu in the graph: lists that commit and every
  later one of the current branch.
- `Squash N commits…`, `Drop N commits…` or `Rebase interactively from here…` on the menu of a
  run of selected commits.
  Squash and Drop open the dialog with those lines already set.
- From the palette: `Rebase CURRENT interactively onto…` or `Rebase CURRENT interactively
  from…`.

The interactive rebase needs HEAD on a branch.
On a detached HEAD the entries are disabled with `HEAD is not on a branch. Switch to a branch to
rebase its commits interactively.`

## The list

The dialog's title reads, for example, `Rebase 4 commits of main`.
The commits are listed newest first, as in the graph.
Each line shows the short id, the subject and an action.

- Change a line's action with its menu, or press `p`, `r`, `s`, `f` or `d` on the focused line.
- Move a line by dragging its handle (tip `Drag to move`), or with Alt+Up and Alt+Down.
- Up and Down move the focus between lines.

Under the list, a line gives the result, for example `Result: 3 commits.`
When some of the commits are already on a remote branch, a warning says, for example, `2 of
these commits are already on origin/main. Rewriting them means a force push.`

## What you can do to each commit

- **Pick** keeps the commit as it is.
- **Reword** keeps the commit and opens its message in a field under the line, to edit.
- **Squash** joins the commit into the nearest kept line below it, and joins the messages.
  The joined message opens in a field under that line, prefilled as Git joins messages.
- **Fixup** joins the commit into the nearest kept line below it and keeps that line's message.
- **Drop** removes the commit; its line is struck through and stays in the list.

Set the oldest line to Squash or Fixup and there is nothing below it to join into: **Rebase** is
then disabled with `Commit ID has nothing below it to join into.`
A message field you leave as it was sends nothing: a reword is then a pick.
A commit whose message is not stored as UTF-8 can be picked, moved or dropped, not reworded or
joined.

## Run the rebase

Press **Rebase**.
The button reads `Rebasing…`, and the dialog is locked until Git answers.
When the rebase ran (done, or stopped on a conflict), the dialog closes.
When it was refused, the refusal shows in the dialog, with your lines and messages as you left
them.

**Rebase** is disabled, with the reason as its tip, when:

- `Nothing would be left.`
- `Commit ID has nothing below it to join into.`
- `A reworded or squashed commit needs a message.`
- `Nothing would change: choose an action or move a line first.`
- `Commit or stash your changes first.`
- another change runs: `Wait for “…” to finish`

Press **Cancel** or Escape to close the dialog.
When you typed a message, the app asks `Discard the messages you typed?` first.

## Limits

- At most 200 commits are rebased interactively.
- A range that holds a merge commit is refused.
- The list is read when the dialog opens.
  If the branch changes before you press **Rebase**, the rebase is refused.

## Continue, skip or abort

A rebase that meets conflicts stops, and the conflict banner appears under the toolbar.
It reads `The rebase stopped.` and, for example, `Rebasing: commit 2 of 5.`
During a rebase the two sides are called `Branch being rebased onto` and `Your commit`.

- **Continue** goes on once every conflicted file is resolved.
  Before that it is disabled with, for example, `Resolve 2 conflicted files first`.
  In an interactive rebase, each commit keeps the message the dialog showed or you typed; no
  editor opens.
  When nothing is left of a commit others were squashed into, it asks first: `Continue the
  rebase?`, with the body `Nothing is left of this commit. Continuing drops it and the commits
  squashed into it.`
- **Skip** leaves out the commit the rebase stopped at, with its changes.
  It asks first: `Skip this commit of the rebase?`, with **Skip commit**.
  When others were squashed into that commit, it adds `Skipping this commit also drops the
  commits squashed into it.`
- **Abort** ends the rebase and returns HEAD and the branch to where they were.
  It asks first: `Abort the rebase?`, with **Abort the rebase**.

The same actions are in the palette: `Continue the rebase`, `Skip this commit of the rebase…`
and `Abort the rebase…`.
See [Conflicts](conflicts.md) for resolving the files.

When a hook or signing refused a message you typed, the banner says so: `A hook or signing
refused the message you typed for this commit, which Git made with its old message: Continue to
try the message again, Skip to keep the commit with its old message, or Abort to end the
rebase.`
Skip then asks with this body:
`Git made this commit with its old message, and Skip keeps it so: the message you typed is not
used, and commits squashed into it still join it. Git's skip also resets the files to this
commit: changes you have not committed to tracked files are lost. The rebase then goes on with
the next commit.`
Stash those changes before you press **Skip commit** (see [Stashes](stashes.md)), or they are
lost.

When a commit was made at the stop and nothing is conflicted, the banner says `Nothing is
conflicted. A commit was made at this stop. Skip leaves out the commit the rebase stopped at, not
yours. Continue to go on, or Abort to end the rebase.`

## If something goes wrong

- `The branch changed since you opened this. Open it again.`
  The branch moved after the dialog read it.
  Open the dialog again.
- `That is more than 200 commits. GitPerseus rebases up to 200 interactively.`
  Start from a later commit.
- `These commits include a merge. GitPerseus does not rebase merges interactively.`
  Start after the merge, or use the [terminal panel](terminal.md).
- `That commit is not on the current branch.`
  Choose a commit of the current branch.
- `The current branch has no commits yet: there is nothing to rebase.`
- `These commits are not all on the current branch.`
  The selected run reaches outside the current branch.
- `The rebase was cancelled. If Git had begun it, the conflict banner shows it in progress:
  continue or abort it there.`
- `Git stopped the rebase: unstaged changes, an untracked file in the way, a hook or signing can
  stop it. Run git status in the terminal panel to see why. The rebase is still in progress:
  continue or abort it.`
  Look in the [terminal panel](terminal.md), then continue or abort from the banner.
- `Git could not apply a commit. The rebase is still in progress: continue or abort it.`
- `Stage your changes or discard them, then continue.`
  Git will not continue over changes to tracked files it was not given.
  Stage them in the [working changes](working-changes.md), or discard them, then press
  **Continue**.
- `Continue tries again only the message you typed, not the changes you staged. Stash them
  first, then continue.`
  Stash the staged changes (see [Stashes](stashes.md)), then press **Continue**.
- `A rebase is in progress. Continue or abort it first.`
  Finish the stopped operation from the banner first.

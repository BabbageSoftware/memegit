# History actions

From a commit in the graph you can copy its changes, undo them in a new commit, move your branch to
it, or look at it on its own.

## Open a commit's menu

In the [commit graph](commit-graph.md), right-click the commit, or select it and press Shift+F10 or
the context-menu key.
The menu is titled "Commit" and the commit's short id, for example "Commit abc1234".

The same actions are in the [command palette](command-palette.md).
Hover over an item to read what it does.
A disabled item's tooltip says why.

On the commit HEAD points at, the menu starts with **Amend last commit…**.
It opens your working changes with **Amend last commit** ticked.
See [Committing](committing.md#amend-the-last-commit).

## Cherry-pick a commit

**Cherry-pick abc1234** "Applies abc1234's changes on top of" your current branch, as a new commit.

## Revert a commit

**Revert abc1234** "Commits the opposite of abc1234's changes on" your current branch.
The new commit gets Git's usual revert message; no editor opens.

Cherry-pick and revert are disabled for a merge commit, with the reason "memegit cannot do this
with a merge commit: it needs a choice of parent".

If either stops on a conflict, the conflict banner shows.
See [Conflicts](conflicts.md).

## Reset your branch to a commit

A reset moves your current branch to the chosen commit.
The commit menu offers three entries:

- **Reset main here…**: "Moves the branch; asks what happens to your work".
- **Reset main here: soft**: "Moves the branch; your changes stay, staged".
- **Reset main here: mixed**: "Moves the branch; your changes stay, unstaged".

Soft and mixed run at once, without a question.

The menu of another local branch, a remote branch or a tag offers **Reset main to NAME…**, next
to its merge and rebase entries.
Use it, for example, to put main back where `origin/main` is when your local main went ahead.
It is disabled with "main is already at NAME" when both are at the same commit.
The commit is the one NAME was at when you opened the menu.

When HEAD is not on a branch, there is no branch to reset.
The reference menus do not offer the entry, and **Reset here…** in the commit menu is disabled
with "HEAD is not on a branch. Switch to a branch to reset it."

### What happens to your work

**Reset main here…** and **Reset main to NAME…** open the question "Reset main to NAME?".
It first says what the reset changes:

- `main moves to abc1234: Fix the parser`
- `3 commits leave main.`, `1 commit leaves main.` or `No commit leaves main.` memegit counts up
  to 10,000 commits; past that it says `More than 10000 commits leave main.`
- `Uncommitted changes in 2 files.`, `… in 1 file.` or `No uncommitted changes.`

Then it asks "What happens to your work", with three choices.
The first choice that is not disabled is selected.

1. **Keep my work on a new branch, then reset.**
   A new branch is created where main is now, so the commits that leave main stay on it.
   Its name is in the field **New branch:**; it starts as `main-backup`, or `main-backup-2`,
   `main-backup-3` when that name is taken.
   Uncommitted changes, untracked files too, go to a stash first.
   The name is checked as in the new branch dialog: "A branch named NAME exists." or "That is not
   a valid branch name." shows under the field, and the dialog stays open so you can change it.
   This choice is disabled with "No commit leaves main, so a new branch has nothing to keep."
2. **Stash my changes, then reset.**
   Uncommitted changes, untracked files too, go to a stash.
   The commits that leave main stay on no branch.
   This choice is disabled with "There are no uncommitted changes."
3. **Discard everything, then reset.**
   This is a hard reset.
   Under it, memegit says whether it can be undone, and what is removed:
   - every staged change, and every unstaged change to a tracked file, is removed (or lost, when
     it cannot be undone);
   - untracked files are kept, except those in the way of files in abc1234: Git overwrites or
     removes them;
   - commits on main that abc1234 does not contain are no longer on it.

The button is **Reset**, or **Reset hard** in red for the third choice.
**Reset hard** works only when pressed, not with Enter, and not in the first moment after the
question opens.

When no commit leaves main and there are no uncommitted changes, there is nothing to choose.
The question says "Nothing is lost." and the button is **Reset**.

The stash is named "Before resetting main to abc1234".
Find it in the stash list to get your changes back (see [Stashes](stashes.md)).

memegit refuses the reset when an operation such as a merge or a rebase is stopped, and, unless
you discard everything, when a tracked file has become a folder, because the reset would delete
the files inside it.
The message ends "Move them away first. Nothing was changed."

If a part fails, the parts after it do not run, and the message says what was done, for
example "The new branch was created; the reset did not happen."

### Undo a reset

You can undo a reset with ⌘Z (Ctrl+Z on Windows and Linux).

A reset from the question is up to three steps: the new branch, the stash, then the reset.
Each ⌘Z undoes one of them, the newest first:

- **Keep my work on a new branch**: the first ⌘Z puts main back; the second takes the changes out
  of the stash and back into their files; the third deletes the new branch.
- **Stash my changes**: the first ⌘Z puts main back; the second takes the changes out of the stash
  and back into their files.
- **Discard everything**: one ⌘Z puts main and your changes back, when the question said you can.

See [Undo](undo.md).

## What you see before you choose

When a cherry-pick, revert or reset item has the focus in the menu, the working row says what it
would do, and the graph marks the commits it would touch, as for a merge (see
[Merging](merging.md#what-you-see-before-a-merge)).
For example:

- `Cherry-pick: a copy of abc1234 would be added on top of main.`
- `Revert: main does not contain abc1234, so there may be nothing to undo.`
- `Reset: main would move back to abc1234; 3 commits would leave it.`

Where memegit cannot be sure, it says so, for example `Reset: no preview for this one.`
Nothing runs until you choose the item.

## Check out a commit

**Check out abc1234** "Detaches HEAD at this commit".
The toolbar's branch caption then says "detached at abc1234".
To get back on a branch, switch to one; see [Branches](branches.md).

## Other items

- **New branch here…** creates a branch at this commit.
  See [Branches](branches.md).
- **Rebase interactively from here…** "Reorders, rewords, squashes or drops this commit and every
  later one of" your branch.
  See [Rebase](rebase.md).
- **Open on GitHub** shows when the active remote is on GitHub.

## Act on several commits

Select a run of commits first; see [Select commits](commit-graph.md#select-commits).
Its menu is titled with the number of commits, for example "3 commits".

- **Cherry-pick 3 commits**: "Applies these 3 commits on top of" your branch, oldest first.
  It is disabled with "These commits include a merge." when the run holds a merge commit.
- **Squash 3 commits…**: "Joins these 3 commits into one. Opens the interactive rebase to edit the
  message."
- **Drop 3 commits…**: "Removes these 3 commits from" your branch.
  "Opens the interactive rebase to confirm."
- **Rebase interactively from here…**
- **Copy 3 commit ids**: copies the full ids, one per line.

**Drop** is disabled for the newest commits of your branch, with the reason "These are the newest
commits of main. Reset main to the commit below them instead."

## When an action is disabled or refused

- "There is no commit on the current branch yet"
  The branch has no commits.
- "HEAD is not on a branch. Switch to a branch to rebase its commits interactively."
  HEAD is detached.
- "These commits include a merge. memegit does not rebase merges interactively."
  The commits from here on include a merge commit.
- "A selection holds at most 200 commits."
  The run is too long.

memegit can also refuse once you have chosen an action:

- "A <operation> is in progress. Continue or abort it first."
  Finish or abort the merge, rebase, cherry-pick or revert first.
- "Some files have unresolved conflicts. Resolve them first."
- "There is no commit <id> in this repository."

When a cherry-pick or revert fails part-way, the message ends with
"The <operation> is still in progress: continue or abort it."
See [Conflicts](conflicts.md).

## Use drag and drop

You can also drag a commit or a run onto a branch or the working row to cherry-pick, revert or
reset.
See [Drag and drop](commit-graph.md#drag-and-drop).

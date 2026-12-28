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

Cherry-pick and revert are disabled for a merge commit, with the reason "GitPerseus cannot do this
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
This is also so while a rebase is stopped, because Git leaves HEAD on no branch until the rebase
ends: use **Abort** or **Continue** in the banner instead.

GitPerseus's hard reset never changes the work inside submodules, even when your Git configuration
sets `submodule.recurse`: a submodule keeps its files and its commit as they are.

### What happens to your work

**Reset main here…** and **Reset main to NAME…** open the question "Reset main to NAME?".
It first says what the reset changes:

- `main moves to abc1234: Fix the parser`
- `3 commits leave main.`, `1 commit leaves main.` or `No commit leaves main.` GitPerseus counts up
  to 10,000 commits; past that it says `More than 10000 commits leave main.`
- `Uncommitted changes in 2 files.`, `… in 1 file.` or `No uncommitted changes.` Changes inside a
  submodule are not counted; when there are any, it says `Changes inside submodules stay as they
  are.`
- When ignored files are where abc1234 has files: `2 ignored files are in the way of files in
  abc1234: the reset replaces them.`, then the first few of their names.

If main has moved, or you are no longer on main, by the time the question has read this, the
question closes.

Then it asks "What happens to your work", with three choices.
The first choice that is not disabled is selected.

1. **Keep my work on a new branch, then reset.**
   A new branch is created where main is now, so the commits that leave main stay on it.
   Its name is in the field **New branch:**; it starts as `main-backup`, or `main-backup-2`,
   `main-backup-3` when that name is taken.
   Uncommitted changes, untracked files too, go to a stash first.
   The name is checked as in the new branch dialog: "A branch named NAME exists.", "Each part of
   a branch name is at most 250 bytes long.", "That is not a valid branch name." or "A tag or a
   remote branch already has that name." shows under the field, and the dialog stays open so you can change it.
   This choice is disabled with "No commit leaves main, so a new branch has nothing to keep."
2. **Stash my changes, then reset.**
   Uncommitted changes, untracked files too, go to a stash.
   The commits that leave main stay on no branch.
   This choice is disabled with "There are no uncommitted changes."
3. **Discard everything, then reset.**
   This is GitPerseus's hard reset, the same as **Reset here: hard** was before GitPerseus asked this
   question; like every hard reset in GitPerseus, it leaves the work inside submodules as it is.
   Under it, GitPerseus says whether it can be undone, and what is removed:
   - every staged change, and every unstaged change to a tracked file, is removed (or lost, when
     it cannot be undone);
   - untracked files are kept, except those in the way of files in abc1234: Git overwrites or
     removes them;
   - commits on main that abc1234 does not contain are no longer on it.

The first two choices lose nothing:

- When ignored files are in the way, both say "The ignored files in the way are replaced; ⌘Z
  brings them back.": GitPerseus keeps a copy of them for undo.
  When it cannot keep that copy (more than 5,000 files or 256 MiB, or a file it cannot read),
  both are disabled with "Ignored files are in the way of files in abc1234, and undo cannot keep
  a copy of them. Move them away first."
  That is also so in a repository where undo keeps no copies at all (a sparse checkout or a
  split index), whenever any ignored file is in the way.
  Ignored files inside a folder that is untracked as a whole count too.
  GitPerseus checks up to 10,000 untracked files where abc1234 has files; when there are more, both
  are disabled with "Too many untracked files are where the target has files to check each one.
  Move them away first."
- Both are disabled while an operation such as a merge or a rebase is stopped, or files have
  unresolved conflicts, with the same sentence as elsewhere ("A merge is in progress. Continue or
  abort it first."), because a stash cannot hold a conflict.
  **Discard everything** still works then: it clears the conflicts, as a hard reset does.
  A stopped rebase is different: HEAD is on no branch then, so the question does not open.
- Both are disabled with 'A file was added with "git add -N", which Git cannot stash. Stage or
  remove it first. Nothing was changed.' when such a file is in the index.
- They leave the work inside submodules as it is, even when your Git configuration sets
  `submodule.recurse`.

The button is **Reset**, or **Reset hard** in red for the third choice.
**Reset hard** works only when pressed, not with Enter, and not in the first moment after the
question opens.

When no commit leaves main, there are no uncommitted changes and no ignored file is in the way,
there is nothing to choose.
The question says "Nothing is lost." and the button is **Reset**.

When the reset is done, a notice says where things went, for example "main was reset to abc1234.
Its commits are on main-backup. Your changes are in the stash “Before resetting main to abc1234”."
Find the stash in the stash list to get your changes back (see [Stashes](stashes.md)).
An untracked file that abc1234 also has is in the stash too, and the reset writes abc1234's file
in its place.
Applying or popping that stash then stops on that file, because it is already there, and the
stash stays in the list: move the file away, then apply the stash again.

GitPerseus refuses the reset when a tracked file has become a folder, because the reset would delete
the files inside it.
The message ends "Move them away first. Nothing was changed."
If you moved main, or switched to another branch, after the question opened, the reset is
refused with "The branch has moved since the question was asked. Nothing was changed." or "HEAD
is no longer on that branch. Nothing was changed."

If a part fails, or you cancel it while it runs, the parts after it do not run, and the message
says what was done, read from the repository after the part stopped, for example "The new branch
was created; the reset did not happen." or "Your changes are in the newest stash; the reset did
not happen."
A cancel that comes after Git finished the reset changes nothing: the reset is done, and the
notice says so.
A cancel that comes while Git is rewriting files, before it moved main, says where your work is
and then "The reset may not have finished: some files were changed."
⌘Z then puts those files back, and the next ⌘Z takes your changes out of the stash as usual.
If the stopped reset had already created a file that only abc1234 has, that file stays after
⌘Z, as an untracked file.
If one of your own untracked files with the same path is in the stash, the next ⌘Z is refused
with "Files Git does not track are where the undo would write: … Move them away first."
Remove or move that file, then press ⌘Z again.
A cancel of **Discard everything** says nothing, as the cancel of any hard reset does, even when
some files were already changed: ⌘Z puts them back.
The notice names the new branch and the stash only when they were made.
If the new branch cannot be created, the message is "The new branch could not be created.
Nothing was changed."
A cancel before any part ran says nothing, because nothing was done.

### Undo a reset

You can undo a reset with ⌘Z (Ctrl+Z on Windows and Linux).

A reset from the question is up to three steps: the new branch, the stash, then the reset.
Each ⌘Z undoes one of them, the newest first:

- **Keep my work on a new branch**: the first ⌘Z puts main back, with any ignored files that
  were in the way; the second takes the changes out of the stash and back into their files; the
  third deletes the new branch.
- **Stash my changes**: the first ⌘Z puts main back, with any ignored files that were in the
  way; the second takes the changes out of the stash and back into their files.
- **Discard everything**: one ⌘Z puts main and your changes back, when the question said you can.

With the first two choices, the reset can always be undone: when GitPerseus cannot keep the copy
undo needs, it does not reset, and says so.
The one exception is a repository where undo keeps no copies at all (a sparse checkout or a split
index); there no step can be undone (see [Undo](undo.md)).

See [Undo](undo.md).

## What you see before you choose

When a cherry-pick, revert or reset item has the focus in the menu, the working row says what it
would do, and the graph marks the commits it would touch, as for a merge (see
[Merging](merging.md#what-you-see-before-a-merge)).
For example:

- `Cherry-pick: a copy of abc1234 would be added on top of main.`
- `Revert: main does not contain abc1234, so there may be nothing to undo.`
- `Reset: main would move back to abc1234; 3 commits would leave it.`

Where GitPerseus cannot be sure, it says so, for example `Reset: no preview for this one.`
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
- "These commits include a merge. GitPerseus does not rebase merges interactively."
  The commits from here on include a merge commit.
- "A selection holds at most 200 commits."
  The run is too long.

GitPerseus can also refuse once you have chosen an action:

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

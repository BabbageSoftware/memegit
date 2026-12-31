# Branches

Your branches are listed in the left panel and drawn as pills in the commit graph.
This page covers what you can do with them.
For the graph itself, see [The commit graph](commit-graph.md).

## The branches in the left panel

The left panel has a filter field at the top and these sections, each with a heading you can fold:
**Local**, **Remote**, **Pull requests** (only for a repository on GitHub), **Tags**, **Stashes**
and **Worktrees**.
The number at the right of a heading counts what the section holds: branches under **Local**
(with the line for HEAD) and **Remote**, and tags, stashes, worktrees or pull requests in the
others.
Folder lines and the remotes' own lines are not counted.

Under **Local**:

- The current branch is highlighted and carries a `HEAD` chip.
- A branch that is ahead of or behind its upstream shows `↑N` and `↓N`.
  Its tip says, for example, `2 ahead of and 1 behind origin/main`.
- A branch's tip also names its upstream.
- When HEAD is not on a branch, the first line reads `detached at` and the short commit id.
- In a repository with no commit yet, the first line is the branch name with `no commits`.
- A branch checked out in another worktree carries a worktree mark.
  Its tip reads `Checked out in the worktree at` and the folder.

A click on a branch's line shows its commit in the graph.

## Folders of branches

Branches that share a prefix before a `/` are grouped into a folder, under **Local** and under
each remote.

- A folder is made only when two or more branches share the prefix.
  A branch alone under its prefix is a plain line with its full name.
- Inside a folder, a branch shows only the part after the prefix.
  Its tip starts with the full name.
- Click a folder's line, or press Enter, Space, Left or Right on it, to fold or open it.
- A folded folder that holds the current branch carries the current branch's highlight.
- A folder has no menu and cannot be dragged.
- Folds last for as long as the app runs.
  They are not saved when you quit.

While the filter field has text, every section opens, folders are not used, and each branch
shows its full name.
Press Escape in the field to empty it; the folds you had come back.
When nothing matches, the panel says `No reference matches.`

## Create a branch

1. Press **Branch** in the toolbar to branch from where HEAD is.
   Or choose `New branch from NAME…` on a branch's or a tag's menu.
   Or choose `New branch here…` on a commit's menu in the graph.
2. Type the name in **Branch name**.
3. Leave **Switch to the new branch** ticked to switch to it at once, or untick it.
4. Press **Create branch**.

The dialog's title names the starting point, for example `New branch from main`.
**Branch** is disabled with `There is no commit to branch from yet` in a repository with no
commit.
A new branch gets an upstream only when it is made from the remote branch of its own name, for
example `feature` from `origin/feature`; then it tracks it when Git's own settings say so (by
default they do).
Made from anything else, a remote branch with another name included, the new branch has no
upstream.
Its first push asks where it goes, with its own name filled in; see
[Pull, push and fetch](sync.md#choose-where-a-push-goes).

## Switch to a branch

- Double-click the branch's line in the left panel or its pill in the graph.
- Or choose `Switch to NAME` on its menu.

Double-clicking a remote branch, for example `origin/feature`, switches to the local branch of
the same name after the remote's name (`feature`).
When that local branch exists, you are switched to it as it is: it is not moved to the remote
branch's commit.
When there is no such local branch, the app creates one that tracks the remote branch.
The menu entry's tip says so: `Switches to the local branch for it, creating one that tracks it
if there is none`.

A double-click does nothing on the current branch, on a tag, on a stash, and on the remote
branch of the current branch (for example `origin/main` while you are on `main`).

A double-click on a branch that is checked out in another worktree opens that worktree in a tab
instead.
See [Worktrees](worktrees.md).

A switch that would overwrite your uncommitted changes fails and changes nothing.

## Check out a commit or a tag

`Check out NAME` on a tag's menu detaches HEAD at the tag's commit.
See [Tags](tags.md).

## Rename a branch

1. Choose `Rename NAME…` on the branch's menu.
2. Type the new name in **New name**.
3. Press **Rename**.

The current branch can be renamed even before its first commit.

## Delete a branch

1. Choose `Delete NAME` on the branch's menu.
2. When the branch is merged, it is deleted at once.

When Git refuses because the branch is not merged, the app asks first.
The question is titled `Force delete NAME?`.
It says:

- `The branch "NAME" is not fully merged. Deleting it may lose commits.`
- `Force deleting removes NAME anyway. Its commits that are on no other branch will no longer be
  on any branch.`

Press **Force delete** to go ahead, or **Cancel**.
If the branch moves or is deleted while the question is open, the question is withdrawn and
nothing happens.

You cannot delete the current branch.
The menu of the current branch has no `Delete` entry.

A branch checked out in a linked worktree is deleted together with that worktree, after a
dialog that says what goes.
A branch checked out in the main worktree cannot be deleted from another worktree's tab.
See [Worktrees](worktrees.md).

## What is asked before something is lost

The force delete question above is the app's shared confirmation.

- Its top line says `You can undo this with ⌘Z.` (Ctrl+Z on Windows and Linux), or `⚠ This cannot be undone.`, or `⚠ This
  cannot be undone:` followed by the reason.
- Focus starts on **Cancel**.
  Enter confirms only when the action's own button has focus.
- The action button does nothing for a short moment after the dialog opens, so a double click
  never confirms it.

Removing a worktree with its branch has a dialog of its own, which lists what is lost.
See [Worktrees](worktrees.md) and [Undo](undo.md).

## Set or remove an upstream

The upstream is the branch a local branch pulls from and pushes to.

1. Choose **Set upstream…** on the branch's menu.
2. In the dialog `Set the upstream of NAME`, choose the **Remote**.
   The branch's current upstream's remote is chosen, else the active remote.
3. Choose or type the **Branch**.
   The list offers the chosen remote's branches, with the local branch's own name first.
4. Press **Set upstream**.

When you type a name the remote does not have yet, a line says, for example, `origin has no
branch feature yet. The next push of feature makes it.`
A refusal stays in the dialog, under the field, for example `There is no remote named
"NAME".` or `"NAME" is not a valid branch name.`
Setting an upstream can be undone.

**Set upstream…** is disabled with `Add a remote first: the plus beside REMOTE` until the
repository has a remote.

When a branch has an upstream configured, its menu also has **Remove upstream**.
Removing it can be undone too.

## Priority branches

A priority branch is a local branch you mark as one of the most significant.
You order them, and the app shows them in that order:

- Under **Local**, they come first, before the other branches and outside every folder.
  Each one starts with its number: `1` for the most significant.
- In the graph, each one keeps a lane of its own, the first one the leftmost.
  Its line (the commits reached from its tip by first parents) runs in that lane, in the colour
  of its place.
  A commit on several priority lines is drawn on the most significant one.
  Every other commit and line stays to the right of those lanes.
- When a priority branch has no commits of its own and its upstream is ahead, its line starts
  from the upstream's tip, when reading at most 1,000 commits shows this; past that, it starts
  from the branch's own tip.

### Patterns

An entry on the list can also be a pattern: a branch name with `*` or `?` in it, like `release/*`.
No branch name can hold either character, so a pattern never mixes with a name.

- `*` matches any characters, including `/`, or none.
- `?` matches exactly one character.
- Nothing else is special, and a pattern must match the whole branch name, capitals and all.

A pattern stands for every local branch it matches, in the order the **Local** list sorts them, each
with a number and a lane of its own.
The app goes through the list from the top:

- A name stands for its branch, when it exists.
- A pattern stands for the branches it matches, but not a branch named on the list (that one keeps
  its own place, above or below) and not a branch an earlier pattern took.
- A pattern that matches no branch takes no place and no number.
- After 16 branches, the rest take no place.

For example, with the list `main`, `release/*` and the branches `main`, `release/1.0`, `release/1.1`
and `feature/x`, the priority branches are `main`, `release/1.0` and `release/1.1`, in that order.
Put `release/1.1` on the list before `release/*`, and it comes second, before `release/1.0`.

A pattern holds at most 255 bytes and at most 8 wildcards, and with each `*` and `?` replaced by a
letter it must be a valid branch name.

The list:

- holds at most 16 entries, names and patterns, and stands for at most 16 branches;
- belongs to the repository: every worktree of the repository shares one list, and a change
  shows in every open tab of it;
- is kept in the app's settings, not in the repository;
- keeps a name whose branch no longer exists; that name takes no place and no number;
- follows a rename: a renamed branch keeps its place under its new name; a pattern never changes.

A change to the list is not a step: ⌘Z does not undo it.
Change the list again to put it back.

Setting up git flow adds its production and development branches at the end of the list, unless
they are on it already (by name, or matched by a pattern on it) or the earlier git flow settings
named them, and only while the list has
room for them.
See [Git flow](git-flow.md).

### Make or unmake a priority branch

- Choose `Make NAME a priority branch` on a local branch's menu.
  It is added at the end of the list.
  When the list is full, the entry is disabled with `The priority list is full (16 branches).`
  When the list already stands for 16 branches (its patterns took every place), the entry is
  disabled with `16 branches are priority branches already. Remove a name or a pattern under
  Priority branches… first.`: the branch would get no place.
- Choose `Remove NAME from the priority branches` to take it off.
  When a pattern on the list also matches it, it stays a priority branch, now through the
  pattern, and its menu then says so.
- A branch on the list only through a pattern says `NAME is a priority branch by the pattern
  PATTERN` instead, disabled: it cannot be taken off alone.
  Change or remove the pattern in the dialog.

### Order them

1. Choose **Priority branches…** on any local branch's menu.
2. The dialog **Priority branches** says `The first is the most significant: on top in the list,
   leftmost in the graph.`
3. Each row shows an entry of the list, and three buttons: `Move NAME up`, `Move NAME down` and
   `Remove NAME from the priority branches`.
   A name shows its branch's number; a name with no branch says `no such branch`, and a name
   whose branch exists but gets no place (the entries above it already stand for 16 branches)
   says `past the 16th place`.
   A pattern shows how many branches it stands for (`2 branches`; point at it, or move to its
   buttons, to hear or see their names).
   When some of the branches it could take get no place, it says `2 of 5 branches`.
   It says `0 branches` when every branch it matches is named on the list or taken by an entry
   above it, and `no branch matches` when it matches none.
4. To add a branch, choose it under **Add a branch:** (`choose a local branch`).
   It goes at the end.
   The picker offers the local branches that are not on the list and not placed by a pattern.
5. To add a pattern, type it under **Add a pattern:** (`* matches any characters, ? matches one.
   Example: release/*`) and press **Add** or Return.
   It goes at the end.
   A pattern the app refuses, or one already on the list, stays in the field with the reason below
   it.
   The picker and the field are disabled when the list is full, and when it already stands for
   16 branches (what they add would get no place).
6. Press **Done** or Escape.

Each press is saved at once, and the left panel and the graph follow.
There is no Cancel.
These entries change no repository, so they stay enabled while another change runs.

## The menus

Open a branch's menu with a right click on its line or its pill, or with the context-menu key
or Shift+F10 on its line.
Every menu entry that changes the repository is disabled while another change runs; its tip
then reads `Wait for “…” to finish`.

### The current branch

- `Pull NAME`, `Push NAME` (see [Pull, push and fetch](sync.md))
- **Set upstream…**, and **Remove upstream** when one is set
- `Create pull request…` and `Open on GitHub`, when the branch is on GitHub
  (see [Pull requests](pull-requests.md) and [GitHub](github.md))
- `New branch from NAME…`
- `Rename NAME…`
- `Finish feature NAME…` (or release, hotfix) on a git flow branch (see [Git flow](git-flow.md))
- `Make NAME a priority branch` or `Remove NAME from the priority branches`
- **Priority branches…**

### Another local branch

- `Switch to NAME`
- `Merge NAME into CURRENT`, `Rebase CURRENT onto NAME`, `Rebase interactively onto NAME…`
  (see [Merging](merging.md) and [Rebase](rebase.md))
- `Reset CURRENT to NAME…`, which asks what happens to your work first (see
  [Reset your branch to a commit](history-actions.md#reset-your-branch-to-a-commit))
- `Pull NAME`, `Push NAME`
- **Set upstream…**, **Remove upstream**
- `Create pull request from CURRENT into NAME…` and `Open on GitHub`, where they apply
- `New branch from NAME…`
- `Open NAME in a new worktree…` (see [Worktrees](worktrees.md))
- `Rename NAME…`
- `Delete NAME`
- the git flow and priority entries, as above

For a branch checked out in another worktree, `Switch to NAME` and `Pull NAME` are disabled
with `Checked out in the worktree at` and the folder.
In their place the menu offers **Open its worktree**.

### A remote branch

- `Switch to NAME`
- `Merge NAME into CURRENT`, `Rebase CURRENT onto NAME`, `Rebase interactively onto NAME…`
- `Reset CURRENT to NAME…`, for example to put your branch back where the remote's is
- `New branch from NAME…`
- `Create pull request from CURRENT into NAME…` and `Open on GitHub`, where they apply
- `Delete REMOTE/NAME…`, which deletes the branch on the server (see [Remotes](remotes.md))

In a repository with no commit yet, the merge and rebase entries are not offered.

In the menus of another local branch, a remote branch and a tag, `Reset CURRENT to NAME…` is not
offered with HEAD not on a branch, and is disabled with `CURRENT is already at NAME` when both are
at the same commit.

The palette offers the same actions: `Switch to…`, `Merge into CURRENT…`, `Rebase CURRENT
onto…`, `Reset CURRENT to…`, `New branch from…`, `Rename a branch…`, `Delete a branch…`, `Pull a branch…` and
`Push a branch…`.
See [The command palette](command-palette.md).

## Drag a branch

You can drag a local branch, a remote branch or a tag from the left panel or the graph.
Drop it on the working row or on another local branch to merge or rebase.
Drop a local branch on a remote branch to push it there.
See [Merging](merging.md) and [Pull, push and fetch](sync.md).

## If something goes wrong

- `"NAME" is not a valid branch name.`
  Git does not accept the name.
  Change it; the dialog stays open.
- `Each part of a branch name is at most 250 bytes long.`
  A part of a new branch's name, between two `/`, is longer than that (letters outside ASCII take
  more than one byte).
  Shorten it; the dialog stays open.
  Only a name for a new local branch is checked: switching to a remote branch whose local branch
  already exists, setting an upstream and pushing take longer names.
- `"NAME" is the branch checked out. Switch to another branch before deleting it.`
  Switch to another branch first.
- `NAME is checked out in the worktree at FOLDER.`
  Open that worktree, or remove it with its branch.
- `NAME is checked out in the main worktree at FOLDER. Switch that worktree to another branch
  first.`
  Open the main worktree and switch it to another branch.
- `NAME is checked out in the worktree at FOLDER. Remove that worktree with its branch instead.`
  Use `Delete NAME` on the branch's menu, which removes the worktree with it.
- `There is no branch named "NAME".` or `There is no remote branch named "NAME".`
  The branch was renamed or deleted meanwhile.
  The list updates; try again.
- `The remote branch "NAME" could not be read, so nothing was done. Try again.`
  Try the switch again.
- `There is no remote named "NAME".`
  The remote was removed or renamed; choose another in **Set upstream…**.
- `That is not a branch name.`
  The priority list takes only branch names, and the list was not changed.
  Choose a branch from the menu or the dialog's picker.
- `"NAME" only names the remote's default branch. Switch to that branch instead.`
  You tried to switch to a remote's `HEAD`.
  Switch to the branch it points at.
- `NAME has no upstream to remove.`
  The upstream was already removed.
- `Wait for “WRITE” to finish.`
  Another change is running in this repository.
  Wait for it to finish.

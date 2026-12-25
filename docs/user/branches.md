# Branches

Your branches are listed in the left panel and drawn as pills in the commit graph.
This page covers what you can do with them.
For the graph itself, see [The commit graph](commit-graph.md).

## The branches in the left panel

The left panel has a filter field at the top and these sections, each with a heading you can fold:
**Local**, **Remote**, **Pull requests** (only for a repository on GitHub), **Tags**, **Stashes**
and **Worktrees**.
The number at the right of a heading counts its lines.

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
A new branch made from a remote branch tracks it when Git's own settings say so; by default
they do.

## Switch to a branch

- Double-click the branch's line in the left panel or its pill in the graph.
- Or choose `Switch to NAME` on its menu.

Double-clicking a remote branch, for example `origin/feature`, switches to the local branch of
the same name after the remote's name (`feature`).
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

## Delete a branch

1. Choose `Delete NAME` on the branch's menu.
2. When the branch is merged, it is deleted at once.

When Git refuses because the branch is not merged, the app asks first.
The question is titled `Force delete NAME?`.
It says: `Force deleting removes NAME anyway. Its commits that are on no other branch will no
longer be on any branch.`
Press **Force delete** to go ahead, or **Cancel**.

You cannot delete the current branch.
The menu of the current branch has no `Delete` entry.

A branch checked out in a linked worktree is deleted together with that worktree, after a
dialog that says what goes.
A branch checked out in the main worktree cannot be deleted from another worktree's tab.
See [Worktrees](worktrees.md).

## What is asked before something is lost

Force deleting a branch asks first, as above.
Removing a worktree with its branch asks first and lists what is lost; see
[Worktrees](worktrees.md).
Every such confirmation works the same way.
Its top line says either `You can undo this with ⌘Z.` or `⚠ This cannot be undone.`
Focus starts on **Cancel**, and Enter confirms only when the action's own button has focus.
The action button does nothing for a short moment after the dialog opens, so a double click
never confirms it.
If what the confirmation is about goes away while it is open, the confirmation is withdrawn
and nothing happens.
See [Undo](undo.md).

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
A refusal stays in the dialog, under the field.
Setting an upstream can be undone.

**Set upstream…** is disabled until the repository has a remote.

When a branch has an upstream configured, its menu also has **Remove upstream**.
Removing it can be undone too.

## Priority branches

Priority branches come first in the left panel and take the leftmost lanes in the graph.

- Each one shows its number under **Local**, in the order you set.
- They stand outside every folder.
- The list holds at most 16 branches.
- The list belongs to the repository, and every worktree of the repository shares it.
- A name whose branch no longer exists stays on the list and takes no place.

To add or remove one, choose `Make NAME a priority branch` or `Remove NAME from the priority
branches` on a local branch's menu.
When the list is full, the entry is disabled with `The priority list is full (16 branches).`

To order them, choose **Priority branches…** on a local branch's menu.
The dialog **Priority branches** says `The first is the most significant: on top in the list,
leftmost in the graph.`
Each row has buttons to move the branch up, move it down, and remove it.
A branch that no longer exists says `no such branch`.
Choose a branch under **Add a branch:** to add it at the end.
Every change is saved at once; press **Done** to close.
Priority branches are a setting of the app, not a change to the repository, so they are never
disabled while another action runs.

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
- `New branch from NAME…`
- `Create pull request from CURRENT into NAME…` and `Open on GitHub`, where they apply
- `Delete REMOTE/NAME…`, which deletes the branch on the server (see [Remotes](remotes.md))

In a repository with no commit yet, the merge and rebase entries are not offered.

The palette offers the same actions: `Switch to…`, `Merge into CURRENT…`, `Rebase CURRENT
onto…`, `New branch from…`, `Rename a branch…`, `Delete a branch…`, `Pull a branch…` and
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
- `"NAME" is the branch checked out. Switch to another branch before deleting it.`
  Switch to another branch first.
- `NAME is checked out in the worktree at FOLDER.`
  Open that worktree, or remove it with its branch.
- `NAME is checked out in the main worktree at FOLDER. Switch that worktree to another branch
  first.`
  Open the main worktree and switch it to another branch.
- `NAME is checked out in the worktree at FOLDER. Remove that worktree with its branch instead.`
  Use `Delete NAME` on the branch's menu, which removes the worktree with it.
- `There is no branch named "NAME".`
  The branch was renamed or deleted meanwhile.
  The list updates; try again.
- `"NAME" only names the remote's default branch. Switch to that branch instead.`
  You tried to switch to a remote's `HEAD`.
  Switch to the branch it points at.
- `NAME has no upstream to remove.`
  The upstream was already removed.
- `WRITE is still running. Try again when it has finished.`
  Another change is running in this repository.
  Wait for it to finish.

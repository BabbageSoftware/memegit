# Worktrees

A worktree is another folder checked out from the same repository, on its own branch.
GitPerseus lists a repository's worktrees, adds new ones, opens each in its own tab, and removes
them.

## The worktree list

The left panel's **Worktrees** section lists every worktree of the repository.

- The main worktree comes first, with a home icon.
- The others follow, by folder name.
- Each line shows the folder's name and its branch, or the short commit id when it is on no
  branch.
- `locked` marks a worktree that Git has locked.
- `missing` marks a worktree whose folder is gone.
- The line's tip gives the full folder path.
  The main worktree's tip adds `The main worktree cannot be removed.`

Under **Local**, a branch checked out in another worktree carries a worktree mark.
Its tip reads `Checked out in the worktree at` and the folder.

## Add a worktree

1. Press the plus beside **Worktrees** (tip `New worktree…`), or choose `New worktree…` in the
   palette.
   Or choose `Open NAME in a new worktree…` on a local branch's menu, which chooses that branch.
2. Under **Branch**, choose **An existing branch** or **A new branch**.
   - **An existing branch** offers the local branches not checked out in any worktree.
     It is disabled when every branch is checked out somewhere.
   - **A new branch** asks for a **Branch name** and where it **Starts from**.
     The first entry is the current branch, marked `(current)`, or, when HEAD is on no branch,
     `HEAD (` and the short id `)`.
     The local branches, the remote branches and the tags follow.
3. Check the **Folder**.
   It is suggested beside the repository's folder: the repository folder's name, a `-`, and the
   branch's name with each `/` turned into `-`.
   Type another, or press **Choose…** to pick one.
4. Press **Add worktree**.

The new worktree opens in a tab of its own.
Adding a worktree can be undone: the undo removes it, and the branch when the step made it, as
long as nothing was changed in it.
See [Undo](undo.md).

## Open a worktree

- Double-click its line under **Worktrees**.
- Or choose **Open in a tab** on its menu.
- Or double-click a branch that is checked out in it, or choose **Open its worktree** on that
  branch's menu.

When the worktree is already open in a tab, that tab is shown.
On the main worktree, in its own tab, **Open in a tab** is disabled with `This tab shows this
worktree.`
In a linked worktree's own tab, its menu has only **Remove worktree…**, disabled.
**Open in a tab** is disabled with `The folder FOLDER is gone` when the folder is missing.

## Remove a worktree

1. Choose **Remove worktree…** on the worktree's menu.
2. The dialog `Remove the worktree NAME?` says `The folder FOLDER is deleted, with everything in
   it.`
   When the folder is already gone, it says `The folder FOLDER is gone already; nothing is
   deleted from disk.`
3. Leave **Delete the branch too** ticked to delete its branch as well, or untick it.
   The dialog then says `The branch NAME is deleted.` or `The branch NAME is kept.`
4. The dialog says `Looking at the worktree…` while it checks what would be lost, then lists
   it.
5. Press the button, which names exactly what happens:
   **Remove worktree**, **Remove worktree and branch**, or `Remove and discard 3 files`.

What the list can say:

- `3 files in it have changes that are not committed. They are lost.`
- `2 commits on NAME are on no other branch. They will no longer be on any branch.`
  Past 10,000 it says `More than 10000 commits on NAME …`.
- for a worktree on no branch: `2 commits in it are on no branch. They will no longer be
  reachable.`
- `2 submodules checked out in it are deleted with it.`

Each line has a form for one, for example `1 file in it has changes that are not committed. It
is lost.`

When nothing would be lost, the dialog shows no list.
The tab of a removed worktree closes.

**Remove worktree…** is disabled:

- in the worktree's own tab: `This tab shows this worktree. Remove it from another tab.`
- on a locked worktree: `NAME is locked. Unlock it with git worktree unlock, then remove it.`

A removal can be undone: the undo adds the worktree again at the same folder and brings back
the branch when the step deleted it.
The files that were not committed there do not come back.

## Removing a worktree and its branch

A branch checked out in a linked worktree cannot be deleted on its own.
`Delete NAME` on such a branch's menu opens the same dialog from the branch's side:

- it asks `Delete the branch NAME?`;
- it says `NAME is checked out in the worktree at FOLDER. That worktree is removed too.`;
- the button reads **Delete branch and worktree**, or `Delete and discard 3 files`.

## The main worktree

- The main worktree is never removed.
  Its menu has only **Open in a tab**.
- Its branch cannot be deleted from another worktree's tab: `Delete NAME` is disabled with `NAME
  is checked out in the main worktree at FOLDER. Switch that worktree to another branch first.`
- A new worktree's folder may not be inside the repository.

## If something goes wrong

- `Choose a folder outside the repository.`
  Pick a folder outside the repository's own folder.
- `"FOLDER" is not a full path.`
  Type the whole path, starting with `/`.
- `FOLDER exists and is not empty.`
  Choose another folder, or empty that one.
- `A branch named NAME exists.`
  Choose another name, or use **An existing branch**.
- `The worktree changed since you confirmed. Open the dialog again.`
  Something changed in the worktree while the dialog was open.
- `That worktree is no longer listed.`
  It was removed meanwhile.
- `NAME is no longer checked out in that worktree.`
  The worktree switched branch; press **Close** and look again.
- `There is no branch named "NAME".`
  The branch you chose for the new worktree was deleted or renamed meanwhile.
- `NAME is checked out in the worktree at FOLDER.`
  That branch is already in another worktree; choose another branch.
- `Could not open the worktree at FOLDER.`
  The removal dialog could not look inside it; check that the folder can be read.

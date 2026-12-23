# Worktrees

The owner, 2026-12-23: "add worktrees (show worktree in sidemenu as well)", "removing worktree, removes branch", "removing branches, remove worktree", "show worktrees in git tree".

This replaces the non-goal "worktree management" of the first design (`2026-12-21-memegit-design.md`).

## Today

A linked worktree can be opened as a tab, and that is all the app knows about worktrees. Nothing lists them. A branch checked out in another worktree looks like any other branch; switching to it or deleting it fails with Git's own words.

## What the person gets

### The left panel: a `Worktrees` section

A fifth section, after Stashes, with one line per worktree of the repository: the main one first, then the linked ones by folder name.

```
WORKTREES                         +
  memegit            main        main worktree  here
  memegit-login      feature/login
  memegit-hotfix     3f9c2ab     locked
  memegit-old        old-idea    missing
```

- A line shows the folder's name, then the branch checked out there (the short commit id when it has none).
- Chips: `main worktree` on the main one; `here` on the worktree this tab shows; `locked`; `missing` when its folder is gone. The line's tip is the full path; the main worktree's adds `The main worktree cannot be removed.`
- The filter keeps a line by folder name or by branch name. The heading counts the lines.
- Double-click: opens that worktree in a tab (goes to the tab when it is already open). A single click does nothing. A worktree line is neither dragged nor a drop target.
- Menu (the `⋯` button, right-click, the context-menu key): `Open in a tab`, `Remove worktree…`. On the `here` line of a linked worktree: only a disabled `Remove worktree…` with the reason `This tab shows this worktree. Remove it from another tab.` The main worktree has no `Remove worktree…` in any tab: it cannot be removed; in its own tab its menu is a disabled `Open in a tab` (`This tab shows this worktree.`).
- The heading's `+` opens `New worktree…`.

### New worktree

A dialog, reached from the section's `+`, from a local branch's menu (`Open NAME in a new worktree…`, not on a branch that is already checked out somewhere) and from the palette (`New worktree…`, id `worktree.add`).

- Branch: an existing local branch that is checked out nowhere, or a new branch (its name, and the commit or branch it starts from; default: the current branch's commit).
- Folder: filled in as a sibling of the repository's folder, `<repository folder>-<branch, with / written as ->`, and changeable by typing or with `Choose…` (a folder picker).
- Refused before Git runs, with the reason under the field: a folder that exists and is not empty; a folder inside this repository's working folder (`Choose a folder outside the repository.`); a branch that is checked out in a worktree; a new branch name the app's branch-name check refuses.
- It runs `git worktree add` (with `-b` for a new branch), then opens the new worktree in a tab.
- It is a step, `Add worktree FOLDER`. Undo removes the worktree, and the branch when the step created it: only when the worktree is still clean and still at the commit the step left it at.

### Removing a worktree removes its branch

`Remove worktree…` always asks first. The dialog says what goes and what would be lost, from a look at that worktree made when the dialog opens:

```
Remove the worktree memegit-login?

The folder /Users/x/dev/memegit-login is deleted, with everything in it.
The branch feature/login is deleted.            [x] Delete the branch too

3 files in it have changes that are not committed. They are lost.
2 commits on feature/login are on no other branch. They will no longer be on any branch.

                         [Cancel]  [Remove worktree and branch]
```

- The two loss lines appear only when they apply. With uncommitted or untracked files the removal is forced; the button then reads `Remove and discard 3 files`.
- With one: `1 file in it has changes that are not committed. It is lost.`, `1 commit on feature/login is on no other branch. It will no longer be on any branch.`, and the button `Remove and discard 1 file` (`Delete and discard 1 file` from the branch's side).
- A worktree with no branch (HEAD detached) names the commits its HEAD reaches and no branch, remote-tracking branch or tag reaches: `N commits in it are on no branch. They will no longer be reachable.` (`1 commit in it is on no branch. It will no longer be reachable.`), whatever the tick box.
- Submodules checked out in it are named, and the removal is then forced: `N submodules checked out in it are deleted with it.` (`1 submodule checked out in it is deleted with it.`).
- `Delete the branch too` is ticked by default (the owner's rule); unticked, only the worktree goes and the button reads `Remove worktree`. A worktree with no branch has no such line.
- A locked worktree is refused: `FOLDER is locked. Unlock it with git worktree unlock, then remove it.`
- A `missing` worktree is removed the same way; nothing is deleted from disk.
- When a tab shows the removed worktree, that tab is closed.
- It is a step, `Remove worktree FOLDER`. Undo puts the branch back at its commit with its settings and adds the worktree again at the same folder; the plan says `Files that were not committed in it do not come back.` when there were any.

### Removing a branch removes its worktree

- `Delete NAME` on a branch that is checked out in a linked worktree opens the same dialog, worded from the branch's side: `Delete the branch NAME?`, `NAME is checked out in the worktree at PATH. That worktree is removed too.`, the same loss lines, button `Delete branch and worktree` (`Delete and discard N files`). There is no tick box: the branch is what the person asked to delete. If the look finds another branch or none in that worktree, the heading is `NAME is no longer checked out in that worktree.`, with no question, and the only button is `Close`: the dialog deletes NAME or nothing.
- It is the same operation and the same step as above.
- A branch checked out in the main worktree (seen from a linked worktree's tab) is refused: `NAME is checked out in the main worktree at PATH. Switch that worktree to another branch first.`
- A branch checked out nowhere is deleted as today.

### A branch that lives in another worktree

Known before Git runs, never by reading Git's error text:

- Its line in Local shows a small worktree mark; the tip adds `Checked out in the worktree at PATH`.
- `Switch to NAME` is disabled with that reason, and the menu gains `Open its worktree`. Double-click opens its worktree's tab in place of a checkout.
- `Pull NAME` (when that entry exists) is disabled with the same reason.
- Rename stays allowed.

### The graph

- Every worktree other than the one this tab shows has a label on the commit its HEAD is at: a pill of a kind of its own, with a worktree mark and the folder's name. It is placed, hit-tested, shown in the hover card (`Worktree at PATH`, `Main worktree at PATH` for the main one, and its branch) and counted in `+N` like any other label, after the branch labels.
- Right-click on it opens the worktree line's menu; double-click opens its tab.
- A worktree with no branch still shows its commits: its HEAD is one of the graph's tips.
- No working-changes row per worktree, and no count of changes on the pill: that would cost a full status read per worktree on every change.

## Rules

- Reading: the worktree list comes with the references read, in-process, with no Git process started: a folder listing and a few small files per worktree. The references read's speed promise holds.
- The window learns of worktrees added, removed or moved from outside the app: the file watcher reports changes under the repository's `worktrees` folder as a references change. A worktree inside another's working folder (possible when made outside the app) must not flood that tab with status reads.
- A worktree's path from the interface is untrusted: an operation acts on it only when it is byte for byte the path of a linked worktree the core has just listed; never the main worktree; passed to Git after `--`. A new worktree's folder is an absolute path, checked by the core, passed after `--`. Branch names go through the checks the app already has.
- One operation removes a worktree and its branch, in one write turn, worktree first; if the worktree's removal fails the branch is not touched.
- The look into the other worktree for the dialog (changed files, commits on no other branch) is made on demand, when the dialog opens, not kept current.
- Other worktrees' tabs have their own undo timelines; a step in one tab that another tab's undo depends on is caught by the existing "it moved" checks.

## Decided without the owner

- The tick box `Delete the branch too` on removing a worktree. Cost: one more control in a dialog the owner's rule did not ask for.
- A dirty worktree can be removed after the dialog has named the count. Cost: those files are gone for good; Undo does not bring them back.
- A new worktree's folder may not be inside the repository's working folder. Cost: the `.worktrees/` habit is not available from the app.
- A pill per other worktree in the graph, not a mark on the branch pill. Cost: a commit with a branch that is checked out elsewhere shows two labels.
- No lock, unlock, move or repair. Cost: a locked worktree needs the command line.

## Anti-goals

A removal that deletes files or commits the dialog did not name. A branch deleted when its worktree's removal failed. A refusal that is Git's raw text for a case the app could have known.

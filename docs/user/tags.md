# Tags

Tags are listed under **Tags** in the left panel, by name.
They also appear as pills in the commit graph.
A click on a tag's line shows its commit in the graph.

## What you can do with a tag

Open a tag's menu with a right click on its line or its pill, or with the context-menu key or
Shift+F10 on its line.
It offers:

- `Merge NAME into CURRENT` (see [Merging](merging.md))
- `Rebase CURRENT onto NAME` and `Rebase interactively onto NAME…` (see [Rebase](rebase.md))
- `Reset CURRENT to NAME…` (see
  [Reset your branch to a commit](history-actions.md#reset-your-branch-to-a-commit))
- `New branch from NAME…` (see [Branches](branches.md))
- `Check out NAME`
- `Push tag NAME`

In a repository with no commit yet, the merge and rebase entries are not offered.
A tag that points at something other than a commit has no menu.

You can also drag a tag onto the working row or onto a local branch to merge or rebase.
See [Merging](merging.md).

## Check out a tag

Choose `Check out NAME`.
Its tip says `Detaches HEAD at the tag's commit`.
HEAD is then on no branch: the first line under **Local** reads `detached at` and the short id.
Create a branch there if you want to keep new commits on it.

A checkout that would overwrite your uncommitted changes fails and changes nothing.

## Push a tag

Choose `Push tag NAME`.

- The tag goes to the active remote (see [Remotes](remotes.md)).
- It is never forced.
- A push cannot be undone, and once it succeeds, the steps before it can no longer be undone
  either.
  See [Undo](undo.md).
- The entry is disabled with `Add a remote first: the plus beside REMOTE` while the repository
  has no remote.

The progress and **Cancel** appear at the left end of the status bar, as for every push.

## Tags the app makes

The app makes a tag when you finish a git flow release or hotfix.
See [Git flow](git-flow.md).
There is no other way to create a tag in the app, and no way to delete one.
Use the [terminal panel](terminal.md) for that.

## From the palette

The palette offers `Check out a tag…` and `Push a tag…`.
See [The command palette](command-palette.md).

## If something goes wrong

- `The remote refused tag NAME: already exists`
  The remote has a tag of that name already.
  The app never forces a tag; replace it on the server yourself if you mean to.
- `There is no tag named “NAME”.`
  The tag was deleted meanwhile.
- `There is no remote to push to. Add a remote first.`
  Add a remote; see [Remotes](remotes.md).

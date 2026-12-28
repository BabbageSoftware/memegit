# Conflicts

A merge, rebase, cherry-pick, revert or pull can stop when Git cannot join two changes to the
same lines.
Applying a stash can leave conflicts too.
This page explains how to resolve them in the app.

When an operation you start in GitPerseus stops with conflicts, GitPerseus can resolve some files for
you, and nothing is accepted until you press **Accept**.
This is described on [Automatic conflict resolution](auto-resolve.md).

## The banner

While an operation is stopped, a banner appears under the toolbar.
It names the operation and what is left, for example: `The merge stopped. 2 conflicted files
left: resolve each one in the working changes, then continue.`
When there are conflicted files, it names the two sides:
`Sides: “Current branch” and “Incoming change”.`

The sides are named this way:

| Operation | One side | The other side |
| --- | --- | --- |
| Merge, cherry-pick, revert, stash | `Current branch` | `Incoming change` |
| Rebase | `Branch being rebased onto` | `Your commit` |

The banner offers **Continue**, **Skip** (for a rebase, cherry-pick and revert) and **Abort**.
While an operation is stopped with conflicted files, a line under it can show what automatic
resolution did, with **Accept all** or **Resolve automatically**
([Automatic conflict resolution](auto-resolve.md)).
A file it leaves stays conflicted for you, with the reason; one of them is
`The file nests too deeply to merge here.`, for a file whose brackets or syntax nest too deep to
merge safely (for example a very long `a + b + …` chain). The other files are still resolved.

Conflicts left by applying a stash show `Applying a stash left conflicts.` with no buttons, and,
for example, `Resolve each of the 2 conflicted files in the working changes; the stash was
kept.`

The banner also appears when an operation stopped with nothing conflicted, for example because
the commit became empty or a hook failed.
It then says: `Nothing is conflicted. Git may have stopped because the commit became empty or a
hook failed: Continue to commit what is staged, Skip to leave out the commit it stopped at, or
Abort to end the rebase.` (with the operation's name).

In a rebase GitPerseus started, when a commit was made at the stop, it says instead: `Nothing is
conflicted. A commit was made at this stop. Skip leaves out the commit the rebase stopped at, not
yours. Continue to go on, or Abort to end the rebase.`

## The conflicted files

The working changes list the files under **Conflicted**, with the line `Choose a file to resolve
it. Resolve them all before committing.`
Click a file to open it in the conflict editor, in place of the diff.
A file whose editor you left with unsaved edits says `unsaved edits` in the list.
A file resolved automatically and not yet accepted says `resolved automatically, not accepted`
or `resolved automatically, check it`; it stays conflicted until you accept it.
See [Working changes](working-changes.md).

## The conflict editor

The editor shows the file's text with its conflict blocks marked.
Its bar shows the file's name and:

- the count, for example `2 of 3 conflicts left`, or `No conflicts left`;
- **Previous conflict** and **Next conflict** (Shift+F7 and F7);
- the view switch, **Text** or **Side by side**;
- `Open in TOOL` when your Git settings name a merge tool;
- `Take CURRENT SIDE` and `Take OTHER SIDE`, which take one side for the whole file;
- **Save**, **Save and mark resolved**, and **Close editor**.

### Resolve block by block

Above each conflict block is a line of actions:

- `Take current branch` (or the other side's name, in lower case)
- `Take incoming change`
- `Take both`
- `Take both, incoming first`

Each action is one edit: ⌘Z (Ctrl+Z on Windows and Linux) in the editor undoes exactly it.
You can also type in the text directly.

Marker lines that do not read as one clear block get no actions.
The bar then says `Some conflict markers cannot be read as blocks. Resolve them by hand.`

### Text and Side by side

**Text** shows the file with its blocks.
**Side by side** adds two read-only panes above the text, with the file as each side has it,
and the text below under **Result**.
Switching views loses nothing, not even the editor's undo.
Your choice of view is kept until you quit.
When neither side can be shown as text, **Side by side** is disabled and says why.

### Take a whole side

`Take Current branch` (or the other side's name) replaces the file with that side's version,
whole, and marks it resolved.
If that side deleted the file, the file is deleted.
When you have unsaved edits, the app asks first: `Replace NAME with “SIDE”?`.
When the file changed on disk since the editor read it, it asks `NAME changed on disk. Replace it
with “SIDE”?`.

### Save and mark resolved

- **Save** writes the file and leaves it conflicted.
- **Save and mark resolved** writes the file and marks it resolved.
- When the file still holds conflict markers, the app asks first: `Mark NAME resolved with
  conflict markers in it?`, with **Mark resolved anyway**.
- For a file the editor cannot show (binary, too large, not UTF-8, or absent), **Mark resolved
  as it is** marks it resolved as the working tree has it.

If the file changed on disk since you opened it, **Save** asks before replacing it.

### Unsaved edits

- **Close editor** asks before dropping unsaved edits: `Discard your unsaved edits to NAME?`,
  with **Discard edits**.
- Choosing another file, a commit or another tab keeps your edits as a draft.
  They come back when you open the file again: `Your unsaved edits are restored.`
- Skip and Abort name the files whose unsaved edits they would drop.

## Use an external merge tool

When your Git settings name a merge tool, the editor's bar has `Open in TOOL`.
Its tip says `Runs git mergetool on FILE only.` and which side is LOCAL and which is REMOTE.

1. Press `Open in TOOL`.
   With unsaved edits, the app asks first, since the tool does not see them.
2. The bar shows `Waiting for TOOL…` with **Stop**.
   Every other change waits until the tool closes.
3. Close the tool when you are done.

Then:

- resolved: a notice says `TOOL closed. Git marked FILE resolved.` and the editor closes;
- not resolved: `TOOL closed without resolving FILE; it still has conflicts.`
- stopped: `TOOL was stopped. FILE is as TOOL left it, still conflicted.`

When no merge tool is set in Git, there is no button.

## Continue

Press **Continue** once every file is resolved.
Before that it is disabled with, for example, `Resolve 1 conflicted file first`.
Continue runs Git's own continue and keeps the message Git prepared; no editor opens.
A merge then makes its merge commit; a rebase, cherry-pick or revert goes on with the next commit
and may stop again.

When nothing is left of a commit that others were squashed into, the app asks first: `Continue
the rebase?`, with the body `Nothing is left of this commit. Continuing drops it and the commits
squashed into it.`

## Skip

**Skip** leaves out the commit the operation stopped at, for a rebase, cherry-pick or revert.
It asks first, for example `Skip this commit of the rebase?`.
The body says: `The commit the rebase stopped at is left out, with everything done to resolve
it: its conflicted files return to how they were before it. The rebase then goes on with the
next commit.`
Press **Skip commit** to go ahead.

When a hook or signing refused the message you typed, the body says instead:
`Git made this commit with its old message, and Skip keeps it so: the message you typed is not
used, and commits squashed into it still join it. Git's skip also resets the files to this
commit: changes you have not committed to tracked files are lost. The rebase then goes on with
the next commit.`
Stash those changes before you press **Skip commit** (see [Stashes](stashes.md)), or they are
lost.

## Abort

**Abort** ends the operation.
It asks first, for example `Abort the merge?`.
The body says: `Git's abort ends the merge and returns HEAD and the branch to where they were
before it started. The files it changed return to that state: conflicts you resolved and edits
you saved are lost. Changes you had before it started, in files it did not touch, and untracked
files are kept.`
Press `Abort the merge` (or the operation's name) to go ahead.

After an abort, the banner says where HEAD is now, for example `The merge was aborted. HEAD is
on main at 1a2b3c4.`
Press **Dismiss** (×) to close that line.

The palette offers the same three actions: `Continue the merge`, `Skip this commit of the
rebase…`, `Abort the merge…` (with the operation's name).

## If something goes wrong

- `Some files have unresolved conflicts. Resolve them first.`
  No new merge, rebase or git flow finish starts while files are conflicted.
- `A merge is in progress. Continue or abort it first.`
  (Or rebase, cherry-pick, revert.)
  Use the banner first.
- `Stage your changes or discard them, then continue.`
  A rebase does not continue over changes to tracked files it was not given.
  Stage or discard them, then press **Continue**.
- `The file changed while you were saving. Nothing was written.`
  Something else changed the file.
  Look at it again, then save.
- `Your unsaved edits to FILE were dropped: it no longer has a conflict to resolve.`
  The file was resolved outside the editor.
- `The editor could not be loaded. Open the file again to retry.`
- `Neither side can be shown as text.` followed by the reason.
  Take a side, or resolve the file in the merge tool or the [terminal panel](terminal.md).

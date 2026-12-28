# Working changes

The working changes are the edits you have not committed yet.
GitPerseus lists them, lets you stage and unstage whole files or single lines, and discards what you
no longer want.

## Show your working changes

Select the working row at the top of the [commit graph](commit-graph.md).
The right side of the window then shows the working changes.
When a commit is selected, **← Working changes** also takes you back.

While the list is read the first time you see "Reading changes…".
If it cannot be read you see "Could not read the working changes."

The top line says how many files changed and on which branch, for example "3 changed files on" and
the branch name.
With nothing changed it says "No changes".

## Read the lists

The files come in up to three lists:

- **Conflicted**: files with unresolved conflicts, shown only while there are some.
- **Unstaged**: changes in the working tree that are not staged, and files Git does not track.
- **Staged**: changes that the next commit will contain.

Each heading shows the number of files.
A file that has staged and unstaged changes shows in both lists.

A letter before each file says what changed:

| Letter | Meaning |
|---|---|
| A | Added |
| M | Modified |
| D | Deleted |
| R | Renamed |
| T | Type changed, for example a file that became a symbolic link |
| ? | Untracked: Git does not track it yet |
| ! | Conflicted |

A renamed file shows its old path, an arrow, and its new path.
An "A" in the **Unstaged** list is a file added with intent to add: it is listed as added, but none
of its content is staged.

Click a file to see its diff.
See [Viewing changes](viewing-changes.md).

## Stage and unstage files

- To stage one file, choose **+** on its row.
- To unstage one file, choose **−** on its row.
- To stage every file in **Unstaged**, choose **Stage all** beside the heading.
- To unstage every file in **Staged**, choose **Unstage all** beside the heading.

The row moves as soon as the write succeeds.

An untracked folder shows as one row whose path ends in `/`.
Its diff says "<folder> is an untracked folder. Stage it to add the files inside it that Git does
not ignore."

## Stage and unstage lines

You can stage part of a file.

1. Click the file in **Unstaged**.
   Its diff opens.
2. Select the changed lines you want in the diff.
3. Choose **Stage selected lines**.

To stage a whole hunk, choose **Stage hunk** in that hunk's header.
To take lines back out of the staging area, open the file in **Staged** and use
**Unstage selected lines** or **Unstage hunk**.

Only added and removed lines are staged.
Unchanged lines in your selection are left out.

### When lines cannot be chosen

In these cases the diff offers no line staging, and says why, ending with ": use the whole file.":

- "Only part of this diff is shown, so lines cannot be chosen"
- "This file changed name or type"
- "This file has unresolved conflicts"
- "This file is staged for deletion"

While no changed line is selected, **Stage selected lines** is disabled, and its tooltip says
"Select changed lines first".

GitPerseus can also refuse once you choose the lines.
Most of these refusals end by asking you to stage (or unstage) the whole file instead:

- "<file> is a binary file; stage the whole file instead."
- "<file> is a symbolic link or submodule; stage the whole file instead."
- "<file> is managed by a filter (such as Git LFS); stage the whole file instead."
  When unstaging, it ends "unstage the whole file instead."
- "<file> is staged for deletion; unstage the whole file instead."
- "<file> changed name or type; stage the whole file instead."
- "The diff of <file> is too large to stage line by line; stage the whole file instead."
- "The selected lines of <file> could not be staged individually (its line endings or characters
  cannot be reproduced exactly); stage the whole file instead."

The others have their own endings:

- "<file> has unresolved conflicts; resolve them before staging lines."
  Resolve the conflicts first; see [Conflicts](conflicts.md).
- "The file changed. Refresh and select again."
- "There is no hunk <n> in the diff of <file>; refresh and select again."
- "Hunk <n> of <file> has no line <n>; refresh and select again."
  For these three, the diff changed under your selection: GitPerseus reads the diff again; select the
  lines anew.
- "Line <n> of hunk <n> of <file> is unchanged; only added or removed lines can be staged."
- "No lines of <file> were selected."

In these sentences the file's path is shown between straight double quotes.

### When Git's result differs

GitPerseus checks what Git staged against what you chose.
If they differ, it puts the file's staging back as it was and says "Nothing was staged: Git's
result for "<file>" differed from the expected content, so its index entry was put back. Stage
the whole file instead."

If GitPerseus cannot put the staging back either, it says "Staging went wrong: Git's result for
"<file>" differed from the expected content, and its index entry could not be restored. Check what
is staged for "<file>" before committing."
Before you commit:

1. Click the file in the **Staged** list and read its diff.
2. If it is not what you want, choose **−** to unstage the whole file.
3. Stage it again, as a whole file or line by line.

## Discard changes

Discarding throws away changes in the working tree.
GitPerseus always asks first.

1. Choose **↺** on the file's row in **Unstaged**.
   Only **Unstaged** rows have **↺**: to discard a change that is only staged, unstage it first.
2. Read the question.
3. Choose **Discard**, or **Cancel**.

What the question says depends on the file:

| The file is | Title |
|---|---|
| Untracked | "Delete <file>?" |
| An untracked folder | "Delete the folder <folder>?" |
| Added with intent to add | "Discard the contents of <file>?" |
| Deleted | "Restore <file>?" |
| Changed | "Discard changes to <file>?" |

What happens:

- An untracked file is deleted from disk.
- An untracked folder is deleted with every file inside it that Git does not ignore.
- A file added with intent to add is emptied, and stays listed as added.
- A deleted file comes back as it is staged, or as it is in the last commit.
  Nothing on disk is lost.
- A changed file with staged changes returns to its staged content.
  What is staged stays staged.
- A changed file with nothing staged returns to its content in the last commit.

While GitPerseus checks whether the discard can be undone, the button's tooltip says "Checking
whether this can be undone…".
The question says whether you can undo the discard with ⌘Z (Ctrl+Z on Windows and Linux).
See [Undo](undo.md).

If the file changes while the question is open, GitPerseus withdraws it and says "<file> changed
while you were deciding, so nothing was discarded. Look at it again."

GitPerseus refuses to discard, and changes nothing, when:

- the path is a separate Git repository;
- the path is a submodule: "GitPerseus does not change files inside a submodule. Open the
  submodule as its own repository to discard changes there. Nothing was discarded.";
- a tracked file is now a folder;
- a submodule is now a file or a symbolic link;
- the path is inside something that is no longer a folder;
- GitPerseus cannot read the path (no permission, or a disk error);
- the path is neither a tracked file nor in the working tree any more.

Every refusal says that nothing was discarded.

## Conflicted files

While a merge, rebase, cherry-pick or revert has stopped on conflicts, the **Conflicted** list says
"Choose a file to resolve it. Resolve them all before committing."
Click a file to open it in the conflict editor.
A file with edits you have not saved shows "unsaved edits".
If such a file no longer has a conflict, its edits are dropped and you see "Your unsaved edits to
<file> were dropped: it no longer has a conflict to resolve."
See [Conflicts](conflicts.md).

## One write at a time

While any write runs in the repository, the stage, unstage and discard buttons are disabled.
See [Getting started](getting-started.md#one-write-at-a-time).

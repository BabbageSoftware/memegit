# Viewing changes

A diff shows how a file changed.
You can read the diff of an uncommitted file or of a file in any commit.

## Open a diff

- For an uncommitted change, click the file in the [working changes](working-changes.md).
- For a commit, select it in the [commit graph](commit-graph.md), then click a file under
  **Changed files** on the right.
- From the [command palette](command-palette.md), choose a file under **Changed files**.

The diff opens over the History section.
The graph comes back when you close the diff.

## Close a diff

- Choose **×** ("Close diff") at the right of the diff's bar, or
- press Escape.

## Read the bar

The bar above the diff shows the file's path and what is compared:

| Where the file is | The bar says |
|---|---|
| Unstaged | "Not staged: the working tree compared with the index" |
| Staged | "Staged: the index compared with the last commit" |
| In a commit | "Compared with the first parent" |
| In the first commit | "Compared with an empty tree: this is the first commit" |

A renamed file shows its old and new paths with an arrow between them.
"CRLF" shows when the file uses Windows line endings.

**Blame** in the bar shows who last changed each line.
Right-click the path for **File history**.
See [File history and blame](file-history.md).

## Read the diff

The diff is one column, with the old and new text interleaved.

- The first gutter holds the old line numbers, the second the new ones.
- A third gutter marks added lines with "+" and removed lines with "−".
- Each group of changes (a hunk) shows up to 3 unchanged lines before and after it.
- A last line with no line break after it is marked "no newline at end of file".

In your working changes, when lines can be staged, each hunk starts with a header such as
"Hunk 2 of 5 · was lines 10–14, now lines 10–16",
and a **Stage hunk** or **Unstage hunk** button.
See [Working changes](working-changes.md#stage-and-unstage-lines).

To select the whole diff, press ⌘A (Ctrl+A on Windows and Linux) with the diff focused.

## When the diff cannot show lines

- "Binary file: no line changes to show."
  The file holds binary data.
- "This file is too large to compare (<size>)."
  One side is larger than 8 MiB, or has more than 200,000 lines.
  The size is shown in decimal megabytes, so a file just over the limit shows "(8.4 MB)".
- "No changes to the content."
  The two sides hold the same lines.
- "Only the first <n> lines of this diff are shown."
  The diff has more than 20,000 lines, counting the unchanged lines around each change.
- "The diff editor could not be loaded. Choose the file again to retry."
- "Could not read this diff."
  GitPerseus could not read the file's changes.

A file counts as binary when its first 8,000 bytes hold a zero byte.
A pipe, socket or device also counts as binary.
A line longer than 5,000 characters is cut and ends with "…".

## Commit details

Selecting a commit shows its details on the right:

- the summary and the rest of the message;
- the author, their email and the date;
- the committer, as "committed by …", when it is someone else;
- the full commit id, then "←" and the short ids of its parents;
- **Changed files**, with the number of files and a kind letter for each.

While it loads you see "Loading commit…".
While a file's diff loads you see "Loading diff…".
If it cannot be read you see "Could not read this commit."

When the active remote is on GitHub, the commit's menu has **Open on GitHub**.

## What GitPerseus never does here

Reading a diff runs no Git command (blame and a file's history do; see
[File history and blame](file-history.md)).
It starts no filter, text conversion or external diff program named in the repository's settings.

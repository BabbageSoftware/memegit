# File history and blame

A file's history lists the commits that changed one file.
Blame shows, next to each line of a file, the commit that last changed it.

## Open a file's history

- In the [working changes](working-changes.md), right-click a file and choose **File history**.
- In a commit's **Changed files**, right-click a file and choose **File history**.
  The history then starts at that commit, and the bar says "as of" and its short id.
- With a diff open, right-click the path in the diff's bar and choose **File history**.
- With a diff open, choose "File history: <path>" in the [command palette](command-palette.md).
- With blame on, click a block of lines and choose **File history**.

On the keyboard, the context menu opens with the menu key or Shift+F10.
A file that is in no commit yet (untracked or newly added) has the entry, but it cannot be chosen.
A staged rename opens the history of its old path, because the last commit has only that path.

The history opens over the History section, in place of a diff.

## Read a file's history

The bar says "History of" and the path.
On the left are the commits that changed the file, newest first.
Each row shows the commit's subject, then its short id, its author and how long ago it was made.

- The history follows the file across renames, as `git log --follow` does.
  The commit that renamed the file says "renamed from" and the old path.
- The first commit is chosen when the list opens.
  On the right is the diff of the file in the chosen commit.
- Click a row, or press the up and down arrows, to choose another commit.
- The list reads 200 commits at a time. More are read as you scroll near the end.
  You see "Reading more as you scroll…" while more are left.
- At most 50,000 commits are listed. Past that you see "Only the newest 50,000 commits are listed."
- "No commit changed this file." means the file is not in the history at that point.
- Deeper pages take longer: each page reads the history again from its start, up to the
  page's end, because Git loses renames when it skips commits.
- "This repository is a partial clone, and the history of this file may not be on this computer."
  The repository was cloned without all of its files' past versions, and GitPerseus never
  downloads them for a read. The notice's details give Git's own reason.
- "This file's history is larger than GitPerseus reads: its commits' subjects or names are too long."
  Git's answer for one page passed GitPerseus's limit (16 MiB, plus 2 KiB for each commit listed).

## Show a commit in the graph

- Double-click a row, or
- choose **Show in graph** in the bar for the chosen commit.

The history closes and the graph selects the commit, as choosing a reference does.
When the commit is older than the commits the graph has loaded, a notice says so.

## Close a file's history

- Choose **×** ("Close file history") at the right of the bar, or
- press Escape.

## Turn blame on

Choose **Blame** in the diff's bar, or "Blame: <path>" in the command palette.
Choose it again to turn blame off.
Blame stays on for the repository's diffs until you turn it off.

What is blamed:

- for a file in a commit, the file as it is in that commit;
- for an unstaged file, the file in the working tree;
- for a staged file, the file as it is in the index.

For an unstaged or staged file, "Not committed yet" marks every line that differs from the
last commit, so in a staged file it includes the lines you staged.
A file the last commit does not have (a new file, or one renamed and not committed yet) shows
every line as "Not committed yet": its history before the rename is not followed.
After you commit, amend or reset, blame is read again.

The text shows at once. The blame gutter fills in when Git has answered.

## Read blame

A gutter appears to the left of the line numbers.
Consecutive lines last changed by one commit form a block.
The first line of a block shows the commit's short id, the author's first name and last initial,
and the date.
Every other block is shaded, so blocks are easy to tell apart.

- Lines you have not committed yet say "Not committed yet".
- Hover over a block to see its full subject, the author and their email, the date and time, and
  the full commit id.
- Click a block to choose it. A bar above the text shows its short id and subject, with
  **Show commit**, **File history** and **×**.
  **Show commit** selects the commit in the graph.
  Click the block again, or choose **×**, to unchoose it.
- On the keyboard, put the cursor on a line and press ⌥B (Alt+B on Windows and Linux) to choose
  its block. Then press Shift+Tab to reach the bar's buttons.

Removed lines have no blame: a removed line ends a block.

## When blame is not shown

The **Blame** button cannot be chosen, and its tip says why, when the file is deleted, is
conflicted, or has no text in the diff.
After it is turned on, a notice may say:

- "Blame is not shown: the file is binary."
- "Blame is not shown: the file is too large." The file is larger than 8 MiB.
- "Blame is not shown: the file has too many lines." The file has more than 200,000 lines.
- "Blame is not shown: this is not a file."
- "Blame is not shown for files that pass through a filter, such as Git LFS files."
  A filter driver applies to the file. For an unstaged or staged file Git would run the
  filter's program, so GitPerseus does not blame it. A commit's version is still blamed.
- "Blame is not shown: this repository is a partial clone, and the history of this file may not be on this computer."
- "Blame is not shown: Git's answer for this file is larger than GitPerseus reads." Git's answer
  passed 64 MiB.
- "Could not read blame for this file."

## What GitPerseus runs here

A file's history runs `git log --follow`, and blame runs `git blame`, in the repository.
Both are read-only: they change nothing in the repository, run no hook and ask for no password.
They run no program named in the repository's settings: no text conversion, external diff,
filter, file system monitor, signature check or pager.
They never use the network. In a partial clone, Git would download missing versions; GitPerseus
does not let it, and says the history may not be on this computer instead.
Turning blame off, choosing another file or closing the history stops a read still running.

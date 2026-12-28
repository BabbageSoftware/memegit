# Commit graph

The History section in the middle of the window shows the repository's commits as a graph, newest
at the top.

## Read a row

Each row is one commit, 28 pixels high.
From left to right it shows:

- the branch and tag labels at that commit;
- the graph: a coloured lane per line of history, with a dot for the commit (priority branches take
  the leftmost lanes; see [Priority branches](branches.md#priority-branches));
- a bar in the lane's colour;
- the commit message's summary;
- the author;
- the date.

The column headings are BRANCH / TAG, GRAPH, COMMIT MESSAGE, AUTHOR and DATE.
When the section is narrow, the author and date are hidden.

Recent dates are relative: seconds, minutes, hours or days, such as `45s`, `12m`, `3h` or `6d`.
After 4 weeks the date shows as `YYYY-MM-DD`.

To widen the label column, drag the divider after BRANCH / TAG.
With the divider focused ("Resize branch column"), the arrow keys move it 16 pixels.
The column is between 80 and 360 pixels wide, 160 by default.

## Read the labels

- A local branch starts with a screen icon (this computer), the same icon as the **Local**
  heading in the side panel.
- The current branch shows the screen icon, "✓" and its name, filled in the accent colour.
- A local branch is filled in its lane's colour.
- A remote branch is outlined, with a server icon.
- A tag has square corners.
- A branch checked out in another worktree carries a folder mark.
- When the labels do not fit, "+N" says how many are hidden.
  A label too short for its name is cut with "…", but its icon stays whole.
- The screen icons never hide a label and never take a name below 3 characters.
  Each row is laid out twice when it does not fit: with the screen icons and without them.
  The row uses the layout whose cut name stays readable (at least 3 characters, or all of a
  shorter name), then the one that hides fewer labels, then the one that shows more of the cut
  name; a tie keeps the icons.
  Compared with the row drawn without screen icons, you never lose a label and never see fewer
  characters of a name, except that a cut name can lose characters, down to 3, to keep its icon.
  In the narrowest column a label can still show its icons and no name, when even without the
  screen icons there is no room for one character of it.

When a local branch and its remote branch point at the same commit, they share one label.
The label shows the screen icon, the name, then a server mark per remote, up to 3, then "+N".
When the name does not fit, the label shows as many server marks as leave the most of the name
visible, and counts the others in its "+N".
The mark shows the host's icon for github.com, gitlab.com and bitbucket.org, and a plain server
icon for any other host.

Hover over a label with hidden labels or server marks to see a card after a short moment.
For a shared label it lists "On this computer", then each remote, for example
"On origin (github.com)".
With a commit selected, a screen reader says the same places, for example "main, on this
computer and origin".

## The working row

Above the newest commit, the working row stands for your uncommitted work.
It shows a ring, "Working changes", and a summary such as "2 staged · 3 changed · 1 untracked".
The summary can also name an operation in progress, for example "Rebase in progress", and the
number of conflicted files.
With nothing to commit it says "No changes".

Select it to see your [working changes](working-changes.md) on the right.

The working row shows when there are changes, when an operation is in progress, or when nothing
else is selected.
When your working tree becomes clean, and after each commit, the selection moves to the commit
HEAD points at.

## Choose which commits show

The chips above the graph choose the commits shown:

- **All**: HEAD, every branch, remote branch and tag.
- **Current branch**: the commits of HEAD and of the current branch's upstream.
- **Mine**: your commits among the commits loaded (the newest 1,000 by default): those whose author
  email is the one set in Git as `user.email`, case ignored.
  Your older commits do not show.

The chip belongs to the tab: each tab starts on **All**, and the choice is not kept when memegit
quits.

The [command palette](command-palette.md) has the same choices: "Graph: show all commits",
"Graph: show current branch" and "Graph: show my commits".

**Mine** needs your email in Git.
Without one, the chip is disabled and says "Set user.email in Git to see your commits."
When none of your commits are among those loaded, the graph says "None of the newest 1,000 commits
are yours. Git knows you as <email>."
When the whole history is loaded and none of it is yours, it says "No commits here are yours. Git
knows you as <email>."

The graph loads the newest 1,000 commits by default.
The number is written the way your Mac writes numbers.
When the history is longer, the end of the list says one of:

- "Showing the newest 1,000 commits. Change the limit in Settings."
- "Showing the newest 1,000 commits of this branch. Change the limit in Settings."
- "Showing your commits among the newest 1,000. Change the limit in Settings."

To load more, change **Commits loaded per repository** in [Settings](settings.md).
After **Load the graph up to this commit** (see "Search all history" below), the line adds ", loaded
for this tab", for example "Showing the newest 5,000 commits, loaded for this tab. Change the limit
in Settings."

## Search commits

1. Type in the search field above the graph, "Search messages, authors, ids".
2. Read the count beside the field, for example "3 of 12".
3. Press Enter for the next match, and Shift+Enter for the previous one.
4. Press Escape to clear the search and go back to the graph.

The search starts shortly after you stop typing.
It matches, without regard to case:

- any part of the commit message;
- any part of the author's name or email;
- the start of a commit id, from 4 to 40 hexadecimal characters.

It searches only the commits the graph shows; to search older ones, see "Search all history" below.
The count ends with "+" while the graph is still loading, or when the search stopped at 10,000
matches.
With no match it says "No matches", or "No matches yet" while the graph is still loading.

The count says which commits it searched when that is not all of them:
"in this branch" or "in your commits" for the other chips, and "in the newest 1,000 commits" when
the history is longer than the commits loaded.
For example: "3 of 12 in the newest 1,000 commits of this branch".

### Search all history

When the history is longer than the commits loaded, a **Search all history** button follows the
count.
Click it, or press ⌥↓ (Alt+Down on Windows and Linux) in the search field.
Enter keeps its meaning there, with or without ⌘ or Ctrl: the next match the graph shows.
It searches every commit of the chip you chose (all branches, the current branch or your
commits), not only the loaded ones.
Nothing starts it but you, so typing stays instant on a large repository.

It matches the same three things, without regard to case:

- any part of the commit message, the text exactly as you typed it;
- any part of the author's name or email;
- the start of a commit id, from 4 to 64 hexadecimal characters.

"Without regard to case" means the same rule as the search of the loaded commits: each letter is
lowercased on its own, so "Ä" finds "ä", but "ß" does not find "ss".
The text can be at most 1,024 bytes long; a longer one is refused, and the line under the field
says so.

The matches are listed under the search field, newest first: each with its subject, author, date
and short id, and "Not loaded" when the graph does not show it.
The list shows 500 matches at a time.
When there are more, it ends with "Showing the newest 500 matches" and **Show more**, which adds
the next 500.
Each 500 is the history as it was when it was searched: when branches moved in between, a match can
be missing, and one already listed is not listed again.
When the graph loads again (after **Load the graph up to this commit**, or a reload), the "Not
loaded" marks are read again.

To move through the list, use the Up and Down arrows in the search field, then press Enter, or
click a match.
A match the graph shows is selected and scrolled to.
While the graph is still loading, the pick waits for it to finish.
A match older than the graph shows opens its details on the right, under the line "This commit
is older than the 1,000 commits the graph shows".
Click **Load the graph up to this commit** to load just enough commits to show it, then it is
selected.
This lasts until you close the tab, or until you change the limit in Settings; it does not change
the limit in Settings.
The graph never loads more than 100,000 commits: for a commit older than that, the line says so
and its details stay.
A commit no longer in the history the graph shows (its branch was deleted since the search) says
"This commit is no longer in the history the graph shows" instead.
When a commit on the way is missing from the repository, a notice says which, and nothing is
loaded.

Typing, Escape, choosing another chip or leaving the tab stops a search that is still running, and
a pick still waiting for the graph to finish loading.
Choosing another chip also closes an older commit's details.
**Close** above the list hides it, and stops a pick still waiting.

## Select commits

- Click a row to select it.
  Its details show on the right.
- Use the Up and Down arrows, Page Up, Page Down, Home and End to move.
- Up from the top row moves to the working row.

To select several commits in a row (a run):

- Shift-click a second row; or
- press on a row and drag over the others; or
- hold Shift and press Up or Down.

A run follows one line of history: each commit is the first parent of the one above it.
A commit off that line does not join the run.

Press Escape to go back to one commit.
A run holds at most 200 commits.
Beyond that, you see "A selection holds at most 200 commits."

With a run selected, the right side says "N commits selected" and lists each commit's short id,
summary, author and date.
It shows no diff.

## Act on commits

Open a commit's menu in one of these ways:

- right-click the row;
- press the context-menu key;
- press Shift+F10.

The menu is described in [History actions](history-actions.md).
Right-click a label to open that branch's or tag's menu instead; see [Branches](branches.md) and
[Tags](tags.md).
Double-click a branch label to switch to that branch.

## Drag and drop

You can drag a branch, a tag, a commit or a run onto a branch label or onto the working row.

1. Press on a label or a selected row and move the pointer.
   A chip follows the pointer.
2. Hold it over the target.
   Over a branch, the chip reads "<dragged> → <branch>".
   Over the working row or the current branch, the working row says what the first action would do,
   for example "Merge: a new merge commit would join feature into main, bringing in 3 commits."
   The graph marks where the branch would end up.
3. Release.
   A menu opens with what you can do with the pair.

A drop never runs anything by itself: you always choose from the menu.
Press Escape, or release anywhere else, to cancel the drag.

On the working row or the current branch, the menu holds the same actions as the dragged item's own
menu, such as merge, rebase, cherry-pick, revert or reset.

On another local branch, every action switches to that branch first, for example
"Switch to main, then cherry-pick abc1234".
Each of these says "Two steps: the switch and the action. Each can be undone on its own."
If the switch works and the second step does not, you see
"You are on <branch> now: the switch ran, “<action>” did not. Undo (⌘Z) switches back."
If the second step stopped and is still in progress, you see "You are on <branch> now: the switch
ran, “<action>” stopped and is still in progress. Abort it, then Undo (⌘Z) switches back."
On Windows and Linux these notices name Ctrl+Z.

A local branch dropped on a remote branch offers "Push <branch> to <remote>/<name>".
Its upstream stays as it is.

## When a commit is not shown

When you ask to see a commit that the current chip hides, the graph shows all commits and says
"Showing all commits to show this one."
When the commit is older than the loaded commits, you see "That commit is older than the newest
<n> commits loaded. Raise the limit in Settings to show it."

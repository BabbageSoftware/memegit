# Selection: text only where it is typed or copied; commits in the graph, a run at a time

Date: 2026-12-24. Status: for the owner's approval.

## Intent

Today a press and drag anywhere in the window highlights text, as on a web page: labels, lists,
toolbar, panels. It makes the app look like a page and it means nothing. The owner wants
selection to mean something in two places only:

1. In the graph, it selects **commits**: several at once, along one branch, with a menu for what
   is selected (squash and the like).
2. In **input fields**, it selects text, as everywhere.

## Today

- Nothing turns text selection off, except for the length of a drag of a branch or a commit,
  and a press inside the graph, which already selects no text.
- The graph holds one selected commit. Its menu: cherry-pick, revert, three resets,
  `Rebase interactively from here…`, new branch, check out. Several commits cannot be selected.
- A press on a commit's row that moves becomes a drag of that commit (or of the branch or tag
  whose label is under the press). Dropped on a local branch's label it offers cherry-pick,
  revert and reset there, with a switch first when that branch is not the current one.
- Interactive rebase (on `main` since 2026-12-24) reorders, rewords, squashes, fixes up and
  drops commits of the current branch as one step with one undo, through a dialog opened from a
  commit (`Rebase interactively from here…`) or onto a reference.
- Cherry-pick takes one commit.

## Goals

- A drag, a double click or Cmd+A outside the places listed below selects no text.
- Text can still be selected wherever it is typed, and wherever a person copies it from.
- In the graph a person can select a run of commits along one line, by Shift+click, by a drag
  and from the keyboard, and act on the run from a menu: cherry-pick, squash, drop, rebase
  interactively from its oldest, copy the ids.
- A commit or a run can still be dropped on a branch.

## Non-goals

- Reverting several commits at once (the owner: not now).
- Selecting commits that are not next to each other on one line (no Cmd+click), or commits of
  two lines at once.
- Reset, new branch or check out for a run (they are about one commit).
- A combined diff of a run.
- Selecting text in lists, labels, menus or the graph.

## Anti-goals

- Text highlighted by a drag anywhere outside the listed places.
- Losing the ability to copy a commit's id, a message, a command or an error.
- A run that holds, without saying so, a commit of another line.
- The one-commit ways (click, its menu, the arrow keys, search) behaving differently or more
  slowly than today, except the one change of drag stated below.

---

## Part 1: where text can be selected

Off by default for the whole window. On in:

- **Text fields**: every field a person types in (the commit message, search boxes, dialogs'
  fields, the palette).
- **The diff and editor views and the terminal**: they are text areas of their own, with their
  own selection.
- **Read-only text a person copies** (my call, the owner did not object when told): the selected
  commit's details (full id, message, author, date); a command preview and the operation log's
  commands and output; the detail of an error or a notice; a path or an address shown in a
  dialog or a refusal.

Everything else selects nothing: toolbar, tabs, the left panel, file lists, headings, buttons,
menus, the graph, dialogs' labels and help lines, notices' titles. Over such text the pointer
stays an arrow. Cmd+A with the focus outside a field selects nothing. Cmd+C on a selection in
one of the places above copies as today.

## Part 2: a run of commits in the graph

The graph's selection is nothing, one commit (as today), or a **run**: two or more commits,
newest to oldest, each the **first parent** of the one above it. A run has an anchor (the commit
it was started from) and a far end.

```
  o  e41c  Fix typo                  <- far end        |
  o  9a02  Add export                                  |  selected (3)
  | o 77d0 Other branch's commit     (not in the run)  |
  o  1b7f  Parse dates               <- anchor         |
  o  c0de  First
```

**Selecting**

- A click on a row selects that commit, as today, and makes it the anchor.
- Shift+click on a row extends the run from the anchor toward that row.
- A press on a row that is **not selected**, then a move, starts a run at that row and extends
  it to the row under the pointer until the button is let go. The graph scrolls when the pointer
  nears its top or bottom edge.
- Shift+Up and Shift+Down move the far end by one commit of the run's line. Up and Down without
  Shift select one commit, as today.
- Esc with a run selected leaves only the anchor selected.
- The row of uncommitted changes is never part of a run.

**Which commits an extension takes.** Toward an older row: the anchor's first parents, one after
another, down to the last of them at or above that row. Toward a newer row: when the anchor is
on that row's own first-parent chain, that row down to the anchor; otherwise the commits above
the anchor on the line the anchor's dot is drawn on (each the commit whose first parent is the
one below it), up to the last of them at or below that row. Rows of other lines lying between
are not selected and are drawn as unselected. A run can hold a merge commit (its first parent
continues the line); the menu then says what cannot be done.

**Shown.** Every row of the run is drawn as the selected row is today. The details panel, with
a run, shows `4 commits selected` and the commits newest first (short id, summary, author,
date), and no diff (my call).

**Kept.** After the graph is read again, or the scope changes, the run stays when each of its
commits is still shown and they still form a run; otherwise the anchor alone stays selected if
it is still there, else nothing. Selecting a search result, or revealing a commit, selects that
one commit. A run is not saved with the tab: a tab opened again, or the app started again, has
the anchor alone selected, as one commit is saved today.

**Dragging to a branch** (the owner's choice: select, then drag)

- A press on a branch's or a tag's label drags that reference, as today.
- A press on a row that **is selected** (the one commit, or any commit of the run), then a move,
  drags the selection. Dropped on a local branch's label: for one commit, today's menu; for a
  run, `Cherry-pick 4 commits` there, with the switch first when that branch is not the current
  one, as today's two-step drop.
- So the one change to today: dragging a commit that is not selected no longer carries it; it
  starts a run. Click it first, then drag.

## Part 3: the run's menu

Right click on a row of the run, the context-menu key, or Shift+F10. A right click on a row
outside the run selects that row and opens its own menu, as today. The same entries are in the
palette while a run is selected.

```
  Cherry-pick 4 commits
  ---------------------
  Squash 4 commits…
  Drop 4 commits…
  Rebase interactively from here…
  ---------------------
  Copy 4 commit ids
```

- **`Cherry-pick 4 commits`**: applies them on the current branch, oldest first. One step
  (`Cherry-pick 4 commits`), one undo that takes all of them back, one command preview. A
  conflict stops it as a cherry-pick in progress, with today's banner: Continue goes on with the
  rest, Abort puts the branch back where it was. Disabled with the reasons the one-commit entry
  has (no commit on the current branch yet; a write is running), and, for a run holding a merge,
  `These commits include a merge.` A run shows no forecast in the graph before it is picked
  (one commit keeps its own).
- **`Squash 4 commits…`**: opens the interactive rebase dialog from the run's oldest commit,
  with every other commit of the run set to `Squash` and all commits above the run left as they
  are. The person sees the joined message, edits it, and presses `Rebase`. Nothing is written
  before that press. It is the dialog's own step and undo.
- **`Drop 4 commits…`**: the same dialog, with the run's commits set to `Drop`.
- **`Rebase interactively from here…`**: the same dialog from the run's oldest commit, with
  nothing set, as the one-commit entry does.
- These three are disabled, in the menu, with what the interface knows without asking: HEAD is
  not on a branch; the run holds a merge (the one-commit entry's own reasons). Everything else
  is the dialog's to refuse when it opens, as for the one-commit entry today: commits that are
  not on the current branch (`These commits are not all on the current branch.` when only some
  of the run's are; the core's own words when its oldest is not), a merge above the run, more
  commits than the dialog takes.
- `Drop 4 commits…` is also disabled when the run's newest commit is the branch's tip (dropping
  them would leave the dialog nothing to replay):
  `These are the newest commits of BRANCH. Reset BRANCH to the commit below them instead.`
- **`Copy 4 commit ids`**: the full ids, newest first, one per line.

## Rules

- A commit id from the interface is untrusted: the core checks it is a full id of a commit, and
  passes ids to Git so that none can be read as an option.
- Every new write is a step and has its command preview, like every other write.
- The graph's speed promises hold: drawing a frame, scrolling and the first rows are not slower
  with a run selected or while one is dragged out; the existing gates pass.
- A run is held by commit ids, never by row numbers.
- Which commits an extension takes is answered from the repository as it is, not from what the
  screen last showed. Whether a run can be rebased is the core's to say when the dialog opens.

---

## Approaches

**What a plain drag on a commit's row does.** It already carries the commit to a branch, and
that collides with dragging out a run.
1. *Select, then drag* (chosen by the owner): a drag from an unselected row selects; a drag from
   a selected row carries the selection. Both gestures are kept; carrying a commit takes a click
   first.
2. *Shift selects, drag stays*: nothing changes for a plain drag; a run needs Shift. The owner
   asked for a drag in the graph to select commits.
3. *Drag only selects*: commits can no longer be dropped on a branch. Takes a working gesture
   away.

**How a run is squashed or dropped** (my call).
1. *The interactive rebase dialog, filled in* (chosen): it exists, shows exactly what will
   happen, lets the message be edited, and is one step with one undo. No new write.
2. *A one-press squash with its own message box*: a second way to do what the dialog does, with
   its own write and its own refusals to keep in step.

**How text selection is turned off** (my call).
1. *Off for the window, on where listed* (chosen): one rule and a short list; a new panel is
   right by default.
2. *Off panel by panel*: every new panel selects text until someone remembers.

## Decided without the owner

- Read-only text a person copies stays selectable (the list in Part 1).
- The details panel lists a run's commits and shows no diff.
- A run follows first parents, and upward the line the anchor is drawn on.
- A run may hold a merge; the entries that cannot take one say so.
- Shift+arrows extend; Esc returns to the anchor.
- The run's entries are in the palette too.
- `These commits include a merge.` and `These are the newest commits of BRANCH. Reset BRANCH to
  the commit below them instead.` are my words.
- `Drop` is not offered for the branch's newest commits; the menu says to reset instead.
- The menu disables only what the interface already knows; the dialog refuses the rest in the
  core's words, as it does today for one commit.
- No forecast in the graph for a cherry-pick of a run.
- A run is not saved with the tab; the anchor is.

## Settled during the build

**Text**

- The details panel shows the full id, which is what a person copies.
- The operation log's command sits inside a button, where a selection cannot start. An open
  entry's output block starts with the command as its first line (`$ ` and the command), and
  the block can be selected.
- A refusal's text carries the one mark for copyable text, wherever it is shown: under a
  dialog's field, in place of the interactive rebase dialog's list or under it, in the conflict
  editor. Being an alert selects nothing by itself: a notice's title and buttons select
  nothing, and its message and detail carry the mark.

**The run**

- Which child continues a line upward (Part 2's "the line the anchor's dot is drawn on"):
  among the rows above, the nearest whose commit's first parent is the run's newest commit and
  whose colour is that commit's colour; when none has that colour, the nearest such row.
- A run holds at most 200 commits and reaches at most 5,000 rows from its anchor. A run is
  `capped` only when the 200-commit limit cut it, and the interface then says `A selection holds
  at most 200 commits.` Reaching 5,000 rows without finding the far end says nothing.
- The core's answer about a run also says whether its graph had finished being walked when it
  was read (`complete`). It is read before the run is, so a walk that ends in between counts as
  not finished. The graph decides from the answer: an answer that makes a run is taken; fewer
  than two commits from a finished walk is final (the anchor alone stays selected); fewer than
  two from a walk still going decides nothing: what is selected stays selected and drawn, and
  the same question is asked again as the walk goes on. This holds for every way a run is made
  or kept: a read of the graph, Shift+click, a drag, Shift+arrow.
- The newest thing the person asked always wins: an answer to an older question never replaces
  what a newer one gave, and is never asked again. The graph's own question after it is read
  again ("is this still a run?") gives way to anything the person does meanwhile. That
  question, when it fails, is asked once more.
- Shift+Up or Shift+Down toward the anchor shortens the run by one without asking the core.
  Shift+arrow presses made faster than the core answers are queued, and every one counts.
- While a run's rows are of an older graph (after the graph is read again, before its answer),
  the context-menu key opens the run's menu at the anchor's row, and nothing scrolls to the far
  end.

**The menu**

- With no run selected, a right click does not change the selection (as before). With a run
  selected, a right click outside it selects that row first.
- The palette shows the run's entries in place of the anchor commit's while a run is selected.
- The menu disables only what the interface knows: a merge in the run, no commit yet, HEAD not
  on a branch, and for Drop the branch's newest commits. Anything else is refused by the
  dialog when it opens. A squash or a drop of a run any of whose commits is not in the dialog's
  list (its newer commits are off the current branch, or it reaches above the branch's tip)
  shows `These commits are not all on the current branch.` in place of the list, and nothing
  is set; a run whose oldest commit is not on the branch gets the core's own refusal, `That
  commit is not on the current branch.`
- `Copy N commit ids` stays enabled while another operation runs: it writes nothing.

**Cherry-picking a run**

- `cherry_pick_run` takes ids newest first, as the graph shows them, and applies them oldest
  first.
- Before Git runs it refuses more than 200 ids with `A selection holds at most 200 commits.`,
  and fewer than two ids, or the same id twice, as an internal error (the interface sends
  neither). Its limit is the selection's own constant.
- A commit of the run already on the branch (an empty pick) stops the cherry-pick as one
  commit does today; `Skip` goes on with the rest.

**Not done**

- Shift+click on the hover card selects that one commit instead of extending the run; Cmd+A in
  a read-only side-by-side diff (the conflict editor's two sides) selects nothing.
- The graph's queue of questions about the run is to move out of the graph's view into a module
  of its own, and with it the workspace's echo of the run back to the view goes. Until then a
  fast drag may show, for a moment, the run as it was one answer earlier, or no run.
- `Squash N commits…` on a commit whose message is not stored as UTF-8 opens the dialog with
  `Rebase` disabled, and the reason only in the button's title.

## Left to the builder

- How text selection is switched off and on (style rules, one mark for copyable text), and
  where exactly each copyable text lives.
- How the commits of an extension are found within the speed rules (the rows carry no parent
  ids today): a read in the core, or what the interface already holds.
- How a run is drawn and hit within the frame budget; how far from an edge the graph starts to
  scroll during a drag, and how fast.
- The most commits a run may hold, if the interactive rebase list or the cherry-pick needs a
  limit, and what is said at the limit.
- The exact Git arguments of the cherry-pick of several, provided it is one step with one undo,
  has its preview, and a conflict leaves Git's own cherry-pick in progress.
- How the dialog is handed its filled-in lines.
- A smoke list (`docs/smoke/`), in the form of the earlier ones.

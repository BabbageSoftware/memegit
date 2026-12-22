# Working-changes row, drag and ghost preview: design

Last of the owner's five design ideas (after the command palette with timing receipts, the
undo timeline, and the graph scope chips). In the words it was pitched: "uncommitted changes
as the top graph row. Drag a branch or commit onto another and the graph draws the result as
ghost lanes before you drop. The ghost preview is the original part; highest cost, must hold
the scroll gate."

## Intent

Three gaps, one feature:

- **Working changes vanish when a commit is selected.** The right pane swaps to the commit's
  details and nothing in the history pane says there is uncommitted work, or how to get back
  to it, except a small button above the details.
- **Nothing can be dragged.** Merge, rebase, cherry-pick, revert and reset live only in
  right-click menus and the palette.
- **A history action is a leap of faith.** The menu says "Merge feature into main"; whether
  that is a fast-forward, a merge commit or nothing at all is found out by doing it.

What is built:

1. **The working row.** One row pinned above the commit graph that always shows the state of
   the working tree (how many files are staged, changed, untracked, conflicted) and stands
   for the current branch. Clicking it shows the working changes.
2. **The ghost.** When an action that changes history is about to be chosen (its menu item
   has the focus, or the pointer is on it), the core says what it would do, the working row
   says it in one sentence, and the graph marks the commits involved with dashed outlines.
   Nothing has happened yet.
3. **Drag.** A branch, a tag or a commit can be dragged onto the working row. Holding it
   there shows the ghost of the first thing that could be done; dropping opens a menu of the
   actions for that pair, each with its ghost. A drop never runs anything by itself.

Why: the product's point is that it is quick and performs well. The ghost answers "what will
this do" in the time it takes to move the pointer, from facts the core already has in memory.

## Goals

- The state of the working tree is visible in the history pane whatever is selected, and one
  click (or one key) returns to it.
- Before a merge, rebase, cherry-pick, revert or reset is chosen, the person can see whether
  it moves the branch, adds a commit, copies commits, or changes nothing, and how many
  commits are involved.
- The same preview is reached without a pointer: the right-click menus opened from the
  keyboard show the same ghost for the same actions.
- Dragging is forgiving: a drag that ends anywhere but on the working row does nothing, and
  one that ends on it still asks.
- Every speed gate holds. With no ghost and no drag, a frame of the graph does the work it
  does today plus one check that there is no ghost.

## Non-goals

- Saying whether an action would conflict, or what it would do to uncommitted changes. The
  ghost is about commits and the branch pointer only.
- Dropping onto anything but the working row: another branch, a commit row, the branch list.
  Git acts on the current branch; an action on another branch would need a switch first.
- New Git actions. The drop menu offers what the right-click menus already offer for that
  pair; "merge this commit" and "rebase onto this commit" are not added.
- A ghost in the command palette. Its actions run as today.
- A line from the working row to HEAD's commit while nothing is previewed, and a working row
  that scrolls away with the history.
- Scrolling the graph by holding a drag near its edge. The one place to drop is always in
  view.
- Removing the "← Working changes" button above the commit details.

## Anti-goals

- **A drop that writes.** A slip of the hand must never merge or reset.
- **A ghost that lies.** If memegit cannot say what would happen, it says "no preview", and
  draws nothing. It never falls back to a guess made in the interface.
- **A slower graph.** Any cost in the scroll path, the stage path or the first rows that the
  gates can measure is a failure of this feature, even if everything else works.
- **A drag that fights the scrollbar or a click.** Dragging the scrollbar scrolls; a click
  still selects.

## What the person sees

### The working row

Between the search bar and the graph, one row as tall as a graph row (24 px), in the graph's
font, across the whole width of the history pane. It does not scroll with the commits.

```
 ◌ Working changes   3 staged · 5 changed · 2 untracked
 ● main  Fix the parser                         Avery   2 h
 ● Add the lexer                                Brook   1 d
```

- A hollow ring stands where lane 0's dots are drawn (its centre 13 px from the left edge),
  so it reads as the row above the first commit.
- Then the words `Working changes`, then the summary in the muted colour.
- The summary names what the status holds, in this order, leaving out what is zero, joined by
  ` · `:
  - `Merge in progress`, `Rebase in progress`, `Cherry-pick in progress` or
    `Revert in progress` when the status reports an operation;
  - `N conflicted`; `N staged`; `N changed` (entries of the unstaged list that are not
    untracked); `N untracked` (untracked entries; a folder counts once, as the status lists
    it).
  - With nothing to name: `No changes`. Before the first status is read: nothing.
- It is a button. Its accessible name is `Working changes: ` followed by the same parts joined
  by `, ` (`Working changes: no changes` when clean). It is pressed (`aria-pressed`) and has
  the selection tint while no commit is selected. Choosing it deselects the commit, which
  shows the working changes in the right pane, exactly as "← Working changes" does.
- Keys: it is in the tab order just before the graph. Up in the graph, with the first row
  selected or with no commit selected, moves the focus to the working row and deselects the
  commit. Down on the working row moves the focus to the graph (and Down there selects the
  first row in view, as today). Nothing else about the graph's keys changes.
- It is always there, and always 24 px tall: with a clean tree, with no commits yet, before
  the first status is read, while the graph loads, in every scope.

### The ghost

A ghost is shown while one of these actions is the one about to be chosen:

| Action (id) | Asked of the core |
|---|---|
| `ref.merge` | merge of that reference |
| `ref.rebase` | rebase onto that reference |
| `commit.cherryPick` | cherry-pick of that commit |
| `commit.revert` | revert of that commit |
| `commit.reset.soft`, `.mixed`, `.hard` | reset to that commit |

"About to be chosen" means: its item in a menu (the reference menu, the commit menu, the drop
menu) has the focus; or the thing being dragged is held over the working row and this is the
first of its actions that is not disabled. In every menu, moving the pointer onto an item that
is not disabled now gives it the focus, so there is one highlighted item, not two. A disabled
item never has the focus and so never shows a ghost; with the pointer on one, the ghost stays
with the item that has the focus. An item that is not in the table shows no ghost. Closing the
menu or ending the drag removes the ghost.

The core answers with one of six outcomes. The working row's summary is replaced by a
sentence in the accent colour, and the graph marks rows **that are in view**:

| Outcome | Meaning | Marks in the graph |
|---|---|---|
| Nothing | the action would change nothing | none |
| Moves | the branch would point at an existing commit | a dashed pill with the branch's name, before that row's own labels |
| Adds | one new commit would be made on top of HEAD | a dashed ring around each parent's dot, and a dashed line to it from the top-left of the graph, under the working row's ring |
| Copies | commits of the branch would be copied onto a commit | a dashed pill `B +N` before that row's own labels |
| Moot | Git would most likely find nothing to do and stop | none |
| Unknown | memegit did not work it out | none |

All marks are in the accent colour, dashed (4 on, 3 off), 1.5 px. The lines and rings are
clipped to the lane column, as the graph's own lines are. A commit that is not in view gets
no mark: the sentence carries the whole meaning. While the ghost shows Adds, the working
row's ring is drawn dashed in the accent colour too.

### Words

`B` is the current branch's name, or `HEAD` when HEAD is detached. `X` is the branch, remote
branch or tag by its short name, or a commit by the first 7 characters of its id. Counts are
written with the thousands separator the commit limit uses, and `1 commit` is singular.

| Action, outcome | Sentence |
|---|---|
| Merge, Nothing | `Merge: B already contains X. Nothing would change.` |
| Merge, Moves | `Merge: B would move forward N commits to X, with no merge commit.` |
| Merge, Adds | `Merge: a new merge commit would join X into B, bringing in N commits.` |
| Rebase, Nothing | `Rebase: B is already on top of X. Nothing would change.` |
| Rebase, Moves | `Rebase: B would move forward N commits to X.` |
| Rebase, Copies | `Rebase: up to N commits of B would be copied onto X.` |
| Cherry-pick, Adds | `Cherry-pick: a copy of X would be added on top of B.` |
| Cherry-pick, Moot | `Cherry-pick: B already contains X, so there may be nothing to copy.` |
| Revert, Adds | `Revert: a new commit undoing X would be added on top of B.` |
| Revert, Moot | `Revert: B does not contain X, so there may be nothing to undo.` |
| Reset, Nothing | `Reset: B is already at X. Nothing would change.` |
| Reset, Moves, some leave and some join | `Reset: B would move to X; N commits would leave it and M would join it.` |
| Reset, Moves, some leave, none join | `Reset: B would move back to X; N commits would leave it.` |
| Reset, Moves, none leave | `Reset: B would move forward M commits to X.` |
| any, Unknown | `Merge: no preview for this one.` (and `Rebase:`, `Cherry-pick:`, `Revert:`, `Reset:`) |

Until the core has answered, the working row keeps what it showed. The sentence is also put
in a polite live region, so a person using the menus with a screen reader hears it after the
item's name.

While something is dragged and is not over the working row, the row's summary reads
`Drop X here to choose what to do with B`. If there is nothing that could be offered for the
pair (see Drag), the row does not change.

### Drag

- **What can be dragged.** In the branch list: a branch that is not the current one, a remote
  branch, a tag (one whose commit is known; the others have no menu today either). In the graph: a commit row. Pressing on the pill of a branch that is not the
  current one, of a remote branch or of a tag drags that reference; pressing anywhere else on
  the row drags the commit.
- **Starting.** The primary button, no modifier key, and 4 px of movement. Less than that is
  the click it always was. In the graph, a press in the rightmost 16 px (where the scrollbar
  is drawn), on a row that is not loaded, or below the last row starts nothing.
- **While dragging.** A small chip follows the pointer with the name of what is dragged (the
  reference's short name, or the commit's 7 characters and its summary, cut to fit 240 px).
  The graph and the branch list still scroll with the wheel. No text is selected by a drag.
  Nothing but the working row reacts.
- **Over the working row.** The row is outlined in the accent colour and shows the ghost of
  the first action of the pair that is not disabled.
- **Dropping on the working row** opens a menu at the pointer, named `X and B`, holding the
  actions of the pair in this order, built from the same definitions as the right-click menus
  (same labels, same disabled reasons, same confirmations, same undo):
  - a reference: `ref.merge`, `ref.rebase`;
  - a commit: `commit.cherryPick`, `commit.revert`, `commit.reset.soft`,
    `commit.reset.mixed`, `commit.reset.hard`.
  The first item that is not disabled has the focus, so its ghost stays up. If the list is
  empty (a reference, with no commit on the current branch yet), nothing opens.
- **Ending anywhere else**, pressing Escape, or the window losing focus ends the drag with no
  effect. The click that the browser may send after a drag is swallowed wherever it lands: a
  drag never selects a row, never jumps to a branch and never presses the working row. The
  swallowing starts when the button is released (a drag ended by Escape or by the window
  losing focus, with the button still down, waits for that release) and ends with that
  click, or with the next press of a button or key, or after 300 ms, whichever comes first,
  so it can never eat a click the person meant.
- **Without a pointer** there is no drag. The same actions, with the same ghosts, are in the
  menus that Shift+F10 or the Menu key opens on a branch or a commit; the palette runs them
  without a ghost.

## How it works

### The core says what would happen

A new read in the core, `forecast`, in-process through gix, no `git` spawned, nothing
written, no step recorded:

```rust
pub enum ForecastKind { Merge, Rebase, CherryPick, Revert, Reset }

pub enum Forecast {
    Nothing,
    Moves { to: String, leaves: u32, joins: u32 },
    Adds { parents: Vec<String>, joins: u32 },
    Copies { onto: String, commits: u32 },
    Moot,
    Unknown,
}

/// In the core's `read` module, beside the references read.
pub fn forecast(repo: &Repo, kind: ForecastKind, rev: &str) -> Result<Forecast>;
```

`rev` is a full reference name or a full commit id, as the writes take it. Ids are full
40-character ids. It rests on one walk, the one that already counts a branch against its
upstream (`ahead_behind` in `read/refs.rs`), made to work for any two commits and to report:
commits only HEAD has (`ahead`), commits only the target has (`behind`), whether any `ahead`
commit is a merge, whether the two share a commit at all, and whether it gave up. It gives up when it has read 10,000 commits, and
when it meets a commit that is not in the repository (the edge of a shallow clone): counts
past such an edge would be wrong.

Rules, with `head` = HEAD's commit and `target` = the commit `rev` names:

- No commit on the current branch, or a merge, rebase, cherry-pick or revert is stopped half
  way (the app refuses a merge, rebase, cherry-pick and revert then; a reset would end the
  stopped operation, which is more than a moved branch): `Unknown` for every kind.
- The walk gave up: `Unknown` for every kind. Two histories that share no commit end here
  in any repository of size, because only reading both to the end shows it.
- The walk finished and the two commits share no commit: `Unknown` for Merge (Git refuses to
  merge unrelated histories). Rebase, Reset, CherryPick and Revert answer by their rules: Git
  does them.
- **CherryPick:** `behind == 0` (HEAD already contains the commit) → `Moot`; else
  `Adds { parents: [head], joins: 1 }`.
- **Revert:** `behind > 0` (HEAD does not contain the commit) → `Moot`; else
  `Adds { parents: [head], joins: 1 }`.
- **Reset:** `target == head` → `Nothing`; else `Moves { to: target, leaves: ahead, joins: behind }`.
- **Merge:**
  - `branch.<current>.mergeoptions` is set, or `merge.verifySignatures` is true → `Unknown`.
  - `behind == 0` → `Nothing`.
  - `ahead == 0`, and `rev` is an annotated tag that is not stored under its own name
    (`refs/tags/<the name written in the tag>` is not that tag) → `Unknown`: Git makes a
    merge commit of such a tag unless told otherwise.
  - `ahead == 0` and `merge.ff` is not false → `Moves { to: target, leaves: 0, joins: behind }`.
  - `merge.ff` is `only` (and `ahead > 0`) → `Unknown` (Git would refuse).
  - otherwise → `Adds { parents: [head, target], joins: behind }`.
  `merge.ff` is a Git boolean or `only`: every spelling of false Git accepts counts as false.
- **Rebase:**
  - `ahead == 0` and `behind == 0` → `Nothing`.
  - `ahead == 0` → `Moves { to: target, leaves: 0, joins: behind }`.
  - `behind == 0` and no `ahead` commit is a merge → `Nothing`.
  - `behind == 0`, an `ahead` commit is a merge, and `rebase.rebaseMerges` is set to anything
    but false → `Unknown` (Git keeps the merges and may have nothing to do).
  - otherwise → `Copies { onto: target, commits: ahead }` ("up to": Git leaves out commits
    whose change is already there, and merges unless told to keep them).
- The branch list's own counts keep their walk without a limit, at the speed they have today.

Known limits of the forecast, accepted:

- The walk trusts commit dates the way the branch list's counts do. In a history whose dates
  run backwards a count can be off, and Nothing or Moves can read as Adds.
- A branch or tag merged more than 10,000 commits ago gets "no preview", not "already
  contains".
- Configuration is read in-process, as `user.email` is for the Mine scope. A setting that
  exists only in a file the login shell points Git at (`GIT_CONFIG_GLOBAL`,
  `XDG_CONFIG_HOME` set in the shell profile) is seen by the `git` the app runs and not by
  the forecast.
- With `rebase.updateRefs`, other branches move with a rebase; the sentence names only `B`.
- The forecast reads ancestry, not content. A cherry-pick of a change the branch already has
  under another commit, or a revert of something already reverted, is forecast as a new
  commit and ends with nothing to commit.

A Tauri command `forecast(id, kind, rev) -> Forecast` runs it on a blocking thread, as
`refs_list` does. Types go through the generated bindings.

**Gate (bench on the 100,000-commit fixture, in `cargo bench -p memegit-core -- --gate`):**
a forecast of a merge of a commit 50 commits from HEAD: median under 5 ms; of a commit
farther than the walk's limit (the answer is `Unknown`), for a merge and for a cherry-pick:
median under 50 ms each. These two
numbers are estimates made before measuring; the 50 ms is the requirement and the 10,000 is
the knob: if 10,000 commits cannot be read in 50 ms, the limit goes down, not the gate up.

### The interface draws what the core said

- **Actions carry what to ask.** `Action` gets an optional field naming the forecast
  (`kind`, `rev`, and the name `X` for the sentence). The reference and commit action
  builders fill it for the ids in the table above. Nothing else about an action changes.
- **Menus report the item about to be chosen.** `Menu` tells its owner which item has the
  focus; the reference menu, the commit menu and the drop menu pass that item's forecast
  request (or none) to the ghost.
- **One ghost per repository tab.** A small store holds the current request and the core's
  answer. A new request replaces the old one; an answer to a request that is no longer
  current is dropped. When the repository's references change while a ghost is shown, the
  same request is asked again. Errors from the core show no ghost and are not reported: the
  action's own error will say more if it is chosen.
- **The working row** reads the status store and the ghost store in a component of its own,
  so that a status change or a ghost change renders that row and nothing else in the
  workspace.
- **The graph** takes the ghost through its handle and draws the marks inside `drawGraph`,
  from the rows it already has for the frame: it compares each row in view against at most
  three commit ids. With no ghost the frame does one null check more than today. The blank
  row counter, the first-rows mark and the scroll script are untouched; the graph's scroller
  is 24 px shorter and its own arithmetic does not change.
- **Drag** is built on pointer events with pointer capture, as the pane dividers are, not on
  HTML drag and drop (the window's native file-drop handling stays as it is). The capture is
  taken by something that outlives the drag (the graph's scroller, the branch list's own
  element, not one of its lines, which leave the document when the list scrolls). A captured
  pointer sends the working row no enter or leave events, so "over the working row" is the
  pointer's position tested against the row's rectangle on each move. While no button
  is down, moving the pointer over the graph or the branch list runs nothing but an early
  return. The chip is moved by writing its style, not by rendering. Finding the pill under a
  press reuses the label layout of the draw code as a pure function, run once per press.
- **What is dragged is held by name and commit id**, never by row number, so a graph that is
  replaced during a drag changes nothing.

### The interface still never predicts

The rule from the earlier designs ("the interface re-reads from the core and does not predict
results") holds. Every word and mark of the ghost comes from a `Forecast`; the interface maps
outcome to sentence and to marks and adds nothing. The forecast itself is the core reading
Git's data and configuration, and it says `Unknown` where it has not read enough to be sure.

## Approaches

**The working row.**
- *Pinned row above the graph, in the document (chosen).* No change to any row arithmetic of
  the graph (about 12 places map pixels to rows), nothing added to the scroll path, a real
  button for keyboard and screen reader, and a drop target that is always in view, which is
  what lets drag work without scrolling while dragging. It costs the line from the row to
  HEAD's commit.
- *A row drawn in the canvas above row 0.* Reads most like a graph row and could carry a line
  to HEAD when HEAD is the first row. Every pixel-to-row place takes an offset, most of the
  graph's tests move by 24 px, the row scrolls out of reach of a drag, and the line has no
  lane to run in when HEAD is not the first row.
- *A row made by the core's layout (a child of HEAD).* A true graph row with a correctly
  routed line. The graph would hold a row that is not a commit: counts, limits, search,
  scopes and every test that reads row 0 change, and the layout of every graph shifts.

**The preview.**
- *The core forecasts, per action; a drop opens the menu (chosen).* One honest source,
  the same preview for pointer and keyboard, and a drop that cannot write.
- *The interface works the result out from the rows it has loaded.* No new core read, but it
  knows only lanes and rows near the viewport, not ancestry, and would have to copy Git's
  rules; it breaks the no-prediction rule.
- *A drop runs a default action at once.* Fastest gesture, and a slipped drag merges.

## Constraints

- Gates that must still pass, unchanged: scroll (`scripts/measure-scroll.sh`: 95% of frames
  on time, 0 blank rows), stage (`scripts/measure-stage.sh`: under 100 ms; the working row is
  a status listener and renders inside that window), first 2,000 rows under 150 ms, bundle
  under 1,500,000 bytes, and every existing bench gate.
- macOS only; pointer means mouse or trackpad.
- Repository text (branch names, summaries) is shown as text, never as markup, and one line.
- The app's own look: the ring, the dashed marks and the chip use the theme's colours; no
  other product's artwork or wording is copied.
- Bindings are generated (`npm run bindings`), never edited by hand.

## Left to the builder

- Where the new interface modules live and what the stores look like.
- The chip's look, the exact curve of the dashed lines, the outline of the working row while
  it is a drop target.
- How `Menu` reports the item that has the focus.
- Whether the general walk and the branch list's walk are one function with a limit or two.

## Decided without the owner (delegated)

The owner handed design calls to the designer for this run of work. These are the ones that
shape what gets built; each can be reversed, at the cost named.

- **The working row is pinned and has no line to HEAD.** If the owner wants it to scroll with
  the commits and be wired to HEAD: the row moves into the canvas and drag needs scrolling
  while dragging.
- **The row is always there**, clean tree included, so the graph never shifts by a row.
- **One place to drop, and a drop opens a menu.** If the owner wants drop-to-run, or drops
  onto other branches: new actions (switch first) and a confirmation of their own.
- **The ghost belongs to actions, not to the drag,** so the right-click menus show it too.
- **The ghost marks only rows in view** and draws no line to a commit that is off screen.
- **Marks, not rerouted lanes.** "Ghost lanes" became dashed pills, rings and lines over the
  graph as it is; the graph is not laid out again as it would be afterwards.
- **No conflict forecast.** Possible later with `git merge-tree`, at the cost of a spawned
  process per preview.
- **The walk reads at most 10,000 commits**; past that the ghost says "no preview".

## Settled after the builder check

A second reader checked this document against the code and against Git 2.54 before planning.
What changed:

- **Cherry-pick and revert are not always a new commit.** Git adds nothing when the commit is
  already in the branch (cherry-pick) or not in it (revert), and that is the commonest drag: a
  commit from lower in the graph. Both now use the walk and have an outcome of their own,
  Moot, with a sentence that says why.
- **More configuration decides the answer:** `rebase.rebaseMerges`, `merge.verifySignatures`,
  every spelling of a false `merge.ff`. Where the forecast cannot be sure it says Unknown.
- **A stopped operation** (merge, rebase, cherry-pick, revert half way) makes every forecast
  Unknown: Git refuses the action.
- **A shallow clone's edge** makes the walk give up instead of counting short.
- **The answer is the outcome alone.** The first draft also returned HEAD's commit and the
  target; nothing used them.
- **Menus:** the pointer now moves the focus, in every menu, so "the item about to be chosen"
  is one thing. This changes menus that exist (two items could look highlighted before).
- **Drag details that a builder would have had to guess:** how long the click after a drag
  is swallowed, what holds the pointer capture, how "over the working row" is known, no text
  selection, references without a commit are not draggable.
- **Keys:** Up with no commit selected goes to the working row too.
- Left as they were, with the limits now written down under "Known limits of the forecast":
  commit dates out of order, very old merged branches, configuration visible only to the
  login shell.

## Settled by the review of the forecast

- **Merge of two histories that share no commit** answered "a new merge commit" in a small
  repository, where the walk reads both histories to the end without giving up. Git refuses
  such a merge. The walk now reports whether the two share a commit, and Merge answers
  Unknown when they do not.
- **Cherry-pick or revert of a merge commit** still answers "a new commit", though Git needs
  to be told which parent. Left as it is: the interface disables both actions for a merge
  commit, and a disabled action shows no ghost.

## Settled by the review of the whole feature

- **A renamed annotated tag** (`git tag new old; git tag -d old`) merged as a fast-forward in
  the forecast and as a merge commit in Git. The forecast now says Unknown for it.
- **Holding a drag above the graph** could, in the browser engine the app runs in, make the
  graph scroll by itself (its text-selection scrolling). A press that may become a drag now
  cancels the press's default, and takes the focus itself. Unseen in a window; a smoke step
  checks it.
- **Clicking the working row gives it the focus**, so Down after a click goes to the graph.
- **A menu with no item that can be chosen** (a drop while a fetch runs) takes the focus
  itself, so Escape closes it.
- **A pointer that moves with no button down ends a drag** whose release was lost.
- **The smoke list** gained the steps that only a window can show, and three steps that
  assumed a click focuses a button were reworded.
- Left as they are, and known: a press that closes a menu in the same instant can pick the
  neighbouring pill on the one row that carried a ghost pill; after `git switch` run outside
  the app with a menu open, the sentence can name the old branch until the focus moves; a
  right-click during a drag opens a menu and the drag goes on; a branch deleted during a
  drag still gets its drop menu until the next references read.

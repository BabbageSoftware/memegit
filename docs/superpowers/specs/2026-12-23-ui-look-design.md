# The new look: columns, one toolbar, a cool slate theme

Date: 2026-12-23. Status: decided under the owner's standing delegation of design calls;
the owner asked for the result ("The UI needs to look like this", with a screenshot of
another Git client showing this repository) and sent a screenshot of memegit as it is.

## Intent

The owner opened memegit beside another Git client and wants memegit arranged and styled
like it: one toolbar with captioned icon buttons, a left panel of sections with counts, a
graph laid out in named columns with the reference labels in a column of their own, a
right panel with the unstaged and staged lists over a commit box, a cool dark slate theme,
and more air per row. memegit today is three thin stacked bars over a warm, orange-accented
window whose graph draws labels inline before the subject.

The why, as I read it: the app works and is fast, and it looks like a prototype. The
owner wants it to look like a finished product of its kind.

## Goals

1. The window is arranged like the reference: toolbar, left sections, graph in columns,
   right panel, bottom line.
2. The theme is cool slate with one cool accent, in both dark and light.
3. Rows have more air: 28 px graph rows, 26 px list rows, 13 px text.
4. Everything memegit does today still works, with the same words, the same keys and the
   same accessible names unless this document changes one.
5. Every speed gate still passes, unchanged.

## Non-goals

- Features of the other product that memegit has no backend for: worktrees, cloud
  patches, issues, teams, a launchpad, agents, profiles, notifications, a zoom control.
- Redo (the core has undo only), a pull-mode dropdown, a repository or branch switcher
  dropdown in the toolbar, a tree view of changed files, a discard-all button.
- Author pictures. The app makes no network request for pictures and its content
  security policy forbids remote images.
- The commit body in graph rows. Graph rows carry the subject only; adding the body
  would grow every page of rows and weigh on the core's 2 ms page gate.
- Grouping remote branches by remote.

## Anti-goals

- **A copy of the other client's identity.** The first design's rule stands
  (`2026-12-21-memegit-design.md` §4): layout conventions are fine; branding, icons,
  colours and visual identity are memegit's own. No icon, colour value, word or artwork
  is taken from the other product. Icons are drawn for memegit; the palette below is
  memegit's.
- **A slower graph.** Nothing new runs while the pointer moves with no button down. A
  frame of the graph adds only what this document names.
- **Broken words.** A restyle that changes what a button says or how a screen reader
  names a thing, where this document does not say so.

## What the person sees

```
┌ tabs: [▣ memegit ×] [▣ other]   Open…  New…  Clone…                    ⌘K  ⚙ ┐
├ toolbar ───────────────────────────────────────────────────────────────────────┤
│ repository     branch       Undo  Fetch  Pull  Push │ Branch  Stash  Pop │ Terminal │
│ memegit    ›   main          ↶     ⟳      ↓     ↑   │   ⑂      ⊟     ⊠  │   ▷_     │
├──────────────┬────────────────────────────────────────────────┬─────────────────┤
│ [Filter…   ] │ (All)(Current branch)(Mine) [Search…         ]│ 1 changed file  │
│ ▸ ▭ LOCAL  4 │ BRANCH / TAG │ GRAPH │ COMMIT MESSAGE │AUTHOR│DATE│   on main    │
│ ▸ ☁ REMOTE 0 │              │  ◌  Working changes  1 untracked │ UNSTAGED 1  [Stage all]│
│ ▸ ◇ TAGS   0 │  [✓ main] +1 ─●▒▒▒▒▒│▌Merge sdd/ghost-final-fix … Dino 9h│ ? TIDEWATER… │
│ ▸ ⊟ STASHES 0│              │ │●▒▒▒│▌docs(smoke): the steps only …      │ STAGED 0    │
│              │              │ │●▒▒▒│▌chore: the working row's parts …   │ ☐ Amend last commit │
│              │              │ ●▒▒▒▒│▌docs(design): what the review …    │ [Summary          72]│
│              │              │                                  │ [Description       ]│
│              │              │                                  │ [      Commit      ]│
├──────────────┴────────────────────────────────────────────────┴─────────────────┤
│ Diff   Terminal   Operation log                                                  │
├ main ↑0 ↓0 ─────────────────────────────────────────────── fetch · 412 ms ───────┤
```

### Theme

New values for every colour variable, two new variables, and a font variable. Dark is
the theme the reference shows; light is retuned to the same family.

| Variable | Dark | Light | Used for |
|---|---|---|---|
| `--mg-bg` | `#1b1e25` | `#f7f8fa` | the graph, editors, the window |
| `--mg-surface` | `#20242c` | `#eef0f4` | side panels, bars |
| `--mg-raised` (new) | `#272c36` | `#e4e7ed` | the toolbar, column and list headings, fields |
| `--mg-line` (new) | `#2f3541` | `#d5d9e0` | dividers between regions and rows |
| `--mg-border` | `#6f7888` | `#6e7684` | outlines of controls (keeps its 3:1 rule) |
| `--mg-fg` | `#e6e9ef` | `#1b1f26` | text |
| `--mg-fg-muted` | `#a0a9b8` | `#5b6472` | secondary text |
| `--mg-accent` | `#4fc1d9` | `#0b7285` | the one accent |
| `--mg-selection` | `#4fc1d933` | `#0b728524` | the selected row |
| `--mg-lane-0..7` | `#45b8d6` `#b58cf5` `#f0a04b` `#e3c84f` `#6fa0f7` `#f06a9b` `#5fd08a` `#a3b1c2` | `#0b7285` `#6741d9` `#9a5b00` `#7a6400` `#1864ab` `#c2255c` `#2b7a3d` `#55606e` | graph lanes |

- `--mg-danger` stays lane 5, `--mg-diff-add` lane 6, `--mg-diff-del` lane 5. New
  `--mg-ok: var(--mg-lane-6)` for the stage-all and commit buttons' positive colour.
- Tailwind utilities `raised` and `line` and `ok` are added to the `@theme` block beside
  the existing ones.
- Dividers between regions and rows use `line`; outlines of fields, buttons and
  checkboxes keep `border`. The rule that `border` contrasts 3:1 with `bg` and `surface`
  stays, and gains: against `raised` too. Lanes keep 4.5:1 against `bg`. If a value in
  the table fails a rule, the builder nudges that one value until it passes and says so.
- `--mg-font-ui: -apple-system, BlinkMacSystemFont, "SF Pro Text", "Helvetica Neue",
  sans-serif` on the root, 13 px. The graph reads its font from the scroller as today,
  at 13 px.

### Icons

One file of memegit's own icons, each a 16 px inline SVG drawn with 1.5 px strokes in
`currentColor`, `aria-hidden`, no text: undo, fetch, pull, push, branch, stash, pop,
terminal, repository, local, remote, tag, stash-section, search, chevron-right,
chevron-down, check, close. They are drawn for this app from plain geometry (arrows,
lines, circles, boxes); none is traced or taken from another product or icon set.

### Tab strip

As today in content and order. Each tab gains the repository icon before its name; the
active tab is `bg` with a 2 px accent line on top, the others `surface` and muted.
Open…, New…, Clone…, ⌘K and settings stay.

### Toolbar

One bar, 48 px tall, `raised`, replacing both the name line under the tabs and the
32 px button line.

- **Left:** the repository's name under the caption `repository`, a chevron, then what
  `describeHead` says today under the caption `branch`. They are text, not buttons. The
  name stays the page's `h1` and the head line its `p`, inside a `header`, so what reads
  them today still does.
- **Centre:** buttons, each an icon over a caption, 48 px wide at least:
  Undo, Fetch, Pull, Push, a divider, Branch, Stash, Pop, a divider, Terminal.
  - Fetch, Pull, Push, Branch, Stash are today's actions with today's words and titles.
  - Undo is the existing action `undo.newest` (what ⌘Z runs), caption `Undo`.
  - Pop is the existing `stash.pop` for the newest stash, caption `Pop`, title
    `Pop the newest stash`; disabled with the reason `No stash to pop` when there is none.
  - Terminal shows the bottom panel on its Terminal member, opened if collapsed, caption
    `Terminal`. It is not a write and is never disabled.
- The toolbar keeps `role="toolbar"` and its name. A caption is the button's text, so a
  button's text content is its word alone, as today.
- With no repository open nothing of this bar shows, as today.

### Left panel

- A filter field on top: `aria-label="Filter references"`, placeholder `Filter`. Typing
  keeps the lines whose name contains the text, letter case ignored, in every section;
  a section's count becomes the number kept; sections that keep a line show open while
  the field has text, and go back to how they were when it is emptied. Escape in the
  field empties it. With text and nothing kept the panel says `No reference matches.`
- Section headings: 26 px, `raised`, a chevron, the section's icon, the name in small
  capitals as today, and the count at the right edge in the accent colour. A `line`
  divider under each.
- Lines: 26 px. The current branch keeps its weight and the `HEAD` mark; ahead and
  behind counts and the `⋯` button stay.
- Accessible names of groups, lines and buttons are today's.

### The graph in columns

Left to right: **branch / tag**, **graph**, **commit message**, **author**, **date**.

- **Heading line** above the working row, 24 px, `raised`, small capitals, muted:
  `BRANCH / TAG`, `GRAPH`, `COMMIT MESSAGE`, `AUTHOR`, `DATE`, each starting where its
  column starts. It is not inside the graph's scroller. Its captions are decoration
  for sighted use and are `aria-hidden`, since the graph is one application element that
  names its rows; the divider below is not hidden.
- **The branch / tag column** is 160 px wide by default, between 80 and 360. A divider
  at its right edge in the heading line is dragged to change it (Left and Right arrows
  too, 16 px a step, with `role="separator"` and the name `Resize branch column`); the
  width is kept per tab with the pane widths.
  - It holds the row's labels as pills, in today's styles per kind, laid out from the
    left for as long as they fit; when not all fit, the last thing in the column is a
    count of the ones left out, `+N`, in muted text.
  - **The current branch's pill** carries a tick before its name and the accent fill,
    and comes first. On that row the separate `HEAD` pill is not drawn. With HEAD
    detached the `HEAD` pill is drawn as today.
  - A row with labels gets **a line in its lane's colour** from the last pill (or the
    count) to its node, through the graph column, under the nodes.
  - A ghost's pill is drawn first in this column, as it is drawn first today.
- **The graph column** starts where the branch column ends. Lanes are 14 px apart
  (10 today), nodes 4.5 px in radius (3.5), a merge hollow as today. Its width follows
  the lanes seen, as today, up to 40 % of what is left after the branch column.
  - Each row has **a band** in its lane's colour at 16 % opacity from its node to the
    column's right edge.
- **The commit message column** starts with **a bar** 2 px wide in the row's lane
  colour, full row height, then the subject as today.
- **Author and date** stay where they are and as they are, while the subject keeps at
  least 120 px. In a graph too narrow for that neither is drawn, their captions in the
  heading line are hidden, and the subject runs to the right edge.
- **Rows are 28 px** (24 today), text 13 px.
- **The working row** is 28 px as the rows are. Its ring sits on lane 0, which is now
  after the branch column, and moves with that column's width without a render of the
  workspace. Its text starts 12 px right of the ring. Its words, its ghost sentence and
  its drop behaviour do not change. The ghost's dashed line still starts under the ring.
- **Pressing and dragging** use the one label layout that drawing uses, as today, so a
  press on a pill in the branch column drags that reference and a press elsewhere on a
  row drags the commit. On the row that carries a ghost's pill the layout
  includes that pill, so a press lands on the label drawn there; a press on the ghost's
  own pill is a press on the commit (this replaces the earlier rule that the hit test
  ignored a ghost's pill). A press on the count `+N` or on the tick's pill follows today's
  rules for what may be dragged (the current branch is not).
- Clicks, the context menu, keys, search, scope chips, the end line: unchanged.

### Right panel

Working changes:

- A top line, 28 px, `raised`: `N changed files on` and the branch as a pill, N being
  the number of different paths in the conflicted, unstaged and staged lists (`1 changed
  file on`; with HEAD detached or unborn, `describeHead`'s words in place of the pill;
  with nothing changed, `No changes on`).
- Headings `Unstaged` and `Staged` keep their words, counts and buttons; they become
  26 px `raised` bars that stay at the top of the scroller while their list scrolls
  under them; the `Conflicted` heading does the same, and a later heading covers an
  earlier one. `Stage all` is filled in the `ok` colour with `bg`-coloured text;
  `Unstage all` is an outlined button.
- File lines are 26 px. The kind letter keeps its letter and gains a colour: added and
  untracked `ok`, deleted and conflicted `danger`, modified, renamed and type-changed
  the amber lane (lane 2). The letter stays, so colour is never the only sign.
- The commit box: `Amend last commit` first; then a one-line **summary** field
  (`aria-label="Commit summary"`, placeholder `Summary`) with a counter at its right
  showing 72 minus its length, in the danger colour below zero (nothing is refused);
  then a **description** field (`aria-label="Commit description"`, placeholder
  `Description`, three lines); then one full-width button, filled in the accent colour,
  saying `Commit` or `Amend` as today, disabled as today.
  - The message sent is the summary, and when the description is not blank, a blank
    line and the description. A message that is put into the box (amend's previous
    message, an undone commit's message) is split after its first line: the first line
    is the summary and the rest, without the blank lines that lead it, the description.
    Such a message is sent back exactly as it arrived when neither field was changed, so
    an amend that changes nothing rewrites nothing.
  - The draft is kept as the two fields, per repository, as the one message is today;
    it is empty when both are blank. Commit needs a summary: with a blank summary the
    button is disabled with today's reason, whatever the description holds.
  - Enter in the summary moves to the description. There is no key that commits today
    and none is added. Whatever focused the message box today focuses the summary.

Commit details: the same information in the same order, with the header on `raised`,
`line` dividers, 26 px file lines with coloured kind letters, and `← Working changes`
as today.

### Bottom panel and status bar

Same content. The member strip and the status bar are `surface` with a `line` divider;
the chosen member is marked by `fg` text and a 2 px accent line under it, the others
muted. The status bar stays 24 px.

## How it works

- **Theme:** `src/styles/theme.css`. The graph's `readTheme` reads no new variable.
- **One layout for labels.** `placeLabels` stays the single layout for drawing and for
  `labelAt`; it gains the column's bounds and the rule for the current branch's pill and
  the count. The graph learns the branch column's width from a property; the canvas
  origin stays the section's left edge, so lane 0 is at `branch column + LANE_0_X`.
- **The branch column's width** lives in the tab's view state. The workspace sets it as
  a CSS variable on the History section; the heading line and the working row place
  themselves from that variable. The width is workspace state, as the pane widths are,
  so dragging its divider renders the workspace as dragging a pane divider does today.
  The graph is told the new width and schedules one frame.
- **The graph column's width** is known only to the canvas (it grows with lanes seen).
  The canvas reports it when its value changes (while the window is resized that can be
  every frame; a scroll that changes nothing reports nothing) by setting a CSS variable,
  with no React state, and the heading line places `COMMIT MESSAGE` from it.
- **Which branch is current** reaches the canvas as a property; when it changes the
  canvas schedules one frame, since a switch between two branches at one commit changes
  no row.
- **Per frame, the graph adds:** one filled rectangle per row in view for the band and
  one for the bar, batched by colour like the lines are; for rows with labels, one line.
  Nothing else. No per-row allocation that today's frame does not make.
- **Toolbar:** `Toolbar` renders the header and the buttons; `App` stops rendering its
  own header. `toolbarActions` grows by Undo and Pop; Terminal goes through the panel
  state.
- **Filter:** in `RefsPanel`, over the lines it already holds; the list stays
  virtualised.
- **Commit box:** the draft becomes two fields; a whole message that arrives (amend's,
  an undone commit's) is split, and what is sent is joined; both are pure functions.

## Approaches

1. **Restyle in place, columns in the canvas (chosen).** Keep every component and the
   single canvas; move the label layout into a column; change tokens and sizes. Keeps
   the scroll path and the tests' structure; the look changes everywhere because the
   tokens do.
2. **Labels as DOM beside the canvas.** A virtualised DOM column for pills would give
   hover and tooltips for free, and costs a second scroller kept in step with the
   canvas on every frame: a new way to drop frames or show rows out of step. Rejected
   for the scroll gate.
3. **Theme only.** New colours and sizes, labels stay inline. Cheapest, and misses the
   thing that most makes the reference read as it does: the columns. Rejected.

## Constraints

- The gates in `scripts/measure-*.sh`, `scripts/check-bundle.sh` and
  `cargo bench -p memegit-core -- --gate` pass unchanged. Nothing in the core changes.
- No listener for pointer movement while no button is down (as now).
- No network, no new dependency, no image file. Icons are inline SVG.
- Both themes; WCAG AA contrast for text; a state is never shown by colour alone.
- English only. Words not named here stay as they are.
- macOS, WebKit.

## Changes to earlier documents

- The working row is "as tall as a graph row" and that is now 28 px; its ring's centre
  is on lane 0, now `branch column + 15 px` from the section's left edge
  (`2026-12-22-working-row-and-ghost-design.md` said 24 px and 13 px).
- The first design's diagram (§7.8) showed labels inline and a 32 px toolbar; this
  document replaces that arrangement.

## Left to the builder

Exact paddings, radii, hover tints, the icons' drawings, focus-ring offsets, how the
heading line's captions are cut when a column is narrow, and the amber used for the
modified letter in the light theme if lane 2 fails contrast on `surface`.

## Decided without the owner (delegated)

1. **Arrangement like the reference, identity memegit's own**: own icons, own palette,
   own words. Costs if wrong: the owner wanted it closer; colours are variables and can
   be changed in one file.
2. **Nodes stay dots** (larger), not author pictures or initials. Pictures need the
   network; initials need lanes twice as wide. Costs: the graph reads less like the
   reference.
3. **Author and date columns stay.** The reference has none; they are useful. Costs:
   less room for the subject.
4. **No commit body in rows.** Costs: rows show the subject only.
5. **Fetch stays in the toolbar; no Redo; Pop and Terminal and Undo are added.**
6. **The search box and scope chips stay above the graph** and not in the toolbar.
7. **One scroller for unstaged and staged**, with sticky headings, not two fixed halves:
   the lists are virtualised in one scroller and the stage gate is 100 ms.
8. **A filter for references** is built; "Viewing N", worktrees and the rest are not.
9. **Rows 28 px, lists 26 px, text 13 px.**
10. **The label overflow is a count.** With no pointer tracking there is no hover; the
    column can be widened to see more.

## Settled after the builder check

- The divider of the branch column is not inside anything hidden; only the captions are.
  The window then has three separators, the references pane's still first.
- The commit box keeps two fields, not one joined string (a joined string would split
  differently on every keystroke). A blank summary disables Commit.
- No key commits today; none is added.
- Dragging the branch column's divider renders the workspace, as the pane dividers do.
- The current branch reaches the canvas as a property that schedules a frame.
- Before the first references read the toolbar shows the tab's own head, as the header
  did. The toolbar's Undo shows the caption `Undo` and carries the action's label as its
  title; it follows the steps the palette's Undo follows.
- N in the top line counts different paths.
- Dark muted text is `#a0a9b8` so it keeps 4.5:1 on a selected row.

## Settled by the review of the whole restyle

The five parts were built side by side; the review of the whole found what no part owned.

- **Bars meet across the panes.** Each pane's first bar is 30 px on `surface` (the filter,
  the search bar, the top line of the changes); the second is 26 px on `raised` (section
  headings, the graph's heading line, the list headings). The heading line is 26 px, not 24.
- **The search field and the filter are one kind of field**: on `raised`, 22 px tall in
  their bars, the same corners, the same focus mark.
- **Every divider between regions and rows uses `line`**, in the files no part owned too
  (bottom panel, diff, terminal, log rows, banners, notices, palette, menus).
- **A failure is written in the danger colour**, not the accent, which is no longer a
  warning colour. Marks that ask for attention without being failures use `warn`.
- **The graph column is at least 56 px wide**, so its caption is whole and a band is
  visible in a straight history. The 40 % cap still wins in a narrow graph.
- **`COMMIT MESSAGE` keeps its room** when author and date are hidden.
- **The selection is a neutral tint** (the text colour at low opacity), so a selected row
  does not read as a wider band of the first lane.
- **Pills are 18 px tall** in the 28 px row.
- **The active tab is `raised`**, joining the toolbar under it.
- **The commit box is shorter**: the description starts at two lines; tighter padding.
- **A text of several lines pasted into the summary** is split as an arriving message is,
  when the description is empty.
- **Focus on every field is the accent outline** the filter has; a focused pane divider
  fills its 5 px.
- **Light-theme colours nudged for 4.5:1** on `raised` and on a selected row; the pairs
  are now tested.
- **`No reference matches.`** is said through a region that is always in the document.
- **Before the first references read** the changes' top line and the graph's tick use the
  tab's own head, as the toolbar does.
- The repository's name is larger than its caption. The end line of the graph starts
  where messages start. `AUTHOR` and `DATE` allow for a classic scrollbar.
- Left as they are, for the owner: the words of the column captions and the toolbar's
  captions; text glyphs (`×`, `⋯`, `↺ + −`) beside the drawn icons; Pull/Stash and
  Push/Pop looking alike without their captions; a covered sticky heading's button can
  hold the focus unseen.

## Asked by the owner after seeing it: a file opens in the main panel

The owner's words: "when file is opened, it has to be opened in main panel."

- **Where.** A file chosen in the changes lists or in a commit's changed files shows its
  diff in the centre pane, over the whole History section (search bar, heading line,
  working row and graph). The side panels stay as they are, so the next file is one
  press away and the chosen line stays marked.
- **The graph underneath** stays mounted at its size and keeps its scroll position and
  selection; it is inert while covered (no focus, no pointer). Closing the diff shows it
  as it was, with no reload and no re-layout.
- **The diff's bar** is a first bar like the others (30 px on `surface`, `line` under
  it): the file's path, then the sentence it has today (`Not staged: …`, `Staged: …`,
  `Compared with the first parent`, …), then `Close diff` at the right.
- **Closing.** The close button; Escape while the focus is in the diff and the editor
  did not use the key; choosing the chosen file again if that closes it today. Anything
  that already closes a diff (another commit selected, the file gone from the status)
  still does. `Search commits` (its key or the palette) closes an open diff first, since
  the search acts on the graph.
- **The bottom panel** no longer has a `Diff` member: the terminal and the operation log
  remain. With nothing chosen it shows only its strip, as the window without a
  repository always did; nothing starts a shell that the person did not ask for.
- **Unchanged:** which file is open is remembered per tab as today; staging by line and
  hunk; the words of every action; the timing mark the diff gate reads.
- My call, without the owner: the diff covers the search bar and heading line too, not
  only the rows. Cost: no search while a file is open (one key closes it).

## Asked by the owner after seeing it: hovering shows what the branch column hides

The owner's words, with a picture of a cut pill and `+1`: "mouse hover must display
everything hidden".

- **When.** The pointer rests on a row's part of the branch column and that row hides
  something there: a name cut with `…`, or a `+N` count. A row whose labels all fit
  shows nothing new.
- **What.** A card over that row, starting where the row's first pill starts: every
  label of the row in full, one pill per line, in the order and with the colours, shapes
  and tick the graph draws them with (the current branch's ticked pill first; `HEAD`
  left out when it is shown as the tick, as in the row). The first line sits on the row,
  so the cut pill seems to grow in place; the card may run over the graph and the
  message columns and stays inside the History section.
- **How long.** It appears after 120 ms on the row and goes at once when the pointer
  leaves the row's part of the column and the card, when the graph scrolls, on a key,
  on a press outside the card, and when a drag starts.
- **It can be used.** A press on a pill in the card does what a press on that pill drawn
  in the row does (it drags that reference when it may be dragged), so a label hidden
  behind `+N` can be reached. A secondary click on the card opens the row's menu, as on
  the row.
- **Speed.** This lifts, for this one listener, the rule that nothing listens to pointer
  movement while no button is down: the graph's scroller listens, does arithmetic only
  (a row index and a side of the column; no layout read, no allocation), does nothing
  while a button is down, and touches state only when the hovered row changes.
- Mouse only: every reference is in the left panel for the keyboard and for a screen
  reader, as before.
- My call, without the owner: only the branch column. A cut commit message is not shown
  on hover; the full message is in the commit's details.

## Asked by the owner after seeing it: a double-click on a branch checks it out

The owner's words: "double click on branch must checkout that branch if possible".

- **Where.** A local or remote branch's line in the left panel; its pill in the graph's
  branch column; its pill in the hover card.
- **What.** Exactly what `Switch to NAME` in that branch's menu does, through the same
  action: a local branch is switched to; a remote branch `origin/x` switches to `x`, or
  creates it tracking `origin/x`, as the menu's entry does. One step, one receipt, undoable.
- **"If possible."** On the current branch, nothing. While another write runs, the usual
  `… is still running` notice. If Git refuses (changes in the way), the usual notice with
  Git's reason; nothing else changes.
- **Not changed.** A single click (the left panel jumps to the branch's commit; the graph
  selects the row), a drag, the menus. A double-click on a tag, a stash, a commit row, the
  `HEAD` pill or a `+N` count does nothing new.
- My call, without the owner: tags are left out (checking out a tag detaches HEAD, which
  nobody should do by a slip of the finger); the menu has it.

## Asked by the owner after seeing it: the current branch is highlighted; the cursor is the arrow

The owner's words, with a picture of the left panel: "in the side menu branch, current active
branch is not highlighted. cursor should always be default one UNLESS its an input field".

- **The current branch's line in the left panel** is highlighted along its whole width: an
  accent tint behind it (`accent` at 15 %) and a 2 px `accent` bar on its left edge, drawn
  inside the line so nothing moves. Its name stays semibold in `fg`; the `HEAD` chip stays.
  The highlight is the line's resting state; hover, keyboard focus and the drop mark still
  show on top of it and stay tellable from it. With HEAD detached no branch is highlighted
  (the detached-HEAD line is not a branch). Both themes; text on the tint keeps 4.5:1.
- **The cursor** is the arrow everywhere: over buttons, lines, tabs, links, the graph, labels
  and any text that is not being typed into, and during a drag. The text cursor shows only
  where text is typed: text fields, text areas, the commit box, the filter, the palette's
  field, the conflict editor's editable side, and the terminal.
- My call, without the owner: a divider that resizes a panel or a column keeps its resize
  cursor. It is the only sign that the divider can be dragged, and it is what macOS itself
  shows on a split view.

## Asked by the owner after seeing it: the right-click menu knows where it is

The owner's words: "right click context menu has to be aware of where we click. it must never
bring up inspect element or reload. if there is nothing to click, there should be no context
menu".

- **The browser's own menu never shows** (the one with `Reload` and `Inspect Element`), anywhere
  in the window, in the development window and in the built app alike.
- **A right-click on a thing that has a menu opens that thing's menu, at the pointer.** Every
  thing whose menu can be opened today by a `⋯` button, a key or a right-click somewhere:
  a commit's row, a branch, tag or stash label in the graph and in the hover card, a line of the
  left panel (branch, remote branch, tag, stash), and whatever else the survey finds. The menu
  is the same one, with the same entries, as its other way in.
- **A right-click anywhere else does nothing**: empty space, headings, toolbars, bars, the diff,
  panels' backgrounds, a disabled thing. No menu, no selection change, no focus change.
- **Where the click lands decides**: a right-click on a branch label in a commit's row opens the
  label's menu, not the commit's; on the row beside the label, the commit's; on the working
  changes row, nothing unless it has a menu of its own.
- My call, without the owner: **text entry keeps the system's edit menu** (Cut, Copy, Paste) on a
  right-click: text fields, the commit box, the conflict editor's editable side, the terminal.
  Those are things to click. In the development window the system adds `Inspect Element` to
  that menu; the built app has no such entry.

# The interface

The interface is the React 19 and TypeScript code in `src/`, built by Vite, styled with Tailwind 4,
tested with Vitest. It runs in the window's webview and reaches the rest of the app only through the
commands, events and the terminal's channel of `src/ipc/bindings.ts` (see [layers.md](layers.md)).

## How `src/` is organised

| Path | What |
| --- | --- |
| `main.tsx` | entry: one settings read for the theme and the merge fast-forward and pull settings, the previews, the background fetch and merge listeners, then `Root` |
| `platform.ts` | the one place that knows the system (macOS, Windows, Linux), the one the interface was built for: `__MG_OS__`, compiled in by `vite.config.ts` from `buildOs.ts` (Tauri's `TAURI_ENV_PLATFORM`, else the building machine's `process.platform`; macOS under Vitest); the shortcut modifier (`modPressed`: ⌘ on macOS, Ctrl elsewhere), the key labels (`keyLabel`), and on Windows the guard on the web engine's reload, print, find and inspect keys |
| `Root.tsx` | marks the first frame and the first graph rows, then preloads the dialogs |
| `App.tsx` | the startup check screens, the tab bar, the session as the core answers it, the active tab's workspace |
| `ipc/` | the generated `bindings.ts`, `errors.ts` (`toCoreError`), `events.ts` (listen helpers by repository) |
| `features/` | one folder per subject |
| `styles/theme.css` | the one stylesheet: theme variables, base rules |
| `measure/` | what the measurement mode of the speed scripts reads from the page |
| `test/` | shared stand-ins for tests |
| `*.test.tsx` at the top | the tests of the top-level files: `App.test.tsx`, `App.renders.test.tsx`, `app.whole.test.tsx`, `main.test.tsx`, `Root.test.tsx`, `platform.test.ts`, `platform.whole.test.tsx`, `buildOs.test.ts` |

A feature folder holds its components, its store if it has one, its pure helpers and their tests
side by side. The folders are: `actions`, `changes`, `clipboard`, `commit`, `confirm`, `conflicts`,
`diff`, `drag`, `flow`, `ghost`, `github`, `graph`, `icons`, `layout`, `menu`, `notify`, `oplog`,
`palette`, `priority`, `pulls`, `rebase`, `refs`, `remotes`, `selection`, `settings`, `status`,
`steps`, `tabs`, `terminal`, `undo`, `working`, `worktrees`.

## The layout and its panels

`App.tsx` mounts only the active tab's `Workspace`, keyed by its id, so switching tabs unmounts the
old one. What must survive a switch lives in stores outside React (see
[state-and-events.md](state-and-events.md)).

`features/layout/Workspace.tsx` is one repository's window:

- references on the left (`refs/RefsPanel.tsx`);
- the commit graph in the centre, with its scope chips and search box above it
  ([graph.md](graph.md));
- on the right, the selected commit's details, a run's list, or, when no commit is selected, the
  working changes;
- along the bottom, the collapsible panel (`BottomPanel.tsx`) with the terminal or the operation
  log;
- above all of them, the toolbar and the banner of a stopped merge, rebase, cherry-pick or revert.

What runs is shown in one place, at the left end of the status bar (`status/RunningIndicator.tsx`,
drawn by `status/StatusBar.tsx` as its first item): the active tab's write in flight (the gate's
label) or its fetch, pull or push with Git's phase and percentage (`remotes/ops.ts`), a CSS
spinner (`mg-spinner` in `theme.css`, still under reduced motion), and Cancel (`Cancel`, then
`Cancelling…`). A run that ended cancelled says `…: cancelled.` for `ENDED_SHOWN_MS` (a clone adds
` Nothing was kept.`). Runs that are not the active tab's (a clone, another tab's write) are shown
too: one compact `+N` that opens a list upward, each with its Cancel; with nothing running in the
active tab and one run elsewhere, that one is shown directly. It follows every repository's gate
(`useRunningWrites` in `writeGate.ts`) and the remote operations (`useRemoteOps`); Cancel is
`cancelRunning` in `remotes/ops.ts`, the same call as the palette's.

The status bar is in the app's root, which a modal layer makes inert, so the indicator is a portal
in `document.body` marked `data-mg-above-layers`, fixed over the bar's left end at its height and a
fixed width (`w-96`); the bar keeps a place of that width in its line while something runs, so the
branch moves right and nothing else moves. A long label is cut with an ellipsis; Git's phase and
percentage after it are never cut. It speaks through one `role="status"` region of its own, there
only while something runs or its last words are out, at most once a second, and a second after the
region appears, so the first words are read; the bar itself is not a live region. The `+N` button
has `aria-expanded` and `aria-controls`; the first Escape closes its open list, even over a
dialog. Every layer keeps its box clear of the
bar (`CLEAR_OF_STATUS_BAR` in `layout/bars.ts`, the `Modal` scrim's bottom padding), the settings
screen ends above it (`bottom-6`), and menus are kept above it (`STATUS_BAR_PX` in `menu/Menu.tsx`),
so a press meant for them never lands on the indicator.

A file chosen on the right opens its diff in the centre, on a layer over the History section. The
graph stays mounted under it, inert, so it is as it was when the diff closes.

The side panes resize between `MIN_PANE` = 140 px and `MAX_PANE` = 560 px, by pointer or by arrow
keys on the divider. What the workspace shows (selection, scroll position, pane widths, search, open
diff) is kept per tab in `viewState.ts`, with defaults of 220 px left and 320 px right.

Each mount asks the core whether the folder is still there (`repo_gone`), and asks again once its
`RepoGone` listener is in place, so a folder that vanished in between is not missed. A gone
repository shows "This repository is no longer available." and withdraws every menu, dialog and
confirmation.

The bottom panel's members are listed once (`MEMBERS`). Each tab's xterm instance and scrollback
live in `terminal/XtermHost.tsx`, kept while the tab is open, so they keep processing output while
hidden; `terminal/sessions.ts` holds each tab's session id and queue of typed input. The operation
log is mounted only while shown.

## Dialogs, menus and layers

### Lazy dialogs

Dialogs opened rarely, and a few larger views, are each in a chunk of their own, out of the launch
bundle. Most are made with `lazyDialog` (`layout/lazyDialog.tsx`). Its users:

- `App.tsx`: the `New repository` and clone dialogs;
- `layout/WorkspaceDialogs.tsx`: the tab's 16 dialogs, among them push, upstream, pull request,
  the remote dialogs, the worktree dialogs, git flow, rebase and priority branches;
- `changes/ChangesPanel.tsx`: the conflict editor;
- `undo/undoRequests.tsx`: the undo dialog's view;
- `palette/Palette.tsx`: the command palette.

The settings dialog is a plain `React.lazy` chunk (`App.tsx`): it loads when first opened and is
not fetched in the background.

- `prefetchDialogs()` loads every `lazyDialog` in the background, one per idle callback, so a
  first open after that does not wait on its code. `Root.tsx` starts it after the first frame, once the first graph
  rows are shown or 3 seconds have passed (`PREFETCH_WAIT_MS`), whichever comes first.
- A dialog whose code is in renders at once and never suspends. One opened before its code is in
  shows when it arrives. Meanwhile it shows its `fallback`, if it gives one, else nothing.
- A load that fails is not kept; the next open tries again. A failed open is told once, with the
  dialog's own sentence if it gives one (`failed`), else "The dialog could not be loaded."
  (`DIALOG_NOT_LOADED`), and closes the dialog. A failed background load says nothing.
- The conflict editor gives the sentence "The editor could not be loaded."
- The command palette gives a `fallback`: opened before its code is in, it holds its layer at once,
  empty (`Waiting`). Everything behind it is inert, Escape or a second press of the palette key closes it, and other
  keys are dropped (keys still being composed are left alone): the palette's input starts empty when the code arrives. Closed while
  waiting, the code arriving later shows nothing.
- When the conflict editor opens over the graph while the focus is there, and its code is not in
  yet, it takes the focus when it arrives, unless the person has put the focus on something live
  meanwhile (`Workspace.tsx`).

The two large libraries load the same way, each behind one module that is their only door:
CodeMirror through `diff/editorChunk.ts` when an editor is first shown, xterm.js through
`terminal/xtermChunk.ts` when the terminal is first shown. Each lazy component is rendered only once
its code is in, so it never suspends: "React holds back revealing suspended content for up to 300 ms
after a fallback".

`scripts/check-bundle.sh` holds the initial bundle under 1,500,000 bytes.

A menu or dialog keeps the subject it was opened on. It is withdrawn (`withdrawn` in
`WorkspaceDialogs.tsx`) when a references read shows that subject gone, and with everything else
when the repository goes.

### The modal layers

`layout/layers.ts` is the one stack of modal layers: the credential prompt, the confirmation, and
the dialogs.

- The top layer is the open layer of the highest rank (prompt, then confirmation, then dialog);
  within a rank, the one opened last.
- Everything else in the page is inert while a layer is open. An element marked
  `data-mg-above-layers` (the status bar's running indicator, whose Cancel must stay reachable,
  and the notification cards) is left alone. Every layer keeps its box clear of the status bar
  (`CLEAR_OF_STATUS_BAR`).
- Keys are handled at document level, in the capture phase, while a layer is open, so Escape and
  the Tab trap work even with focus fallen to the page. A capture listener on the window sees a
  key before the layer stack does (`drag/drag.ts`, `graph/hoverCard.tsx`, `graph/sweep.ts`). So
  does a capture listener on the document added before the first layer opened: the notification
  popover and the inbox listen so (`notify/Popover.tsx`, `notify/Inbox.tsx`), though each closes
  when a layer opens.
- When a layer closes, focus goes back to what had it when the layer opened, if that is still in
  the page and not inert. A layer may forbid returning focus into a text field (the credential
  prompt, closed without the person's answer).
- A layer is armed `ARMING_MS` = 400 ms after it comes on top. The layers that check it (the
  confirmation's danger action, the credential prompt's Send, the pull request merge dialog, the
  reset dialog's `Reset hard`) do nothing before then, "so a key or click meant for something
  else never acts on it". Other dialogs, those with a danger button among them, do not check it.

`confirm/confirm.ts` is the one confirmation the destructive actions ask for, among them discard,
force delete of an unmerged branch, stash drop and force push. The hard reset is asked in the
reset dialog (`refs/ResetDialog.tsx`), which says what happens to the work first. Closing a tab that would
lose something, dropping an undo step, the conflict editor, the finish of a conflicted operation
(`conflicts/finish.ts`) and the rebase dialog ask through it too. `confirm` resolves `true` only
when the person chooses the action.

- Confirmations show one at a time, in the order asked; the open one says how many are waiting.
- One whose subject went (its panel closed, its repository went away, its file changed) is
  withdrawn by aborting its `signal`: it leaves the queue, or closes if open, and settles `false`.
  Once withdrawn it can no longer be answered, not even by a press already on its way.
- The same confirmation (same title, body and action) asked again while it waits or is open is not
  queued twice: the second settles `false` at once, and the first stands.
- Nothing is shown unless a `<ConfirmDialog />` is mounted; the app mounts one.

### Menus

`menu/Menu.tsx` is a context menu at a point, mounted when opened and unmounted when closed.

- Focus moves to its first enabled item. Up and Down (wrapping), Home and End move between items,
  and the pointer moving onto an enabled item gives it the focus. Enter or Space chooses one.
- Escape, Tab, a press outside, scrolling or the wheel outside it, losing the window, or a modal
  layer coming up closes it. Focus then returns to what had it, if that is still there.
- A press on the button that toggles a menu (marked `MENU_TOGGLE`) is not a press outside its own
  menu.
- Items run what they were built with when the menu opened: the menu never rebuilds its subject
  from a newer list.

Every action is defined once (`actions/types.ts`, `Action`): the menus, the toolbar, the conflict
banner, the tab bar, the running indicator and the palette all build from these definitions, "so their
wording, availability, danger mark and what runs cannot disagree". An action may carry a `GhostAsk`:
the forecast shown while it is about to be chosen (`ghost/ghostStore.ts`).

`menu/contextGuard.ts` is the window's one guard on the right button.

- The webview's own menu (Reload, Inspect Element) never shows. A right-click gets the system's
  edit menu only in text entry (`TEXT_ENTRY`) and in the terminal; everywhere else its
  `contextmenu` is cancelled, whether or not a component opens a menu of its own there.
- Outside text entry a secondary press, and on macOS a Control-press (which macOS turns into a
  right-click; `secondaryPress`), has its `mousedown` default cancelled, so it does not move the
  focus. On macOS a Control-click's `click` and `dblclick` are stopped too, and so is the
  `dblclick` of a click series a secondary or Control-press began, until the next plain primary
  press that starts a new series. On Windows and Linux a Control-click is a plain click with
  Control.

`selection/guard.ts` is the one guard on text selection. One `selectstart` listener cancels every
selection that does not start in text entry, a CodeMirror view (`.cm-editor`), the terminal
(`.xterm`), or text marked `select-text`. Select All with no field focused starts on the page
itself, so it is cancelled too.

### The palette

`palette/Palette.tsx` is the command palette (⌘K, Ctrl+K on Windows and Linux, or the tab bar's button). It ranks every action,
reference, changed file, repository and loaded commit from what the interface already holds, as the
person types.

- It is mounted by the app, so it works with no repository open. It acts on the workspace shown when
  it opened and closes when that workspace's context changes: another tab, the tab closed, the
  repository gone (`palette/store.ts`). Opened before the active tab's workspace is shown, the
  arrival of that workspace's context is no change: the palette then acts on it.
- It shows at most `PER_SECTION` = 8 rows per section and `IN_ALL` = 50 in all
  (`palette/sections.ts`). A query longer than `MAX_QUERY` = 64 code points matches nothing
  (`palette/match.ts`).
- Commits are searched in the core, for queries of three characters or more
  (`palette/commitSearch.ts`, see [graph.md](graph.md)).
- `palette/match.budget.test.ts` holds ranking 10,000 references and 5,000 files to `BUDGET_MS` = 8
  ms.

### Drag and drop

`drag/drag.ts` drags a branch, a tag, a commit or a run of commits onto the working row or a local
branch's name (a local branch also onto a remote branch's, to push it there).

- It uses pointer events and pointer capture, not HTML drag and drop, so the window's own file drop
  stays as it is.
- A press becomes a drag at 4 px of movement. Nothing listens for pointer movement before a press
  nor after it ends.
- Over the working row or the current branch's name, the ghost of the pair's first action that is
  not disabled shows; over anything else it is cleared. A drop on a target opens the drop menu; a
  drop never runs anything by itself.

## Writing through the gate

Every part of the interface that changes an open repository sends its command through the
repository's write gate (`layout/writeGate.ts`):

- `runWrite` refuses a second write of the same repository while one runs, resolving `null` and
  sending nothing. Two writes of one repository are never in flight at once from the interface.
- `useWriteInFlight` gives every component the running write's label, so they disable their write
  actions. The disabled reason reads `Wait for “…” to finish` (`busyText` in `actions/types.ts`).
  `useRunningWrites` gives every repository's, for the status bar's running indicator.
- Every write gets a fresh operation id (`crypto.randomUUID`). A write whose command takes it can
  be asked to stop (`cancelWrite` sends `op_cancel`). The core stops it only while it waits for the
  write turn or runs a Git command: dropping an undo step (`undo_drop` in `commands/steps.rs`)
  runs no Git command, so once it has the turn Cancel stops nothing and the drop ends as it would
  have. Cancel is not a write and stays available.
- Three creations have no gate because no tab exists for them yet: the clone (`remotes/ops.ts`,
  through `track`), `git init` (`New repository`'s `Local only`, which calls `repoInitDialog`
  directly, `initLocal` in `App.tsx`) and `On GitHub`'s create from a folder
  (`github/NewRepositoryDialog.tsx`, which calls `githubCreate` itself). The clone and the create
  carry an operation id and can be cancelled with `op_cancel`; `repoInitDialog` takes none.
- A chain that must not be split (the steps of a git flow finish) takes one hold of the gate
  (`holdWrites`) for all its writes.
- The gate lives outside React, keyed by repository, so it holds across a tab switch. It has no
  path that forgets a repository: a closed repository's entry stays for the rest of the run, and
  no later tab gets its `RepoId`.

`layout/gatedWrite.ts` adds the reporting callers need. It is the way the interface writes; the one
caller of `runWrite` that reports by itself is the pull request create (`pulls/create.ts`):

- Refused because another write runs: nothing is sent and nothing is queued, and one information
  notice says `Wait for “…” to finish.` (`notifyBusy`), the words of the disabled controls. Controls
  are disabled while a write runs; this notice is what a route with no control gets (a shortcut, a
  double click, a step of a chain). The same write again (a fast double click) is refused with no
  notice. Cmd+Z, the operation log's Undo and the palette's Undo ask for the undo dialog
  (`requestUndo`); while a write runs the dialog's listener opens nothing, asks for no plan and
  gives the same notice (`undo/undoRequests.tsx`). A double click that would switch does the same
  (`switchOnDoubleClick`). A confirmation whose action writes to a repository names it (`repoId` in
  `confirm/confirm.ts`): its action waits, disabled with the reason, while another write of that
  repository runs. `Force push…` on a refused push's card asks nothing while one runs, and the
  card goes only when the forced push is sent (`remotes/push.ts`).
- Failed: the core's error is shown, unless the caller handles it. A cancellation is a result, not a
  failure, and is not shown.
- In every case the status is read again afterwards, unless the caller passes `refresh: false`
  and reads it itself (`ChangesPanel.tsx`, `UndoDialog.tsx`, `actions/repoActions.ts`).

Menus reach it as `write(bench, label, call, handled)` in `refs/actions.ts`. Fetch, pull and push go
through the same gate (`remotes/ops.ts`): a fetch holds the core's write queue for its whole run, so
the gate makes that wait visible instead of letting another write queue behind it.

The core keeps its own queue per repository; the gate is what keeps the interface honest about it.
How writes run in the core is in [writes.md](writes.md); how they are undone is in
[undo.md](undo.md).

## Showing repository text

Text from Git, a remote or a hook can hold anything. Two functions in `oplog/text.ts` make it safe
to show:

- `visibleText(text)`: control characters (except line breaks and tabs), every bidirectional mark,
  embedding, override and isolate, zero-width and invisible format characters, and the Unicode line
  and paragraph separators become a visible `[U+XXXX]`. A carriage return becomes a line break. Used
  for multi-line text: messages, Git's output.
- `oneLine(text)`: as `visibleText`, and line breaks and tabs are shown as code points too, so a
  name can never add lines to the sentence around it. Used for every name put in a sentence: a
  branch, a path, a remote, a label.

All repository text is rendered as React text or drawn with `fillText` on the canvas, never as
markup. The reasons are in [security.md](security.md).

## Styles and themes

`styles/theme.css` is the one stylesheet.

- Tailwind's colour palette is cleared (`--color-*: initial`). Every colour utility reads a
  `--mg-*` variable set per theme: "Only GitPerseus's own colours exist".
- The two themes are `:root[data-theme="light"]` and `:root[data-theme="dark"]`. `data-theme` on
  `<html>` is the one switch; the stylesheet, the graph, the diff editor and the terminal read it.
- The graph's lane colours are `--mg-lane-0` to `--mg-lane-7`.
- `text-sm` is the interface's 13 px on a 20 px line.

`settings/theme.ts` holds the choice: Light, Dark, or System (which follows the system live). The
choice lives in the core's settings; `chooseTheme` applies a new one only once the core has saved
it. Before the first paint, `public/theme-boot.js` sets `data-theme` from the system colour scheme,
as a classic script in `<head>` ("the content security policy allows no inline script"). The core
gave the window the saved theme's appearance at launch, so that scheme is already right.

## Tests and stand-ins

`npm test` runs Vitest. `vite.config.ts` splits the test files into two projects:

- `node`: files listed in `nodeTests`, which touch no DOM and import nothing that does or that
  branches on whether a `document` or `window` exists. "A file goes here only when its whole import
  chain was read."
- `dom`: every other test file, under jsdom.

The shared stand-ins are in `src/test/`:

- `bindings.ts` stands in for `src/ipc/bindings.ts` in tests that mount the whole app. Every command
  the generated bindings declare is a `vi.fn`, its name read from the bindings file itself, so a new
  command needs no edit here. `resetBindings()` gives each a quiet answer (an empty session, an
  unborn repository, no status, no prompts); every event can be listened to, and `emit` sends one
  to its listeners.
- `clock.ts` (`passArming`) moves the clock past the arming delay of the dialogs shown. Only `Date`
  is faked; timers keep running.
- `headOid.ts` answers a stand-in `commands.headOid` from what the stand-in `refsList` is set to
  answer, without calling it, so the two reads never disagree in a test. An answer set with a
  `…Once` variant is not seen.

Performance tests measure only when asked: `PERSEUS_PERF=1` turns on the timing of
`graph/draw.perf.test.ts` and `graph/remoteMarks.perf.test.ts`. Their other checks always run. A
frame drawn again over the same rows draws the same texts. With remote marks, a frame makes no
`Path2D` after the first and works out no marks; with 1,000 rows of labels in view, a frame, the
hit test and the hidden count allocate no map, set or array and work out no marks.

How to run the whole check is in [../develop/index.md](../develop/index.md).

## Rules a change must keep

- Every write to an open repository goes through the repository's write gate: `gatedWrite`, or
  `runWrite` for a caller that reports itself (today `pulls/create.ts`). Only the clone, `git init`
  and `On GitHub`'s create, which come before a tab, go without it.
- After a write the interface reads the real state; it predicts nothing but the status store's early
  move.
- A name from a repository put in a sentence goes through `oneLine`; every multi-line text through
  `visibleText`, with each name inside it through `oneLine`. This is a rule for new code. The code
  keeps it in the places checked (menu labels, the close question, the Cancel button's label, the
  busy notice, the notices of the drop menu's two-step entries, the dropped-tab notice and the
  recent list, the tab bar, the working changes, the diff, the conflict banner and editor, the
  commit details and a selected run's details, the graph's rows, pills, hover card and spoken
  summary, the worktrees' tips, the git flow form's note, the start and finish dialogs' sentences,
  and the push notices); not every place in the interface has been traced. The graph cleans where
  a text is made or remembered, not per frame: among them `labelText`, `TextFitter.fit` and
  `currentBranch` in `graph/draw.ts`, and the ghost's pill text in `ghost/ghostText.ts`. An error's
  `message` arrives one line already: when it is serialized the core writes it through `one_line`,
  which escapes the same set `oneLine` marks
  ([security.md](security.md#text-from-git-or-a-repository-on-screen)); its `detail` does not, and
  keeps its line breaks. No repository text is rendered as markup.
- A rarely used dialog is a lazy dialog. CodeMirror and xterm.js are imported only behind their
  chunk modules. The initial bundle stays under the limit `scripts/check-bundle.sh` checks.
- Every colour comes from a theme variable.
- State that must survive a tab switch lives in a store outside React, keyed by repository. It is
  forgotten in `forgetTab` when the tab closes, or drops its own entry when its last listener leaves
  (status, ghost). The write gate keeps a closed repository's entry; the list of stores and what
  `forgetTab` drops is in [state-and-events.md](state-and-events.md).
- An action is defined once and every surface builds from it.

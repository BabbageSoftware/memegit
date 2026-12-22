# Command palette and timing receipts — design

Date: 2026-12-22. Builds on `2026-12-21-memegit-design.md` (phase 1). First of the
owner's five design ideas; the others (undo timeline, graph scope chips, working-changes
row with drag and ghost preview) get their own designs later, in that order.

## Intent

memegit's reason to exist is that it is quick. Today nothing on screen says so, and
most actions hide in context menus that need a mouse. Two additions fix that:

- **Command palette (Cmd+K):** one keyboard surface for every action, branch, tag,
  stash, changed file, repository and loaded commit. Each action row shows the Git
  command it will run.
- **Timing receipts:** a one-line status bar that prints the last Git command and how
  long it took (`git add --all · 24 ms`), linked to its operation-log entry.

Together they make speed and keyboard reach the app's identity: a ledger look, mono
figures on the paper palette.

## Goals

- Every action that a menu, toolbar or panel button offers today can be run from the
  palette without the mouse.
- Opening the palette and typing in it never waits on the core: it lists what the
  interface already holds. The one exception is commit search, which is the core's
  existing search, asked after a typing pause.
- A menu and the palette can never disagree about an action's label, availability,
  confirmation or effect: both are built from one definition.
- The Git command shown on an action row is the command the core will run, by
  construction and by test, not a hand-kept copy.
- The receipt shows the real command and the real duration from the operation log.
- All phase-1 performance gates still pass (launch, first rows, scroll, diff, stage,
  idle memory, bundle size).

## Non-goals

- User-defined commands, rebindable shortcuts, a shortcut for every action. Cmd+K is
  the only new app-wide shortcut.
- Receipts for in-process reads (status, diff, graph); only Git commands the app runs
  are logged today, and that does not change.
- A history in the status bar. The operation log is the history.
- Per-file stage/unstage/discard from the palette (the changes panel keeps those).
- Hunk and line staging from the palette.

## Anti-goals

- A palette that lags behind typing, or that reads from the core on every keystroke.
- A second list of actions that drifts from the menus.
- A Git command on a row that is not what runs.
- A status bar that announces every command to a screen reader, or that moves layout
  when its text changes.

## Constraints

- The interface re-reads from the core and does not predict results (one approved
  exception: whole-file stage/unstage rows). The palette changes nothing here: it calls
  the same action functions the menus call.
- Integers crossing the bridge are `u32`/`i64`/`f32`. `src/ipc/bindings.ts` is generated.
- Interface calls follow `commands.x().then(use, e => report(toCoreError(e)))`.
- Text from a repository (branch names, paths, commit summaries, commands) is shown
  through the existing bounding and neutralising helpers (`visibleText` and friends).
- No new npm or cargo dependency. The fuzzy matcher is written here.
- Colours come from the existing tokens in `src/styles/theme.css`; both themes meet
  WCAG AA contrast.
- The palette is in the initial bundle (it must open at once); the initial bundle stays
  under the existing 1,500,000-byte limit.

## Approaches

**Where actions are defined**

1. *One action list that menus and the palette both read* (chosen). Each action is
   defined once: its label, what it needs (nothing, a reference, a commit), when it is
   available, whether it is dangerous, the function that runs it, and which Git command
   it previews. `CommitMenu`, `RefMenu`, the toolbar and the palette build their items
   from it. Cost: a refactor of the existing menus before the palette exists. Gain: no
   drift, and the palette gets confirmations, busy-disabling and wording for free.
2. *A palette with its own list calling the same functions.* Quicker to build; labels,
   availability rules and danger flags are then written twice and drift.
3. *The macOS application menu with its Help search.* No custom surface, but it cannot
   list branches, files or commits, cannot show the Git command, and is not portable.

**Where the Git command text comes from**

1. *The core owns it* (chosen). The core module that builds each command's arguments
   also states its preview template (for example `git merge --no-edit --end-of-options
   <branch>`), a
   command hands the templates to the interface, and a core test per write operation
   checks the command that really ran against its template. Cost: a table and tests in
   the core. Gain: the row cannot lie.
2. *Strings in the interface.* No core work; nothing ties them to what runs.

**What a receipt shows**

1. *Git command time from the operation log* (chosen by the owner). Already recorded,
   exact, no added cost.
2. *Click-to-screen time.* The figure a person feels, but every action would need
   timing through to the paint.

## The palette

### Opening and closing

- Cmd+K opens it from anywhere in the window, including from the terminal (the terminal
  already lets Cmd-key presses through). It opens only when no dialog, confirmation or
  prompt is open; otherwise the key does nothing.
- A `⌘K` button in the tab bar opens it too, so it can be found.
- It is a dialog-rank layer (`Modal`): focus goes to its input, Tab stays inside, Esc
  closes it and focus returns to where it was.
- Cmd+K again closes it, from step one or step two, the same way as Esc in step one:
  focus returns to where it was. A held key's repeats neither open nor close it.
  (Amended after the final review, by the owner's ruling.)
- With no repository open it lists only what makes sense then: open, new, clone,
  recent repositories, settings.

### What it lists

Sections, in this order, each with a heading; empty sections are not shown:

1. **Actions** — every action available now (see the action list below).
2. **Branches and tags** — local branches, remote branches, tags, stashes.
3. **Changed files** — staged and unstaged files of the status.
4. **Repositories** — open tabs, then recent repositories.
5. **Commits** — matches of the core's search over the loaded commits.

Sources, all already held by the interface: references from the workspace's cached
reference list, files from the status store, tabs and recents from the app's session
state. Opening the palette makes no request to the core.

Commits come from the existing `graph_search` after the existing 150 ms typing pause,
for queries of 3 characters or more, at most 8 rows. An answer from an older graph
generation or for an older query is dropped. When the graph is truncated the section
heading says so, with the existing wording ("in the newest N commits").

At most 8 rows per section are shown and at most 50 in all; the rest are reached by
typing. With an empty query: actions first, in a fixed useful order (fetch, pull, push,
commit, new branch, stash, then the rest), then the other sections.

### Matching

A subsequence match, case-insensitive, scored so that matches at the start of a word
and consecutive characters rank higher; ties keep the section's natural order. Matched
characters are marked in the row. It runs synchronously on each keystroke over the data
in memory. It must stay well inside one frame for 10,000 references plus 5,000 files;
the plan sets and tests a budget.

### Rows and keys

- Up/Down move, Home/End jump, Enter runs the row's default, Esc closes.
- **Action row:** label on the left; on the right, in mono, the Git command it will
  run, with placeholders for what is not chosen yet (`git rebase --end-of-options
  <branch>`). A dangerous
  action is marked as in the menus. An unavailable action is listed disabled with the
  reason the menu gives (for example while another write runs).
- **Action that needs a reference** (merge, rebase, switch, delete, rename, new branch
  from, check out a tag, stash apply/pop/drop): Enter opens step two, the same list
  filtered to the references that action accepts; Enter there runs it. Backspace in an
  empty input, or Esc, goes back to step one.
- **Action that needs a commit** (cherry-pick, revert, the three resets, check out,
  new branch here): listed only while a commit is selected in the graph, acting on it,
  with its short id in the label, exactly as the commit menu words it.
- **Branch row:** Enter switches to it (a local branch that is not current; a remote
  branch as the menu's "Switch to" does). **Tag row:** Enter reveals its commit in the
  graph. **Stash row:** Enter opens its actions.
- On any reference row, Tab opens step two with that reference's actions: the same
  items its context menu has.
- **File row:** Enter shows that file's diff, as clicking it in the changes panel does.
- **Repository row:** Enter activates the tab or opens the recent repository.
- **Commit row:** Enter reveals and selects it in the graph.
- Confirmations stay exactly as they are: an action that confirms today confirms from
  the palette too. The palette closes first, then the confirmation opens.

### The action list

Everything the interface offers today, defined once and used by the menus, the toolbar
and the palette:

- Remote: fetch, pull, push (with its force-push offer on rejection).
- Branches: new branch (at HEAD, from a reference, at the selected commit), switch,
  rename, delete (with its force offer), merge into current, rebase current onto.
- Tags: check out.
- Stashes: stash changes, apply, pop, drop.
- Commits (selected commit): cherry-pick, revert, reset soft / mixed / hard, check out.
- Working changes: stage all, unstage all, commit (moves focus to the message box),
  amend last commit (turns Amend on, never off, and moves focus there; the checkbox
  itself still toggles. Amended after the final review: a row that says "amend" must
  not untick it).
- An operation in progress: continue, skip, abort.
- A running write: cancel.
- Repositories: open, new, clone, close this tab.
- View: settings; show diff / terminal / operation log; collapse or expand the bottom
  panel; focus commit search; back to working changes.

Menus keep their look and behaviour; only where their items come from changes.

### Git command previews

- The core states, next to each write operation, the template of the command it runs:
  literal words as they are passed, placeholders in angle brackets for arguments
  (`<branch>`, `<commit>`, `<message>`, `<paths>`). An operation that runs several
  commands states the one that does the work.
- One read command returns the templates, keyed by an operation name that the generated
  bindings type; the interface asks once at start and keeps them.
- A core test for each write operation runs it against a test repository and checks the
  logged command against the template (literal words equal, each placeholder matching
  one or more arguments). A new write operation without a template fails a test.
- Actions that run no Git command (view actions, opening a repository through the
  system dialog) show nothing on the right.

### Accessibility

The combobox pattern: the input is `role="combobox"` controlling a `listbox`, the
active row is `aria-activedescendant`, sections are labelled groups, the count of
results is announced politely when it changes after a pause. Step two announces its
title ("Merge into main: choose a branch"). Everything is reachable by keyboard; the
`⌘K` button has an accessible name and `aria-keyshortcuts`.

## The status bar

- One line, `h-6`, the last child of the window's column, below the bottom panel,
  always present (also with no repository open). Its height never changes.
- **Left:** the active repository's current branch with its ahead and behind counts
  against its upstream (`main ↑2 ↓0`), from the reference list the app already reads;
  a detached HEAD or an unborn branch as the header words it; nothing when no
  repository is open. No upstream: the branch name alone.
- **Right:** the receipt of the newest entry of the operation log that is a Git
  command: the command in mono, then ` · `, then the status text the operation log
  already uses (`24 ms`, `exit 1`, `did not finish`). A failed command is in the danger
  colour. The pseudo-entry for reading the login shell's environment is not a receipt.
  Before the first command there is no receipt.
- A long command is cut in the middle with an ellipsis so the start and the duration
  stay visible; the full text is the button's title.
- The receipt is a button: it opens that entry in the operation log (the existing
  `showLogEntry`). Accessible name: "Last command: … , 24 ms. Show in the operation
  log."
- It is not a live region: commands are not announced.
- It keeps only the newest entry, heard from the existing `OpLogAdded` event; it does
  not hold the log.
- The progress toast, which sits in the bottom-right corner, moves up so it does not
  cover the bar.

```
┌──────────────────────────────────────────────────┐
│ > reb                                            │
│ ACTIONS                                          │
│  Rebase main onto…              git rebase <branch>│
│  Continue the rebase       git rebase --continue │
│ BRANCHES AND TAGS                                │
│  feature/rebase-ui                               │
└──────────────────────────────────────────────────┘
 main ↑2 ↓0                     git add --all … · 24 ms
```

## Checks

- Unit and component tests for the matcher, the action list (each menu's items before
  and after the refactor are the same), the palette's keys and steps, the status bar.
- A whole-App test: Cmd+K, type, Enter runs the action through the bindings mock.
- Core tests for the preview templates, as above.
- After the work is merged the controller re-runs every measure script and the bench
  gates. The plan adds a matcher budget test.
- Smoke checklist: a new `docs/smoke/milestone-7.md` (palette from the terminal, with a
  dialog open, VoiceOver reading of the list and of step two, the receipt after a
  failed command, the toast above the bar).

## Left to the builder

- File and module layout of the action list, and the exact shape of an action.
- How step two is represented.
- How the changes panel exposes "show this file's diff" and the commit box exposes
  focus and the amend toggle to an action.
- The scoring weights of the matcher and the exact budget number.
- How a matched commit's summary is fetched for its row (existing row pages, or a
  small addition to the search answer).
- The exact colours within the tokens.

## Settled after the builder check

These are the controller's calls on the questions a builder raised.

1. **A template is the logged command with its variable arguments replaced.** It holds
   every literal word the core passes, safety flags included (`git switch --no-guess
   --end-of-options <branch>`, `git add --all --pathspec-from-file=- --pathspec-file-nul
   --`), so the row, the receipt and the operation log all show the same text. The test
   compares word by word against the logged command: literal words equal, each
   placeholder matching one or more arguments. Nothing is stripped. A long preview is
   cut at its end in the row; the full text is the row's title.
   **1a.** On one line (an action row, the receipt) the `-c <pair>` options that
   directly follow `git` are folded into a single `-c …`, so the verb stays in sight
   (`git -c … fetch --all --prune --progress`). Titles, accessible names and the
   operation log keep the full command.
2. **One template per variant, not per operation.** Where the core chooses between
   commands (switch to a local branch or create a tracking branch; create a branch with
   or without switching; reset soft, mixed, hard; push with or without a lease; the
   continue, skip and abort of each operation kind), each variant has its own key and
   template. An action names the variant from what is known when its row is drawn: in
   step one the variant of its usual target, in step two the variant of the row's
   target.
3. **"Cannot disagree" covers** the label, availability (including the reason shown
   while a write runs), the danger mark, the confirmation and the function that runs,
   with the follow-up offers that function already makes (force push, force delete).
   The order of items and the separators stay each menu's own. The refactor's test
   fixes each menu's rendered items (label, disabled, title, danger) for a set of
   targets before the change and requires the same after.
4. **Cmd+K opens the palette only when the layer stack is empty, and closes it when
   the palette is the top layer.** With any other layer on top (a confirmation the
   palette's row opened, a dialog) it does nothing. The palette's own layer key hook
   takes the key, so the window's listener never sees it; a held key's repeats do
   nothing. (Amended after the final review: the closing half is the owner's ruling.)
   An open context menu closes as it already does when a layer opens. The palette is a `dialog`-rank
   layer; no new rank unless the builder shows one is needed. Running a row closes the
   palette first, then runs the action; if that opens a confirmation or a dialog and
   the person cancels it, focus returns to where it was before the palette opened.
   This has a test.
5. **The palette is mounted by the app, not by a workspace,** so it works with no
   repository open. The active workspace provides its context while it is mounted: its
   workbench, cached references, status, selected commit, graph handle. The selected
   commit lives where it lives today; nothing about how long it is kept changes.
6. **Commit rows may get their summaries either way:** existing row pages asked per
   match (at most 8), or a new core read that returns rows for given indices of one
   generation. The meaning of existing fields of the search answer does not change.
7. **Stash and tag actions use the same cached reference list and the same functions
   as the menus;** a stale stash index meets the existing guard (the stash's id) and
   the existing error notice.
8. **The status bar's branch and counts update live** from the same read that feeds
   the header's branch today (re-read on a reference change); one read feeds both.
9. **A receipt is an entry whose command starts with `git `.** Anything else in the
   log (the login-shell environment entry) is not a receipt.
10. The smoke checklist is `docs/smoke/milestone-7.md`; 1 to 6 exist.

## Calls made without asking

The owner approved the sketch and said to decide the rest. These are the controller's
calls: Tab on a reference row opens its actions; commit actions need a selected commit;
the palette opens only when no other layer is open; the core owns the preview
templates; the status bar's left side shows the branch with ahead and behind counts;
per-file actions stay out of the palette.

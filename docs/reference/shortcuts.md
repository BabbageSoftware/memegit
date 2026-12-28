# Keyboard shortcuts

The keys GitPerseus handles, by where they work. Keys are written as macOS shows them: ⌘ Command,
⇧ Shift, ⌥ Option, ⌃ Control, ↩ Return, ⎋ Esc, ⇥ Tab, ⌫ Delete (the key above Return),
⌦ Forward Delete (fn-⌫ on a laptop keyboard). Home, End, Page Up and Page Down are fn-←,
fn-→, fn-↑ and fn-↓ on a laptop keyboard.

The interface knows the system it was built for (`src/platform.ts`). Where a key differs,
a table has a column per system: **macOS**, and **Windows and Linux**, written as those systems
write keys (Ctrl, Shift, Alt, Enter, Esc). Elsewhere a key written with ⌘ is the same key with
Ctrl on Windows and Linux, and the other keys (arrows, ↩, ⎋, ⇥) are the same on all three.
GitPerseus is not released for Windows or Linux yet; these columns say what the interface does
there.

Three rules decide who gets a key:

- **An open layer takes keys first.** A dialog, confirmation, prompt or the palette is a layer
  (`layout/layers.ts`). While one is open, a key aimed at something under it goes nowhere,
  ⎋ is the top layer's, and ⇥ and ⇧⇥ move between its controls and wrap around inside it.
  ⎋ closes most layers; the ones that differ are under [Dialogs](#dialogs).
  A key that belongs to an input method's composition (Japanese, Chinese, …) is the input
  method's: ⎋ then cancels the composition, not the dialog.
- **Text being edited keeps its keys.** In a text field, the commit message and the conflict
  editor, ⌘Z (Ctrl+Z on Windows and Linux) is the field's own. In the terminal ⌘Z does
  nothing; on Windows and Linux Ctrl+Z is the shell's.
- **The terminal gets every key without ⌘** on macOS, and every key but four Ctrl+Shift chords
  on Windows and Linux (below).

## Anywhere in the window

| macOS | Windows and Linux | What it does | When it does nothing |
| --- | --- | --- | --- |
| ⌘K | Ctrl+K (Ctrl+Shift+K in the terminal) | Opens the command palette. | while a dialog, confirmation or prompt is open; on a held key's repeats; during an input method's composition; with ⌥ (Alt) held; on macOS with ⌃ held, elsewhere with the Windows or Super key held |
| ⌘Z | Ctrl+Z | Opens the undo dialog for the newest step of the active repository ([../user/undo.md](../user/undo.md)). | in a text field, the commit message, a diff or the conflict editor, the terminal or a menu; while any layer is open; on repeats; during composition; with no repository open; with ⇧ (Shift) or ⌥ (Alt) held; on macOS with ⌃ held, elsewhere with the Windows or Super key held |

⇧⌘Z (Ctrl+Shift+Z) redoes nothing in GitPerseus (`undo/shortcut.ts`). On macOS ⌃K and ⌃Z open
nothing; on Windows and Linux the Windows (Super) key with K or Z opens nothing.

On Windows the web engine's own keys do nothing: F5, Ctrl+R and Ctrl+Shift+R (reload),
Ctrl+P (print), Ctrl+F and Ctrl+G (find), Ctrl+Shift+I (the inspector). Their default is
cancelled before anything else hears them, so the terminal still sends them to the shell
(`installBrowserKeyGuard` in `src/platform.ts`).

## The menu bar

The menu bar exists on macOS only. On Windows and Linux the window has no menu: Alt+F4 (the
system's) closes it, and nothing takes the place of the Edit menu's items but the web
engine's own keys in text (Ctrl+X, Ctrl+C, Ctrl+V, Ctrl+A) and the terminal's copy and paste
keys (below).

The app defines no menu of its own; the window has Tauri's default macOS menu
(`tauri::menu::Menu::default`, `tauri` 2.13.1 with `muda` 0.22.3). Its items with keys:

| Menu | Item | Keys |
| --- | --- | --- |
| GitPerseus | Hide GitPerseus | ⌘H |
| GitPerseus | Hide Others | ⌥⌘H |
| GitPerseus | Quit GitPerseus | ⌘Q |
| File | Close Window | ⌘W |
| Window | Close Window | ⌘W |
| Edit | Undo | ⌘Z |
| Edit | Redo | ⇧⌘Z |
| Edit | Cut, Copy, Paste, Select All | ⌘X, ⌘C, ⌘V, ⌘A |
| View | Toggle Full Screen | ⌃⌘F |
| Window | Minimize | ⌘M |

The Window menu's Zoom, the About item and Services have no keys. The Help menu is empty.

The Edit menu's Undo and Redo are the system's text undo, not GitPerseus's step undo. Both the
Edit menu and GitPerseus's step undo use ⌘Z. Which of the two receives ⌘Z first when no text
field has the focus is decided by macOS and the web view, not by GitPerseus's code, and has not
been confirmed. If the menu takes it, ⌘Z outside a text field may not open the undo dialog.

## Tabs

With focus on a tab in the tab bar (`tabs/TabBar.tsx`):

| Keys | What it does |
| --- | --- |
| ← → | Moves to the tab on that side, coming round past either end, and shows it. |
| Home, End | Moves to the first or the last tab and shows it. |
| ↩, Space | Shows the focused tab (the tab is a button). |
| ⌦ | Closes the focused tab. The handler listens for the key named `Delete`, which macOS gives to Forward Delete; ⌫ does not close a tab. |

The tab bar's **⌘K** button (**Ctrl+K** on Windows and Linux) opens the palette, as the key does.

## The command palette

With the palette open (`palette/Palette.tsx`):

| Keys | What it does |
| --- | --- |
| ↑ ↓ | Moves to the result above or below. |
| Home, End | Moves to the first or the last result. |
| ↩ | Runs the result. A held ↩'s repeats run nothing. |
| ⇥ | On a branch or a tag, in the first list: opens its menu as a second list. |
| ⌫ | In the second list, with the field empty: back to the first list. |
| ⎋ | In the second list: back to the first; otherwise closes the palette. |
| ⌘K (Ctrl+K on Windows and Linux) | Closes the palette. |

What ↩ does for each kind of result is on
[../user/command-palette.md](../user/command-palette.md#what-enter-does).

## Menus

In an open menu (`menu/Menu.tsx`):

| Keys | What it does |
| --- | --- |
| ↑ ↓ | Moves to the item above or below, coming round past either end. |
| Home, End | Moves to the first or the last item. |
| ⎋, ⇥ | Closes the menu. |

Where the context-menu key or ⇧F10 opens a menu:

- on the selected commit in the graph (the run's menu when a run is selected);
- on a branch, tag, stash or pull request line of the left panel, and on a section heading
  that has a menu.

A remote's own line and a worktree's line cannot take the focus; their menu opens from the
keyboard only through their **⋯** menu button.

## The left panel

| Keys | Where | What it does |
| --- | --- | --- |
| ⎋ | the **Filter** field, with text in it | Clears the filter. |
| ← | a folder of branches, or a remote, that is open | Folds it. |
| → | a folder or a remote that is folded | Opens it. |

## The graph

With focus in the graph (`graph/GraphCanvas.tsx`):

| Keys | What it does |
| --- | --- |
| ↑ ↓ | Selects the commit above or below. ↑ on the top row, or with nothing selected, moves to the working changes row when it is shown. ↓ past the last row of a cut history reads out the line that says so. |
| ⇧↑ ⇧↓ | With a commit selected: moves the far end of the selected run one commit along the line; toward the anchor it removes one. |
| ⎋ | With a run selected: leaves the anchor alone selected. Without one, the key is not the graph's. |
| Page Up, Page Down | Scrolls by a screen less one row. |
| Home, End | Scrolls to the top or the bottom. |
| Space, ⇧Space | Scroll as the browser scrolls a box; the graph adds nothing. |
| context-menu key, ⇧F10 | Opens the selected commit's menu, or the run's. |

On the working changes row, ↓ moves to the graph (`working/WorkingRow.tsx`).

| Keys | Where | What it does |
| --- | --- | --- |
| ↩ | the graph's search field | Shows the next match; ⌘↩ (Ctrl+Enter) does the same. |
| ⇧↩ | the graph's search field | Shows the previous match. |
| ⌥↓ (Alt+Down on Windows and Linux) | the graph's search field, when Search all history is offered | Searches all history. |
| ↓ ↑ | the graph's search field, with all history's matches listed | Chooses a match in the list. |
| ↩ | the graph's search field, with a match chosen in the list | Shows that match. |
| ⎋ | the graph's search field | Clears the search and moves to the graph. |
| ← → ↑ ↓ | a scope chip (All, Current branch, Mine) | Moves to the next available scope, coming round, and chooses it. |
| ← → | the divider of the branch column | Narrows or widens the column by 16 px. |

## Panes

| Keys | Where | What it does |
| --- | --- | --- |
| ← → | a divider between panes (**Resize references**, **Resize details**) | Moves it by 16 px. |
| ⎋ | a diff (of a commit's file or of a working change) | Closes the diff, unless the editor used the key or a layer is open. |
| ⌘A (Ctrl+A on Windows and Linux) | a diff | Selects the diff's text, not the page around it. |
| ⌥B (Alt+B on Windows and Linux) | a diff with blame on | Chooses the block of lines at the cursor, as a click on its blame entry does; its bar (**Show commit**, **File history**) is then above the text, reached with ⇧⇥. Nothing when the cursor is on a removed line. |

## The commit message

| Keys | Where | What it does |
| --- | --- | --- |
| ↩ | the summary field | Moves to the description. No shortcut commits: only the Commit button (**Amend** when amending) does, by a click, or by Space or ↩ while the button has focus (`changes/CommitBox.tsx`). |

## Conflicts

| Keys | Where | What it does |
| --- | --- | --- |
| F7 | anywhere in the conflict editor's section | Moves to the next conflict block. |
| ⇧F7 | the same | Moves to the previous conflict block. |
| editing keys, ⌘Z, ⇧⌘Z (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z on Windows and Linux) | the conflict editor's text | CodeMirror's default keys and its own undo history (`historyKeymap`, `defaultKeymap`). ⇥ and ⇧⇥ leave the editor; ⎋ only collapses a multiple selection. |

F7 does nothing with ⌘, ⌃ or ⌥ held (on Windows and Linux: the Windows key, Ctrl or Alt).

## Dialogs

⎋ closes a dialog, except here:

| Dialog | What ⎋ does |
| --- | --- |
| Fork on GitHub; both steps of New repository | While the request runs: cancels it. Otherwise closes. |
| Create pull request; Merge pull request | While the request runs: nothing. Otherwise closes. |
| Interactive rebase | While the rebase runs: nothing. With messages typed: asks `Discard the messages you typed?`. Otherwise closes. |
| the command palette, in its second list | Goes back to the first list. |
| the prompt dialog | Refuses the prompt. |
| a confirmation | Answers as its cancel button does. |

Other keys in dialogs (⇥ and ⇧⇥ move inside every layer):

| Keys | Dialog | What it does |
| --- | --- | --- |
| ↩ | Undo | On **Drop step**: drops the step. On **Cancel**, or with no step to undo: closes. Elsewhere: undoes. A held ↩'s repeats do nothing. |
| ↩, Space, ⎋ | the prompt dialog's notice (a prompt withdrawn) | Close the notice, but only after a quiet moment since the last key; every other key is swallowed. |
| held ↩ or ⎋ | the prompt dialog | Neither sends nor refuses: the key was pressed for something else. |
| ↩ too soon after the prompt appears | the prompt dialog | Empties the field and sends nothing. |
| ⌘↩ (Ctrl+Enter on Windows and Linux) | Create pull request | Sends it. |
| ⎋ | Create pull request, with a picker's list shown | Closes the list, not the dialog. |
| ↓, ↑ | a picker (reviewers, assignees, labels) | ↓ opens the list and moves down; ↑ moves up. |
| ↩ | a picker, list shown | Adds or removes the marked entry; not with ⌘ or ⌃. |
| ⌫ | a picker, field empty | Removes the last chosen entry. |
| ← → | Add remote, on its tabs (`URL`, `GitHub`) | Switches to the other tab. |
| ↩ | Add remote, in a field while the address check has not answered | Remembered: the remote is added once the check answers, for that address. |
| ↑ ↓, ↩ | the list of GitHub repositories | Move in the list; ↩ takes the repository where the list picks one. |
| ↑ ↓ | Interactive rebase, on a line | Moves to the line above or below. |
| ⌥↑ ⌥↓ | Interactive rebase, on a line | Moves the line up or down. |
| P, R, S, F, D | Interactive rebase, on a line | Sets Pick, Reword, Squash, Fixup or Drop, where the line allows it; not with ⌘, ⌃ or ⌥. |
| ↩ | Interactive rebase, on a line | Does nothing. |
| any key but ↑ ↓ and ⇥ | Interactive rebase, on a line, while the rebase runs | Does nothing. |
| ↑ ↓ | Settings, the section list | Moves to and shows the section above or below. |

A notification card opened from the status bar, and the notifications inbox, close with ⎋
while the focus is in them or on nothing.

## The terminal

While the terminal has the focus (`terminal/XtermHost.tsx`; which key does what on each system
is in `terminal/keys.ts`).

| macOS | Windows and Linux | What it does |
| --- | --- | --- |
| every key without ⌘ | every key but the four below, Ctrl+K, Ctrl+Z, Ctrl+C, Ctrl+V and Ctrl+Esc included | Goes to the shell. |
| ⌘ ⎋ | Ctrl+Shift+E | Leaves the terminal: the focus goes to its panel. The panel names the key: `⌘ Esc leaves the terminal`, `Ctrl+Shift+E leaves the terminal`. |
| ⌘K | Ctrl+Shift+K | Opens the command palette. |
| ⌘C (Edit menu) | Ctrl+Shift+C | Copies the terminal's selection. |
| ⌘V (Edit menu) | Ctrl+Shift+V, Shift+Insert | Pastes the clipboard's text as input to the shell. |
| ⌘A | (none) | Selects everything in the terminal (xterm.js's own). |

On Windows Ctrl+Esc opens the Start menu and Ctrl+Shift+Esc opens Task Manager, so neither
reaches the app: that is why the leave key differs. The Ctrl+Shift chords are those of GNOME
Terminal and Windows Terminal. Ctrl+Shift+C with nothing selected copies nothing. A clipboard
that cannot be read is told: `Could not paste: the clipboard could not be read.`

On macOS:

- Every key without ⌘ goes to the shell, ⌃C, ⎋, ⇥ and the arrows included. It is stopped at
  the terminal, so listeners above it do not see it: ⎋ closes nothing. Listeners that hear keys
  before the terminal (capture phase: a drag, a sweep, the hover card, an open notification
  card) still do, so ⎋ still ends a drag or a sweep.
- ⌘⎋ and ⌘K never reach the shell. Other ⌘ keys go to xterm.js 6.0.0. It sends ⌘↩, ⌘⌫,
  ⌘⇥, ⌘⌦, ⌘Home, ⌘End and ⌘ with a function key to the shell, encoded as it encodes those
  keys (`@xterm/xterm`, `Keyboard.ts`), and they stop there. It sends nothing for ⌘ with a
  letter or an arrow (⌘A selects all); those reach the window, where ⌘Z does not open the
  undo dialog while the terminal has the focus. ⌘V still pastes through the Edit menu: the
  pasted text reaches the shell as input. Whether macOS lets ⌘⇥ reach the terminal was
  not checked.

On Windows and Linux every key goes to the shell and stops at the terminal, but Ctrl+Shift+E,
Ctrl+Shift+C, Ctrl+Shift+V and Shift+Insert, which the terminal takes, and Ctrl+Shift+K, which
goes on to the window for the palette. None of these was tried in a Windows or Linux window
yet.

## Drags and sweeps

| Keys | What it does |
| --- | --- |
| ⎋ | Ends a drag of a branch, tag, commit or run: nothing is dropped. |
| ⎋ | Ends a sweep of graph rows: the anchor stays selected alone. |

A key pressed while a card waits to show, or shows, over the branch column hides it.

## Mouse gestures without a button

| Gesture | Where | What it does |
| --- | --- | --- |
| Double click | a local branch's line in the left panel, its pill in the graph or in the hover card | Switches to it (its menu's switch). Nothing on the current branch. A branch checked out in another worktree opens that worktree's tab. |
| Double click | a remote branch's line or pill | Switches to its local branch (the menu's switch); nothing on the remote branch of the current one. |
| Double click | a tag, a stash | Nothing. |
| Double click | a worktree's line | Opens it in a tab; nothing on this tab's own or a missing one. |
| Double click | a remote's own line | Makes it the active remote; nothing on the active one. |
| Double click | a pull request's line | Checks it out. |
| Double click | a repository in the list of GitHub repositories | Takes it where the list picks one; otherwise selects it. |
| Right click (on macOS also ⌃-click) | a commit row, a pill, a line of the left panel, a section heading, a palette result | Opens that thing's menu. With a run selected, on a row of the run: the run's menu; on another row: selects that row alone, then its menu. |
| Right click | a text field or the terminal | The system's edit menu (Copy, Paste). |
| Right click | anywhere else | Nothing: the browser's own menu never shows (`menu/contextGuard.ts`). |
| Shift-click | a graph row, with a commit selected | Selects the run from the selected commit to that row. |
| Press and move 4 px | a branch's or tag's pill in the graph, or a branch's or tag's line in the left panel | Drags it. |
| Press and move 4 px | a selected graph row | Drags the commit or the run. |
| Press and move 4 px | another graph row | Sweeps: selects the run from the pressed row to the row under the pointer, scrolling near the edges. |
| Drop | the working changes row, a local branch's name (graph or left panel) | Opens the drop menu for that pair; a drop never runs anything by itself. |
| Drop a local branch | a remote branch's name (graph or left panel) | Opens the drop menu with `Push LOCAL to REMOTE/NAME`. |
| Drag | a divider between panes, the branch column's divider | Resizes. |
| Drag | a line's handle in Interactive rebase | Moves the line. |
| Hover 120 ms | a graph row's branch column that hides labels | Shows a card with every label in full. |

A right press (and on macOS a ⌃ press) starts no drag and resizes nothing. On Windows and
Linux a Ctrl-click is a plain click with Ctrl: it opens no menu, and the press resizes a
divider like any press; like any press with a modifier key, it starts no drag or sweep. Drags use pointer events, not HTML
drag and drop; the interface does not listen for files dropped on the window.

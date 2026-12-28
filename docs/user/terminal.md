# Terminal

Each repository tab has its own terminal.
It runs your login shell in the repository's folder, so you can type any Git command without
leaving GitPerseus.

## Show the terminal

- Choose **Terminal** in the toolbar ("Show the terminal"), or
- choose **Terminal** in the bottom panel's strip.

If the bottom panel is collapsed, choose ▴ to expand it.

The shell starts the first time you show the terminal in a tab, and not before.
It starts as a login shell, in the repository's folder.

## Use it

While the terminal has the focus, the keys go to the shell, including Control-C, Escape, Tab and
the arrows.
On macOS, GitPerseus keeps only two ⌘ combinations from the shell:

- ⌘ Esc leaves the terminal and moves the focus to its panel.
- ⌘K opens the [command palette](command-palette.md).

Other ⌘ combinations can reach the shell, among them ⌘ with Return, Backspace, Delete, Home, End
or a function key.
So ⌘Return runs the line you typed, as Return does.
⌘ with a letter, a digit or an arrow sends no key to the shell.
⌘V still pastes: the pasted text reaches the shell as if you typed it.

⌘A selects everything in the terminal.
⌘Z does not open the undo dialog while the terminal has the focus.

The terminal keeps 2000 lines above the screen.
Links the shell prints open nothing.

A right-click in the terminal gives the system's Copy and Paste menu.

On Windows and Linux every key goes to the shell, Control-K, Control-Z, Control-C and Control-V
included, except four Control-Shift keys:

- Control-Shift-E leaves the terminal and moves the focus to its panel.
- Control-Shift-K opens the [command palette](command-palette.md).
- Control-Shift-C copies what you selected in the terminal.
- Control-Shift-V, or Shift-Insert, pastes: the text reaches the shell as if you typed it.

GitPerseus is not released for Windows or Linux yet.

## Hide it and come back

Hiding the terminal, or switching to another tab, keeps its shell running.
Its output keeps arriving while it is hidden.

Each tab has its own shell.
Showing the terminal in one tab never starts a shell in another.

## When the shell ends

When you leave the shell, for example with `exit`, the panel says "The shell has exited."
Choose **Start a new session** for a new shell.
GitPerseus never starts a new shell by itself.

Closing a tab ends its shell and the jobs running in it.
If the shell is still running, closing the tab asks first: "the terminal's shell, and any program
running in it, is ended".
Quitting GitPerseus ends every shell.

## Changes you make in the terminal

GitPerseus notices the changes that Git commands make in the terminal.
The graph and the working changes follow them.

Commands you type in the terminal are not steps: ⌘Z does not undo them, and they are not in the
operation log.

## When the terminal does not start

If the shell cannot start, the panel says "The terminal did not start." and offers
**Start a new session**.
A notification gives the reason:

- "The terminal cannot start: the repository folder is missing."
- "The terminal could not open a pseudo-terminal."
- "The terminal could not start the shell <path>."

If the terminal itself fails to load, you see "The terminal could not be loaded. Show the panel
again to retry."

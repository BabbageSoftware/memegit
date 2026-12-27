# Command palette

The command palette finds any action, branch, tag, changed file, repository or commit as you type.
It works even with no repository open.

## Open and close it

- Press ⌘K (Ctrl+K on Windows and Linux), or choose **⌘K** in the tab bar.
- Press ⌘K again, or Escape, to close it.

⌘K also opens the palette from the [terminal](terminal.md); on Windows and Linux the key there
is Ctrl+Shift+K, as Ctrl+K belongs to the shell.

## Find something

1. Type part of a name.
   The field says "Type an action, branch, file, repository or commit".
2. Move to a result with the Up and Down arrows, or Home and End.
3. Press Enter.

The palette closes before the result runs, unless the result opens a second list (see
[Second step](#second-step)) or cannot run now.
The letters you type must appear in the name in the same order, though not always side by side.
Case does not matter.
A query longer than 64 characters matches nothing.

The results come in sections:

- **Actions**: actions of the toolbar and the menus, for the active tab.
- **Branches and tags**.
- **Changed files**: the files in your working changes.
- **Repositories**: open tabs and recent repositories.
- **Commits**: commits whose message, author or id matches.

Each section shows at most 8 results, and the palette at most 50.
With no match you see "No results".

The commits section needs at least 3 characters.
It searches the commits the graph has loaded, and its heading says which ones:
"Commits", "Commits in this branch" or "Your commits".
When the history is longer than the commits loaded, the heading names the limit, for example
"Commits in the newest 1,000 commits" or "Your commits among the newest 1,000".
To search older commits too, use **Search all history** in the search field above the graph
(see [The commit graph](commit-graph.md#search-all-history)).

## What Enter does

| Result | Enter |
|---|---|
| An action | Runs it. |
| An action that needs a choice | Shows a second list to choose from. |
| A local branch | Switches to it. When it is checked out in another worktree, runs nothing and says why. |
| A remote branch | Switches to the local branch for it, creating one that tracks it if there is none. |
| The current branch, or a stash | Opens its menu. |
| A tag | Shows its commit in the graph. |
| A changed file | Opens its diff. |
| An open repository | Shows its tab. |
| A recent repository | Opens it. |
| A commit | Shows it in the graph. |

## Second step

Some actions need a choice first, such as "Apply a stash…" or "Rebase main interactively from…".
Enter shows a second list with the choices, and the field says "Type to filter".
The list's title says what to choose, for example "Apply: choose a stash".

To open the menu of a branch or tag, press Tab on it, or right-click it.
The list's title then reads "<name>: choose an action".

To go back to the first list, press Escape, or press Backspace in an empty field.

## Read a result

The right side of the active result shows:

- for an action, the Git command it runs;
- for a changed file, "staged" or "unstaged";
- for a commit, its short id.

When an action cannot run now, its right side gives the reason instead.
Pressing Enter on it runs nothing, and a screen reader announces the reason.
For example, while another write runs, the reason is "Wait for “<name>” to finish".

The **Actions** section includes "Undo: <step>…", which opens the same undo dialog as ⌘Z.
See [Undo](undo.md).

With no repository open, the actions are opening, creating and cloning a repository, opening
settings, and showing notifications.

## Keyboard shortcuts

See [Keyboard shortcuts](../reference/shortcuts.md) for every key.

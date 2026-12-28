# Getting started

GitPerseus needs Git 2.35 or newer on your Mac.
It runs your own Git for its writes, so what it does is what Git does.

## When GitPerseus cannot start

If Git is missing or too old, GitPerseus shows one of these headings instead of the window:

- "GitPerseus needs Git 2.35 or newer"
- "GitPerseus cannot find Git"

Under it you see "Install or update Git, then choose Retry."

1. Install or update Git.
2. Choose **Retry**.

Any other startup problem shows "GitPerseus could not start" with the reason and a **Retry** button.

## Open a repository

1. Choose **Open…** in the tab bar.
2. Pick the folder in the "Open Repository" dialog.

The repository opens in a new tab.
You can pick any folder inside a repository: GitPerseus finds the repository that contains it.
A repository that is already open is not opened twice: its tab becomes active.

GitPerseus refuses two kinds of folder:

- A folder in no repository: "<folder> is not a Git repository."
- A bare repository: "<folder> is a bare repository, which has no working files to show."

## Create a repository

1. Choose **New…** in the tab bar.
2. Choose **Local only**.
3. Choose **Choose folder…** and pick a folder in the "Create Repository in Folder" dialog.

GitPerseus runs `git init` in that folder and opens it in a tab.
The other choice, **On GitHub**, is described in [GitHub](github.md).

## Clone a repository

1. Choose **Clone…** in the tab bar.
   The "Clone a repository" dialog opens.
2. Type the address in the field "Address (https://, ssh://, git://, file:// or user@host:path)".
   For example: `https://github.com/owner/repo.git`.
3. Choose **Choose folder…** and pick the folder that will hold the clone.
4. Choose **Clone**.

The clone goes into a new folder inside the folder you chose.
The new folder is named after the repository in the address: `…/team/app.git` becomes `app`.
That folder must not exist yet, or must be empty.

The dialog closes as the clone starts.
Its progress and a **Cancel** button show at the left end of the status bar while it runs.
If the address held a password, a notice says once that it was not used and is not saved: Git
asks for it instead.
When it finishes, the clone opens in a tab.
If it fails or you cancel it, GitPerseus leaves nothing behind.
A failed clone's notification offers to open the dialog again with the same address and folder.

Do not put a password or a token in the address.
If the address holds a password, the dialog says "This address holds a password. It will not be
used or saved: Git asks for it when it is needed."
If it holds a user name, the dialog says the user name is kept in the new repository's settings,
and asks you to take a token out of the address.

When you are connected to GitHub, **Choose from GitHub…** fills in the address for you.
See [GitHub](github.md).

## Tabs

Each open repository has a tab.
The tab's tooltip is the repository's path.

- Click a tab to show it.
- Choose **×** on a tab to close it.
- With the tab bar focused, the arrow keys, Home and End move between tabs, and Delete closes the
  focused tab.

Closing a tab asks first when it would lose something.
The question is "Close <name>?", the body starts "Closing this tab loses:", and the button is
**Close tab**.
It lists what is lost:

- "unsaved edits in the conflict editor:" and the files;
- "the terminal's shell, and any program running in it, is ended";
- for a running fetch, pull, push or other remote command: "“<name>” is cancelled";
- for any other running write: "“<name>” has not finished; its result will not be shown".

When the running write is a step of finishing a git flow feature, release or hotfix, the line adds
"The finish stops there."
See [Git flow](git-flow.md).

Your open tabs come back the next time you start GitPerseus.
A tab whose folder is no longer a repository is dropped, and you see
"<path> is no longer a repository, so its tab was removed."

With no tab open, the window shows the name "GitPerseus", its version, and your recent repositories.
GitPerseus remembers your 10 most recent repositories.
Click one to open it.

## The window

The tab bar runs across the top.
At its right are the **⌘K** button (**Ctrl+K** on Windows and Linux; the
[command palette](command-palette.md)), the bell
([notifications](notifications.md)) and the gear ([settings](settings.md)).
The GitHub profile button at the right of the toolbar opens settings at **GitHub**, or the GitHub
sign-in; see [GitHub](github.md).

Under it, the toolbar shows the repository and branch names, and buttons for **Undo**, **Fetch**,
**Pull**, **Push**, **Branch**, **Git flow**, **Stash**, **Pop** and **Terminal**.
When HEAD is detached, the branch caption says "detached at" and the commit's short id.
In a repository with no commits, it says the branch name followed by "(no commits yet)".

The workspace has three columns:

- Left: the references panel, with the sections Local, Remote, Pull requests, Tags, Stashes and
  Worktrees.
- Middle: the History section, with the [commit graph](commit-graph.md).
- Right: the details of the selected commit, or your [working changes](working-changes.md).

Drag the dividers between the columns to resize them.
With a divider focused, the arrow keys move it 16 pixels.
Each column is between 140 and 560 pixels wide.

At the bottom is a panel with the [terminal](terminal.md) and the operation log (see
[Undo](undo.md)).
Choose ▾ to collapse it and ▴ to expand it.
Under it, the status bar shows the branch and its ahead and behind counts, for example
`main ↑2 ↓0`, and the result of the last command.

Each tab keeps its own selected commit, scroll position, column widths, search and open diff.

## One write at a time

GitPerseus runs one write at a time in each repository.
While a write runs, the left end of the status bar shows what is running, with a small spinner
and a **Cancel** button.
A fetch, pull, push or clone also shows Git's phase and percentage there, for example
`Fetching origin · Receiving objects 42%`.
After you choose **Cancel**, the button says "Cancelling…".
A run you cancelled says "<name>: cancelled." there for a few seconds.
What runs in another tab, or a clone, shows there too: when the shown tab runs something too,
the others are one **+N** button that opens a list, each with its own **Cancel**.
The status bar stays visible and its **Cancel** works while a dialog is open.

Buttons and menu items for other writes of that repository are disabled, and their tooltip says
"Wait for “<name>” to finish".
A dialog that is open keeps what you typed, and its button waits until the write ends.
So does the button of a confirmation that would change the repository.
A way with no button, such as ⌘Z or double-clicking a branch, does nothing then, and a notice
says "Wait for “<name>” to finish."
Nothing is kept for later: try again once the write has ended.
Another repository's tab is not blocked.
A background fetch blocks nothing: a write you start meanwhile waits for it, and the status bar
shows your write.

## Confirmations

GitPerseus asks before anything that removes work.
In each question:

- The button that removes work is filled.
- The focus starts on **Cancel**.
- Escape cancels.
- Enter acts only on the button that has the focus.
- The action button works only once the question has been on screen for 400 milliseconds, so a key
  press meant for something else cannot confirm it.

A line above the title tells you whether you can take it back:

- "You can undo this with ⌘Z."
- "⚠ This cannot be undone."

When the change can be undone, the body says the work is "removed".
When it cannot, the body says it is "lost".

If several questions wait, the one shown says "<n> more waiting for an answer after this one."

## If the folder disappears

If the repository's folder is moved or deleted while its tab is open, the tab shows
"This repository is no longer available." and "Its folder was moved or deleted. Close this tab;
if the folder is somewhere else now, open it from there."

## Keyboard shortcuts

See [Keyboard shortcuts](../reference/shortcuts.md) for every key.

# Notifications

GitPerseus tells you about results and errors in three places: cards in the bottom-right corner, the
status bar, and the inbox under the bell.

## Cards

A card appears in the bottom-right corner, above the status bar.

- An error has a cross mark and stays until you dismiss it.
- Information has a dot and leaves by itself 6 seconds after its card shows.
  It stays while the pointer is over it or the focus is inside it.
  Information with a button on it (for example **Connect…**) stays until you dismiss it.
  So do the two warnings GitPerseus may show when it starts: that it could not read your login
  shell's environment, and that Git cannot ask you for a password in this run.

At most 3 cards show at once, newest on top.
With more, a line says "+N more"; choose it to open the inbox.

A card can hold:

- the message;
- Git's output, cut to 3 lines, with **Show more** and **Show less**;
- **Show in operation log**, when a Git command ran, which opens the command's entry in the
  operation log (see [Undo](undo.md#read-the-operation-log));
- a button to act on the problem, for example **Force push…**, **Connect…** or
  **Edit and try again…**;
- **Dismiss**.

If the command is no longer in the log, the card says "This command is no longer in the operation
log."

If the same notification comes again for the same repository while you have not read it, it is
not repeated.
The same words about another repository are a separate notification.
It moves to the top, and "×2", "×3" and so on shows how many times it came.

Cards stay on top of dialogs, so you can dismiss one while a dialog is open.

What is running is not a card: it shows at the left end of the status bar, with **Cancel** (see
[Getting started](getting-started.md#one-write-at-a-time)).

## The status bar

The left end of the status bar shows what is running, with **Cancel**, only while something runs.

The right side of the status bar shows the newest result in the active repository:

- the last step's main command, or its title when it ran none, then how it ended: its duration,
  such as "120 ms", or "exit 1", "failed" or "did not finish";
- or the newest unread error, with a cross, when that is newer.

A long command is cut in the middle to 72 characters.
A new error flashes once when it arrives.

- Click a result to open its step in the operation log.
- Click an error to open its card above the status bar.
  **Dismiss** there marks it read.

While background fetches are failing, "Auto fetch failing" shows in red before the result.

## The inbox

1. Choose the bell in the tab bar.
   Its badge shows how many notifications you have not read, up to "99+".
2. Read the list, newest first.
   Each row shows the time and, when it has one, the repository it came from.
3. Close the inbox with Escape, a click outside it, or the bell.

Opening the inbox marks everything read.
Dismissing a card keeps the notification in the inbox.
**Dismiss** on a row removes it, and **Clear all** removes everything.
With nothing in it, the inbox says "No notifications."

You can also choose "Show notifications" in the [command palette](command-palette.md).

## What is kept

GitPerseus keeps the newest 50 notifications.
When more arrive, read ones go first.
Notifications are not saved: they are gone when you quit GitPerseus.

## Notices at startup

These notices can appear when GitPerseus starts.
The first two stay until you dismiss them:

- "GitPerseus could not read your login shell’s environment, so Git commands run with the environment
  GitPerseus was started with. Hooks, credential helpers and signing programs may not find their
  tools."
- "Git cannot ask you for a password or passphrase in this run, so a command that needs one fails. A
  credential helper or an SSH agent that already holds the key still works."

These two leave by themselves, like other information:

- "Settings could not be read, so this run uses the defaults and saves nothing. Your settings file
  is unchanged."
  See [Where settings are kept](settings.md#where-settings-are-kept).
- "<path> is no longer a repository, so its tab was removed."
  See [Tabs](getting-started.md#tabs).

See [Troubleshooting](troubleshooting.md).

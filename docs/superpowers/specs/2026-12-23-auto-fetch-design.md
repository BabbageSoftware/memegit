# Auto fetch

The owner, 2026-12-23: "add auto fetch interval (default 60s, 0 - disabled)".

## Today

Nothing fetches by itself. The picture of the remote is as old as the last press of Fetch, Pull or Push.

## What changes

The app fetches in the background on an interval, so the remote branches, the `↑↓` counts and the graph stay current without a press.

- A new app setting, `auto_fetch_seconds`, a whole number. Default `60`. `0` turns auto fetch off. Other values are kept between 10 and 3600; a settings file written before this change reads as 60.
- Settings shows it as a number field: `Fetch automatically every [60] seconds`, help line `0 turns it off. A background fetch never asks for a password and never interrupts what you are doing.`
- What is fetched: the active remote of the repository in the active tab, with the same command as the toolbar's Fetch (it also removes remote branches that are gone). A background tab is fetched when it becomes the active tab, if its last fetch is older than the interval.
- When: every interval, while the app's window is visible. Not while the window is hidden or minimised; when it comes back and a fetch is overdue, one runs at once. A fetch by hand (Fetch, Pull, Push) restarts the interval. A repository with no remote is skipped.

## It must be invisible until it has something to say

- It is not a step: nothing is added to the undo timeline, and the status bar's receipt of the person's last action stays.
- It shows no progress toast and never disables a button.
- It never asks: it runs with every prompt answered by "no" at once. A fetch that would need a password, a passphrase or a host-key answer simply fails.
- It never makes the person wait. It starts only when no write is running or waiting on that repository. When the person starts a write while a background fetch runs, the fetch is stopped and the write goes ahead; the interval then starts again.
- A background fetch that changed no reference causes no re-read and no redraw: the graph is not rebuilt and the left panel is not read again.
- A background fetch that brought something in updates the window exactly as a fetch by hand does.
- The operation log gets a line only for a background fetch that changed something or failed, marked as automatic. Fetches that found nothing new leave no line, so the log keeps the person's own commands.
- Failure: the first failure after a success raises one notification (`Auto fetch failed for REPOSITORY`, with Git's output and `Show in operation log`) and the status bar says `Auto fetch failing`. Later failures in the same streak stay quiet (the log line is replaced, not repeated). The first success clears the status bar's words. The interval does not speed up after a failure.
- The Fetch button's tip gains `Last fetched HH:MM` (by hand or automatically).

## Rules

- The timer lives in the app's Rust side, one for the app. The interface does not run it and does not pass the interval with any command.
- The background fetch names the remote exactly as the toolbar's Fetch does (the active remote, a name `git remote` lists, after `--`).
- Speed: with auto fetch on and nothing new on the remote, the app does no work a person could measure in the window: no graph rebuild, no references read, no status read.
- A remote branch a menu is open on may be pruned by a background fetch; the entry then fails with Git's own words, as after a fetch by hand.

## Decided without the owner

- Only the active tab's repository is fetched on the interval; others catch up when shown. Cost: a background tab's picture can be older than the interval.
- It prunes, like Fetch. Cost: a remote branch deleted on the server disappears from the panel without a press.
- Paused while the window is hidden. Cost: after a long time away the first picture is stale for the seconds the catch-up fetch takes.
- Quiet fetches leave no log line. Cost: the operation log is not a complete list of every command the app ran.
- The least interval is 10 seconds. Cost: none known.

## Anti-goals

A password dialog nobody asked for. A click refused because "a fetch is still running". An undo history pushed out by fetches. A graph that flickers every minute.

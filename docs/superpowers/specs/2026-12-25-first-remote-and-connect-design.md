# The first remote, a fetch after adding, and Connect opening the browser

Date: 2026-12-25. Follows `2026-12-24-remotes-and-github-design.md` and
`2026-12-24-settings-screen-and-add-remote-design.md`; their constraints stay in force.

## Why

The owner tried the remotes and GitHub work against real GitHub and asked for three things:

1. "when I click connect to github, it should immediately open browser window or if not open
   show button."
2. "when remote is added, fetch straight away."
3. "when you add first remote, its set to active by default, automatically match branches by
   name (default behavior)."

The details below are my calls (the owner delegates them); each is marked.

## Goals

**1. Connect opens GitHub at once.** When a connect reaches the point where it has a code to
show, the app opens GitHub's device page in the browser once, without a click, and puts the
code on the clipboard, so the person only has to paste. The dialog then says what happened and
keeps both buttons:

- opened and copied: `GitHub opened in your browser. The code is copied: paste it there.`
- opened, not copied: `GitHub opened in your browser. Copy this code and paste it there.`
- not opened: `Could not open the browser. Copy the code, then open GitHub.`

The code stays on show with `Copy`; `Open GitHub` stays as a button in every case (the browser
may have opened behind the app, or not at all). Once per connect: not on each poll, not when the
dialog draws again, not again after `Try again` until that new connect has its own code.

*My call:* the copy is made by the core next to the open (macOS pasteboard through
`/usr/bin/pbcopy`, the code on its standard input, never on a command line), because the web
view may refuse a copy that no click started. Only the short code the person types (the "user
code") is copied; the device code that the app polls with stays where it is and is still treated
like the token. Like the browser opener, the copy is compiled out of test builds: a test run
never opens a browser and never touches the clipboard.

**2. A fetch follows an add.** After a remote is added from `Add a remote` (either tab) or from
`Fork and add remote…`, the app fetches that remote straight away, as `Fetch NAME` on its menu
does: its own operation, with the progress toast and Cancel, signing in for
`https://github.com` as every network run does. A failed or cancelled fetch leaves the remote
added and says what a failed `Fetch NAME` says today (with `Connect…` for a refused sign-in).
Publishing a repository is left as it is: its push already brings the remote's branch.

**3. The first remote is the active one, and branches are matched by name.**

- When an add leaves the repository with exactly one remote, the core records that remote as the
  active remote (the same setting `Set as active` writes), in the same write turn as the add, for
  every route that adds a remote (the dialog, fork, publish). So adding a second remote later
  never moves the active mark by itself. Undoing the add leaves no active setting behind; once the fetch has brought the remote's branches the add can no longer be undone (the existing rule), and `Remove remote…` takes the remote and its active setting away.
- When the fetch of goal 2 ends well and that remote is still the repository's only remote, each
  local branch that has no upstream setting at all (neither `branch.<b>.remote` nor
  `branch.<b>.merge`) and whose name is, byte for byte, the name of one of that remote's branches
  gets that branch as its upstream. One write turn, decided from a fresh look inside it. A branch
  with any upstream setting, even a broken one, is left alone. One notice when at least one was
  matched: `Matched N branches with REMOTE by name.` (`1 branch`), no notice for none. It is one
  step in the history, and undoing it removes exactly the upstreams it set that are still as it
  set them.

*My calls:* matching happens once, when the first remote arrives, and writes real upstream
settings, so everything that already follows a branch's upstream (ahead and behind, the pill in
the graph, Push and Pull, pull requests) works with no second rule and the references read costs
nothing more. It does not run for a second remote (the branches usually have their upstreams by
then, and matching to a remote that is not the active one would surprise), nor on later fetches.
A branch made later gets its upstream from the Push dialog, as today.

**4. A remote's branches read as its children.** (Added 2026-12-25, from the owner's screenshot
of the left panel.) Under REMOTE, a branch line and a folder line under a remote's line start
under the remote's name, not under its server's icon: the remote line's indent plus the icon's
width plus the gap between icon and name (24 + 14 + 8 = 46 px), one named constant derived from
those values; folder depth adds its usual step on top, and a folder's arrow still hangs in the
indent. Lines under LOCAL and the branches of no configured remote do not move.

## Not goals

No implicit upstream (a branch without the setting is not treated as if it had one). No change
to the active remote's fallback rule for repositories that already have remotes. No matching on
ordinary fetches. No change to publish beyond the active setting.

## Anti-goals

Nothing new at launch, in the references read, the graph or the status. No name from Git or the
interface reaches Git, the log, a step's record or the screen except by the existing rules
(listed remote, byte for byte; after `--`; `oneLine` on screen). The token and the device code
never reach the clipboard, a command line, the log or the interface.

## Approaches considered (matching by name)

1. **Write upstreams once, when the first remote is fetched** (chosen): additive, one small write,
   nothing on the read paths.
2. Treat a same-named branch on the active remote as the upstream whenever none is set: no
   write, but a second rule in every place that reads an upstream (counts, pills, Push, Pull,
   pull requests), on the references read's hot path, and in code the final review already found
   to hold the "which remote" rule three times.
3. Set `push.autoSetupRemote` / `branch.autoSetupMerge` in the repository: changes how the
   person's own `git` behaves outside the app; rejected.

## Left to the builder

Whether goal 2 and the match are one command or two (the decision about matching is made in the
core, inside the write turn, from what the core reads there: the interface sends the remote's
name and nothing else); how the step is recorded, following `set_upstream`; where the dialog's
sentences live.

# Managing remotes, and picking a repository from GitHub

The owner, 2026-12-23: "implement remote repository management. We must be able to update current remotes, add new, remove existing. Also, when GH is connected, we must be able to select repo from our integration." Asked which access the GitHub list should have, the owner chose: ask for `repo`, so private and organisation repositories are listed too.

## Today

A remote can be added (a GitHub address typed by hand) and made the active remote. It cannot be renamed, pointed at another address or removed from the app. The GitHub sign-in asks for one permission, adding SSH keys, and cannot list repositories.

## Part 1: managing remotes

### Where

A remote's line in the left panel already has a menu (`Make NAME the active remote`). It gains three entries, and the line's tip shows where the remote points:

```
REMOTE                                +
  origin                     active   ⋯      tip: git@github.com:owner/app.git
      main                                    ┌──────────────────────────────┐
      feature/login                           │ Make upstream the active …   │
  upstream                            ⋯       │ Rename upstream…             │
      main                                    │ Change address…              │
                                              │ Remove upstream…             │
                                              └──────────────────────────────┘
```

The palette gets the same three as pickers, like `Set the active remote…`: `Rename a remote…` (`remote.rename`), `Change a remote's address…` (`remote.setAddress`), `Remove a remote…` (`remote.remove`). `Add remote…` stays as it is, on the `+`.

### Rename

A dialog with one field, filled with the current name. The same name rules as adding. Refused under the field: a name already in use; an unchanged name; a name that differs only in letter case (Git renames the section and then stops, leaving the branches behind); branches already under the new name; a remote whose fetch setting was changed by hand (Git would leave its branches where they are), which says to rename it with `git remote rename`.

- Runs `git remote rename`. The remote's branches follow (`origin/main` becomes `NEW/main`), and so does every local branch's upstream. When the renamed remote was the active one, it stays the active one under its new name; a rename never makes another remote the active one (the choice is written down when the new name would change the usual rule's answer).
- A step, `Rename remote OLD to NEW`. Undo renames it back, only while everything is still as the step left it.

### Change address

A dialog with one field, filled with the current address. Only `github.com` addresses, by the app's own check, as when adding.

- Runs `git remote set-url`. Nothing is fetched; the remote's branches stay until the next fetch. A remote with more than one address is refused: Git does not choose among them.
- When the remote has a separate push address, the dialog says so in one line (`NAME pushes to a different address. It is not changed.`) and leaves it alone.
- A step, `Change address of NAME`. Undo puts the old address back.
- An address is never shown or kept with a password or token in it: the field and the tip show it with that part cut out, and when the old address held one, the step cannot be undone and says why (`The old address held a password. It was not kept.`). When the stored address holds one, the dialog says so above its buttons before anything is saved: `The stored address holds a password. Saving removes it, and this cannot be undone.` The core tells the interface only that it holds one, never the secret or its length.

### Remove

Always asks first, and says what goes:

```
Remove the remote upstream?

Its 4 branches leave the list. Nothing on the server is touched.
2 local branches lose their upstream: main, feature/login.
origin becomes the active remote.

                                   [Cancel]  [Remove remote]
```

- With no branches the first line reads `It has no branches in the list. Nothing on the server is touched.`
- The second line appears only when it applies and names at most five branches, then `and N more`. The third appears only when the removed remote is the active one; with no other remote it reads `No remote is left. Push, Pull and Fetch will have nowhere to go.`
- Runs `git remote remove`. A remote set up outside this repository's own settings (Git's global settings) is not renamed, changed or removed: Git says it does not exist.
- A step, `Remove remote NAME`. Undo puts back the remote with its settings, its branches at the commits they were at, the upstream of the local branches that still exist and have no upstream of their own by then, and the active remote. Git's automatic gc is held off while it can be undone, as for a deleted branch.
- When the removal cannot be undone, the dialog says so as its last line before the buttons: `This cannot be undone.` Two cases: a setting of the remote (or one Git removes with it) may hold a password or token, or is not text; and the remote's name is outside memegit's name rule (Git allows `team/fork`), so the step keeps no name to undo it by. It is also said in a repository where no step can be undone (a sparse checkout, a split index or a shared index) and while a merge, rebase, cherry-pick or revert is in progress. When the dialog said it can be undone but what undo needs cannot be kept at the press, nothing is removed: `memegit could not keep what undo needs, so nothing was changed.` The step then cannot be undone and says which: the password sentence only when a password was the reason. Whether it can be undone is part of the snapshot compared at the press.
- The numbers are a snapshot. If the remote's branches or the branches tracking it changed between the dialog and the press, nothing is removed: `The remote changed since you confirmed. Open the dialog again.`

## Part 2: picking a repository from GitHub

### Permission

Connecting now asks GitHub for two permissions: adding SSH keys, and `repo`. GitHub's approval page will say "full control of private repositories": it has no read-only permission for an app of this kind. memegit uses it for two things: listing the person's repositories, and pull requests (listing a branch's open ones, creating one, and setting its assignees, labels and reviewers; see `2026-12-24-pull-requests-design.md`).

A person who connected before has only the first permission. The GitHub section in Settings then shows, under `Connected as LOGIN`: `memegit cannot list your repositories yet.` with `Connect again`.

### The picker

Wherever a GitHub address is typed, when connected with the permission, a `Choose from GitHub…` button sits beside the field: in `Add remote…`, in `Change address…`, and in the Clone dialog.

```
Choose a repository                         [Refresh]
[ filter…                                           ]
  owner/app                         private
  owner/dotfiles
  some-org/service                  private
  …
[SSH ▾]                                     [Cancel]
```

- The list is the person's repositories, most recently pushed first: their own, those they collaborate on, those of their organisations. A line shows `owner/name` and `private` when it is.
- The filter narrows by any part of `owner/name`. Arrow keys and Enter work; a double-click picks.
- Picking fills the address field (SSH form by default; the small switch chooses HTTPS) and closes the picker. Nothing else happens: the person still confirms the dialog they came from. In `Add remote…` an empty name field is filled as today's rule for a typed address fills it.
- The list is loaded when the picker opens, page by page, lines appearing as they arrive, up to 1,000 repositories (then one line: `Showing the first 1,000. Type the address for others.`). It is kept in memory until the app quits or `Refresh` is pressed; never written to disk.
- Not connected, or connected without the permission: the button is not shown in the dialogs (Settings is where that is fixed).
- When it fails: no network → one sentence and `Retry`; GitHub no longer accepts the sign-in → the same sentence and state as today (`GitHub no longer accepts this sign-in. Connect again.`).
- A help line under the list: `Repositories of an organisation that has not approved memegit are not listed.`
- The other sentences the picker shows, as built:
  - While the first page is coming: `Loading repositories…`; while later pages are: `Loading more…`.
  - An empty list: `No repositories.`; a filter that matches nothing: `No repository matches.`
  - No network: `Could not reach GitHub. Check the connection and try again.` (with `Retry`).
  - The time limit: `GitHub took too long to answer. Try again.` (with `Retry`).
  - A rate limit: `GitHub's limit on requests has been reached. Try again in N minutes.` (`in 1 minute.` for one; `Try again later.` when GitHub says no time) (with `Retry`).
  - A refusal with no sign of why (GitHub's secondary limits can look so): `GitHub refused to list the repositories just now. Try again in a minute.` (with `Retry`; nothing about the sign-in changes).
  - The permission missing (GitHub's `X-OAuth-Scopes` lacks `repo`): `memegit cannot list your repositories yet. Connect again in the GitHub section of Settings.` (no `Retry`; the button goes from the dialogs).
  - No sign-in: `Connect to GitHub first, in Settings.`
  - Anything else: `GitHub did not answer as expected. Try again later.` (with `Retry`).
  - The list kept stopping underneath the picker: `The list stopped before it was complete. Try again.` (with `Retry`).

## Rules

- The project's security rules hold. A remote's name reaches Git only when it is byte for byte one `git remote` lists and never when it starts with `-`; names and addresses go to Git after `--`; only `github.com` addresses are accepted; a password or token never reaches `git remote add`/`set-url`, the operation log, a step's record, a title, a label, an event or an error shown.
- What the interface sends with a removal (the name and the snapshot) is untrusted: compared with a fresh look inside the write turn.
- Undo puts a stored setting back as a value, after `--`: that is what restoring is. The operation log, the undo's commands as shown, a step's title, its events and any error name the key only, with `<value>` in place of the stored value. A value is kept only when no value of the remote's section, nor of the settings Git removes with it, may hold a password or token, and all are text; otherwise none is kept and the step cannot be undone, saying why. A change of address or removal refused before Git runs is filed as a refusal, with nothing to undo.
- The GitHub token stays in the Mac Keychain and nowhere else, never crosses to the interface and never reaches Git. With `repo` it is worth more to a thief than before; nothing else about its handling changes.
- What GitHub answers is untrusted: an owner or repository name that does not have the shape GitHub allows is dropped; the address is built by the app from the two names, never copied from the answer; all text is shown as plain text.
- Requests go only to `api.github.com`, from Rust, off the main thread, with a time limit and a size limit, and stop when the picker closes. Nothing is requested at launch or before the picker is opened.
- Each of the three operations takes the write turn like any write; a background fetch gives way to it.
- Speed: nothing new on launch, on a pointer move or on a graph frame; the remotes' addresses for the tips come with the references read at no extra Git process.

## Decided without the owner

- No separate "manage remotes" window: the entries live on each remote's line and in the palette. Cost: no single table of all remotes with their addresses.
- Only GitHub addresses, as before. Cost: a remote elsewhere cannot be added or pointed at from the app.
- A separate push address is shown as a fact and not edited. Cost: the command line for that.
- One connect asks for both permissions; there is no connect without `repo`. Cost: a person who wants only the SSH key approves more than they need.
- Clone gets the picker too. Cost: none known.
- The list stops at 1,000. Cost: beyond that, typing.
- The token is still not used for HTTPS pushes or pulls. Cost: HTTPS remotes prompt as today.

## Anti-goals

A remote removed with something lost that the dialog did not name. A token in a log, a step or an address. A request to GitHub nobody asked for. A list that makes the dialog wait before it can be typed in.

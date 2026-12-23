# Adding a remote from the window (GitHub only, for now)

## Intent

The owner, looking at the left panel's `REMOTE` section at 0: "we must be able to add remotes -
adde plus sign and right now only allow to add to github", and, asked what "only GitHub" means:
"for github, i meant that" (a name and an address; only `github.com` addresses are accepted; no
sign-in, no creating a repository). A repository made with `New…` or one that never had a remote
cannot be pushed from memegit today without the terminal.

## Goals

1. A plus button on the `REMOTE` heading opens a small dialog; a valid name and GitHub address add
   the remote.
2. The new remote is visible at once, before anything is fetched.
3. Adding is a step: it has a receipt, it is in the operation log, and it can be undone while
   undoing loses nothing.
4. Push then works as it does for any repository with a remote (it already sets the upstream).

## Non-goals

- Other hosts, GitHub Enterprise, SSH host aliases (they cannot be shown to be GitHub).
- GitHub sign-in, listing or creating repositories (phase 2 of the first design).
- Removing, renaming or editing a remote from the window (undo covers a mistake made just now).
- Fetching as part of adding.

## Anti-goals

- A remote added with a password or token in its address.
- An undo that silently deletes fetched branches or upstream settings.
- A plus button that changes what the heading's fold button does or says.

## What the person sees

- **The heading.** `REMOTE` keeps its fold button, icon, name and count. At its right, before the
  count, a plus button: accessible name and title `Add remote`.
- **The dialog.** Title `Add a remote`. Two fields:
  - `Name`: prefilled with `origin` when no remote has that name, otherwise empty.
  - `GitHub address`: placeholder `https://github.com/owner/repository.git`.
  Under the address, one line: while empty, `Only GitHub addresses for now: https://github.com/… or
  git@github.com:…`; for an accepted address, `owner/repository on GitHub`; for a refused one, the
  refusal's sentence in the danger colour. Buttons `Add remote` (disabled until both fields are
  accepted, and while another write runs, with the usual `Wait for “…” to finish.` line) and
  `Cancel`. A refusal on sending (the name is taken, the name is not valid) is shown in the dialog,
  under the field it is about, and the dialog stays open.
- **After adding.** The dialog closes; the status bar's receipt says `Add remote origin`; under
  `REMOTE` a line shows the remote's name with `no branches yet` in muted text, until a fetch or a
  push gives it branches (then its branches are listed as today and that line goes). The heading's
  count stays the number of remote branches.
- **Accepted addresses**, exactly: `https://github.com/OWNER/REPO`, `git@github.com:OWNER/REPO`,
  `ssh://git@github.com/OWNER/REPO`, each with an optional `.git` and an optional trailing `/`; the
  host in any letter case; `OWNER` and `REPO` of letters, digits, `.`, `_`, `-`. Refused, each with
  its own sentence after `This address cannot be added: `: anything `CloneUrl::parse` refuses;
  another host or an alias; `http://` and `git://`; a user name or password in an `https` address;
  a user other than `git` in an SSH address; a port; a path that is not exactly owner and
  repository.
- **Toolbar.** With no remote configured, `Fetch`, `Pull` and `Push` are disabled with the reason
  `Add a remote first: the plus beside REMOTE`. (Today Fetch does nothing silently.)
- **Palette.** `Add a remote…` opens the same dialog.
- **Undo.** `Undo` after adding removes the remote. It is refused, with a sentence saying why, when
  the remote's address was changed since, when the remote has fetched branches, or when a branch
  now has it as its upstream: removing a remote deletes those.

## How it works

- Core: `GithubRemote::parse(&str) -> Result<GithubRemote { owner, repo, url }>` on top of
  `CloneUrl::parse`; `RepoWriter::remote_add(name, url)` as a step (`StepKind::RemoteAdd`) running
  `git remote add -- <name> <url>` after checking the name (`git check-ref-format` on
  `refs/remotes/<name>/HEAD`, no `/`, not taken); the step's record keeps `remote.<name>.*`, as a
  branch delete keeps `branch.<name>.*`; its planner undoes with `git remote remove -- <name>`
  under the three checks above.
- Read: `Refs` gains `remote_names: Vec<String>` (sorted; from gix's remote names).
- Commands: `remote_add(id, name, url, op_id)` and `github_remote_check(url)` (pure; the dialog
  calls it as the address changes, so the rule lives in one place).
- Interface: the heading row becomes a wrapper holding the fold button and the plus button, as a
  line holds its `⋯`; `AddRemoteDialog` on the shared `Modal`; a `DialogRequest` of kind
  `AddRemote`; the palette action `remote.add`.

## Approaches

1. **A step with a guarded undo, the rule in the core, the remote listed from the references read**
   (chosen). Most work in the core's registries, but a mistake is one `Undo` away, the receipt and
   the log come for free, and the address rule cannot differ between the dialog and the write.
2. A plain write with no step and a client-side address check. Least work; a typo then needs the
   terminal, and the core's own test refuses a public write that is not a step.
3. A step that cannot be undone, plus a `Remove remote` action. More surface than the owner asked
   for, and removing is the destructive half.

## Constraints

- A password never reaches `git remote add`, the log or the step's record.
- The name and the address go after `--`.
- `refs::list` gains one configuration read; nothing else is added to the launch path.
- Words follow the existing dialogs: sentence-case title, short labels, a verb phrase on the
  button, refusals as whole sentences ending in a period.

## Left to the builder

The refusal sentences beyond their prefix; how the planner's checks are expressed in the step
engine; the dialog's layout within the existing dialog styles; where the `no branches yet` line
sits among filtered lines.

## Decided without the owner

- Both HTTPS and SSH forms are accepted; aliases are not.
- No fetch on adding; the remote is listed empty instead.
- Undo is guarded rather than absent; there is no `Remove remote`.
- `Fetch`, `Pull`, `Push` say why they cannot run with no remote.

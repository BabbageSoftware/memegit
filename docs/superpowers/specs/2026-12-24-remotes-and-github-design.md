# Remotes and GitHub, the way GitKraken does them

Date: 2026-12-24. Status: decided by me on the owner's instruction; being built.

## Why

The owner, in their words: "look into how we handle remotes. Then look how gitkraken does it. I want to do it in the same way. The only integrations we will support is GitHub." Goal given: "implement full support for remote repositories and github". Then, to my questions: push and pull follow each branch's upstream, with the active remote kept as a default ("1"); the GitHub sign-in is used for HTTPS ("1"); and: "try to follow gitkraken closely, where you see improvement, do it that way. simplicity and security over copying what gitkraken does. dont ask me questions, just do it. run in parallel if needed."

So everything below except those two answers is my call. Where memegit deliberately differs from GitKraken, the line says so and why.

What it is for (my reading): connect GitHub once, and from then on cloning, pushing, pulling and pull requests work without Git knowledge and without a password prompt.

## What was compared

GitKraken Desktop's help pages (GitHub integration; pushing and pulling; pull requests; open, clone, init; interface; other Git hosts; preferences) against memegit's code as of `50dea9a`.

| | GitKraken | memegit before this work |
|---|---|---|
| Push / pull target | the branch's upstream | the active remote, even over an upstream |
| HTTPS to GitHub | uses the GitHub sign-in | Git prompts for a password |
| Pull | dropdown: Fetch All, fast-forward if possible, fast-forward only, rebase; a default | whatever the person's Git settings say |
| Fetch | all remotes | the active remote (all: palette only) |
| Upstream | `Set Upstream` on the branch menu; first push asks the name | set silently on first push; no way to change |
| Remote branch | delete from its menu | no delete |
| New repository | local, or created on GitHub | local only |
| Fork | from the app; forks offered when adding a remote | none |
| Pull requests | create; list in the left panel with review and CI state; check out; merge; full view with comments | create; number chip |
| Open on GitHub | pull request, build | pull request |
| SSH | generate and upload; pick an existing key | generate and upload |

## Goals

1. Push and pull follow each branch's upstream; a branch without one asks once.
2. Pull has GitKraken's four choices and a saved default.
3. Fetch means all remotes.
4. An upstream can be set, changed and removed; a remote branch can be deleted; one remote can be fetched.
5. HTTPS to `github.com` never asks for a password while GitHub is connected.
6. A repository can be created on GitHub from the app, a local one published, a GitHub one forked.
7. Open pull requests are listed in the left panel with their review and CI state, and can be checked out, opened on GitHub and merged.
8. Repository, branch and commit open on GitHub from their menus.

## Not goals

- Any integration other than `github.com`: no GitLab, Bitbucket, Azure, GitHub Enterprise. Adding or changing a remote still accepts GitHub addresses only; clone still accepts any host; remotes made elsewhere keep working as plain Git remotes.
- A pull request view inside the app (comments, reviews, suggestions, editing title or reviewers after creation). GitKraken has one; it is the largest piece and GitHub's own page does it better. (my call: simplicity)
- Pull request marks in the graph, stacked pull requests, templates, milestones, team reviewers, custom filters.
- Issues, GitHub Actions pages, avatars.
- Choosing an existing SSH key. GitKraken needs a chooser because it does not use the person's SSH setup; memegit runs the person's own `ssh`, which already offers their agent and their default keys. (my call)
- Templates (`.gitignore`, licence, README) when creating a repository; shallow or sparse clone; submodules.
- Separate push addresses, `remote.pushDefault`, `branch.<name>.pushRemote`.
- More than one GitHub account.

## Anti-goals

- **A token that leaks.** Using the sign-in for HTTPS must not put the token anywhere a file, a log, a command line, another host or another program can read it.
- **Slower.** No request to GitHub on the interface's thread, inside a write turn, on a pointer move, per frame or before the first paint. The pull request list costs one request per refresh, not one per pull request.
- **A destructive action without its name on the button.** Deleting a remote branch and merging a pull request say exactly what they will do and to what.
- **Text from GitHub treated as trusted.** Whatever GitHub answers is shown only as plain text on one line, never logged, never as HTML, never as an address to open.

## Constraints (binding on every builder and reviewer)

Existing rules stay in force unless a line here changes them. Changed or new:

1. **The token (changed).** It is kept in the Mac Keychain and nowhere else. It never reaches the interface, the operation log, a step's record, a title, an event or an error. It reaches GitHub's API in the `Authorization` header to the API host only. It reaches Git only as the answer to one password prompt, under Part 2's conditions, through the app's own prompt helper: never in a command line, an environment variable, a file, Git's configuration or a credential helper.
2. **Names to Git.** A remote's name reaches Git only when it is byte for byte one of the names `git remote` lists and does not start with `-`. A branch name sent to a remote is a name the core has just listed, or a new name that passes `git check-ref-format --branch` and the app's own shape check. Names and addresses go after `--`. What the interface sends is compared or validated, never passed raw.
3. **Upstream values are untrusted input.** `branch.<b>.remote` and `branch.<b>.merge` are read, validated (the remote is a listed name; the merge value is `refs/heads/NAME` with a valid name) and only then used; a value that fails means "no upstream".
4. **Owner and repository** come only from a remote's address through the existing check, never from the interface or an answer. An address the app opens in the browser is built by the core from validated parts: `https://github.com/OWNER/REPO`, `…/tree/BRANCH` (each path part percent-encoded), `…/commit/OID` (40 or 64 hex digits), `…/pull/N`.
5. **What is kept from GitHub's answers**: numbers, booleans, known enumeration values, logins that pass `is_login`, names of branches that pass the ref-name shape check, commit ids (hex), and a pull request's title. A title is at most 256 characters after trimming, shown through `oneLine` / `visibleText`, in the list, its tip and the merge dialog only; never logged, never in a notification, never in a step's record.
6. **Requests** go only to the API host in `Endpoints`; no redirect is followed; answers are read up to 4 MiB; the next page is asked by number or by a cursor the answer gave, used only as an opaque value in the next request's body.
7. **Tests** never contact GitHub or any network host, never touch the real Keychain, never read or change `~/.ssh` or the person's real `~/.gitconfig`, never open a browser, never launch the app. The real client id is set, so a careless run would reach GitHub. Test repositories fetch from local folders only (`GIT_ALLOW_PROTOCOL=file` in the tests' Git helper from now on).
8. The person's own SSH setup is never changed or bypassed (unchanged).

## Approaches

**How the sign-in answers HTTPS.** Three ways: (A) the app answers Git's own password prompt through its prompt helper; (B) the app registers itself as a Git credential helper; (C) the app rewrites the remote's address or sends an `http.extraHeader`. Picked A. B writes a helper into configuration and has Git offer the token to every helper in the list on success; C puts the token on a command line or in a file. A adds no configuration and the token crosses one private socket to one child process.

**How the pull request list is read.** REST needs three or more requests per pull request for review and check state; GraphQL gives the list with both in one request to the same host. Picked GraphQL for the list (one request per 50 pull requests), REST for the actions (merge, create).

**How it is built.** Four streams side by side from `main`, each a worktree: sync model; sign-in for HTTPS; repositories on GitHub; pull request panel. They share few files (command registration, generated bindings, the menus' table); those are merged by me in that order.

## Part 1. Push, pull, fetch follow the upstream

```
[Fetch]  [Pull ▾]  [Push]
          ├ Fetch all
          ├ Pull (fast-forward if possible)   ●
          ├ Pull (fast-forward only)
          └ Pull (rebase)
```

**Upstream.** A branch's upstream is its validated `branch.<b>.remote` and `branch.<b>.merge`. The active remote no longer overrides it.

**Push.**
- With an upstream: `git push --porcelain --no-follow-tags -- REMOTE refs/heads/LOCAL:refs/heads/UPSTREAM`.
- Without: a dialog `Push NAME`, two fields: `Remote` (a list of the remotes, the active one chosen) and `Branch name` (the local name). `Push` pushes with `--set-upstream`. Enter accepts. With one remote and a free name the dialog still shows: the person sees where the branch goes the first time. (GitKraken: "prompt you to name and create it".)
- Force: unchanged, `--force-with-lease=<ref>:<oid>` offered only after a rejection, behind its confirmation. (GitKraken offers a plain force push; the lease is safer.)
- The tooltip names the target: `Push main to origin/main`, or `Push main… (choose where)`.

**Pull.**
- With an upstream: `git pull MODE -- REMOTE refs/heads/UPSTREAM`, MODE being `--no-rebase --ff` (fast-forward if possible), `--ff-only`, or `--rebase`. The person's `pull.rebase` / `pull.ff` no longer decide: the app's saved choice does. (my call: GitKraken's way; one place to look)
- Without: Pull is disabled, tip `NAME has no upstream. Set one from its menu.`
- The split button's main part runs the saved default; the arrow opens the four entries; choosing a pull entry runs it and a small `Set as default` control beside each sets the default (saved in Settings as `pull_mode`, default fast-forward if possible; also in the Settings dialog).
- A branch that is not checked out still pulls by fast-forward only, from its upstream.

**Fetch.** The toolbar's Fetch, `Fetch all` and auto fetch run `git fetch --all --prune`. `Fetch NAME` on a remote's menu fetches that one, pruned. With no remote: disabled as today.

**Set upstream.** On a local branch's menu and the palette: `Set upstream…` opens a dialog with `Remote` and `Branch` (the remote's branches, the same name first; typing a name not in the list is allowed and means "will be created by the next push"). It runs `git branch --set-upstream-to=REMOTE/NAME -- LOCAL` when the remote branch exists, else writes the two settings with `git config`. `Remove upstream` (shown when one is set) runs `git branch --unset-upstream -- LOCAL`. Both are steps that can be undone.

**Delete a remote branch.** `Delete origin/x…` on a remote branch's menu. The dialog says `Delete x on origin? This removes the branch on the server for everyone. memegit cannot undo it.` and, when a local branch tracks it, names that branch and says it is kept. The button is `Delete origin/x`. It runs `git push --porcelain -- REMOTE :refs/heads/NAME`, with a lease on the commit id the app last saw (`--force-with-lease=refs/heads/NAME:OID`) so a branch that moved since is not deleted. Refused for the remote's `HEAD` pointer.

**Drag.** A local branch dropped on a remote branch offers `Push LOCAL to REMOTE/NAME` in the drop menu (does not change the upstream), beside what the menu has today.

**The active remote** keeps its chip, its menu entry and the double-click. It is now only a default: chosen in the first-push dialog and the set-upstream dialog, used by `Push tag`, and the repository for a new pull request when the current branch has no upstream. The tooltips stop saying it decides.

**Pull requests follow.** A pull request's repository is the remote the current branch pushes to (its upstream's remote; the active remote when it has none), through the existing check.

**Ahead and behind** are unchanged (they already count against the upstream).

## Part 2. The GitHub sign-in answers HTTPS

When connected, a fetch, pull, push or clone to an `https://github.com/…` address does not ask the person anything.

**How.** For such a run the core starts Git with `-c credential.helper=` (an empty value, last in order, empties the list of credential helpers for this run, so none is asked and none is told the token) and `-c credential.https://github.com.username=x-access-token`. Git then asks one question through the app's prompt helper. The hub answers it itself, with the token from the Keychain, **only when all of these hold**; otherwise the question goes to the person as today, with no token:

1. GitHub is connected and the Keychain gives a token.
2. The address the core started this run for (read by the core from the remote, or typed for a clone and accepted by the clone check) is accepted by the existing GitHub address check as an `https` address.
3. The question is byte for byte `Password for 'https://x-access-token@github.com': `.
4. The run was started by the core with the two settings above, and is marked so when its prompt token is issued (the mark comes from the core, never from the helper or the interface).
5. The repository's own configuration (its local and per-worktree files, with any file they include) sets nothing that changes how Git connects or authenticates: no key under `http.`, `url.`, `credential.`, `include.`, `includeIf.`, no `core.askPass`, `core.gitProxy`, `core.sshCommand`, and no `remote.<name>.proxy`. A clone has no such file yet. The person's own global and system settings are theirs and are honoured. (A downloaded folder can carry a `.git/config` that points Git at a proxy with checks off; the token must not go there.)
6. This run has not been answered with the token before (one answer per run: a second question means GitHub refused it).

When condition 5 fails the person gets one notice, not a password dialog loop: `This repository's own Git settings change how it connects. memegit will not use your GitHub sign-in here.` and the run proceeds as it would have before this work.

**When GitHub refuses the token** (revoked, expired, or an organisation that restricts apps): the run fails with a notice, `GitHub refused your sign-in for this repository. Connect again, or ask the organisation to allow memegit.`, with a `Connect…` button; the sign-in is not dropped on Git's word alone (only the API's 401 drops it, as today).

**Not connected, HTTPS to GitHub:** before a foreground run starts, the notice `Connect to GitHub to use HTTPS without a password.` with `Connect…` is shown once per repository per app run; the run itself goes on as today (the person's own credential helper, or the prompt).

**Auto fetch** uses the same path: with a token and the conditions met it now works over HTTPS; it still never raises a dialog.

**SSH** is unchanged.

**Profile button.** At the right end of the toolbar: `Sign in` when not connected (opens the Connect dialog), the GitHub login when connected (opens Settings at the GitHub section). The login is shown through `oneLine`.

**Settings, GitHub section** gains one line under the account: `HTTPS to github.com uses this sign-in.`

## Part 3. Repositories on GitHub

**New repository.** The existing `New…` gains a dialog with two choices:
- `Local only`: a folder, as today.
- `On GitHub`: a folder; `Owner` (the account first, then the organisations seen among the person's repositories); `Name` (prefilled from the folder's name; letters, digits, `.`, `-`, `_`, 1 to 100, not `.` or `..`); `Description` (optional, at most 350 characters); `Private` (ticked: private is the default; GitKraken's default is not stated, private is the safe one). `Create` runs `git init`, creates the repository on GitHub empty (no README: the first push must not conflict), and adds it as `origin` with the HTTPS address when no SSH key is set up in the app, the SSH address when one is. Nothing is pushed: there is no commit yet.

**Publish.** `Publish to GitHub…` in the palette and on the REMOTE heading's menu, for an open repository: the same form without the folder. Creates the repository, adds the remote (`origin` when free, else the form asks for a name), and when the current branch has a commit pushes it and sets its upstream. A failure after creation says what exists: `OWNER/NAME was created on GitHub, but the push failed. Push again from the toolbar.`

**Fork.** `Fork on GitHub…` on the menu of a remote whose address is a GitHub one: asks GitHub to fork it into the person's account, waits until it exists (up to 30 s, with Cancel; after that: `The fork is still being made. Add it from "Add a remote" in a minute.`), and adds it as a remote named after the person's login (the form shows the name and lets it be changed; refused when taken). The active remote does not change.

**Add a remote.** The repository picker gains a first group, `Related`, when the repository has a GitHub remote: the repository it was forked from, if any, and its forks (the first 100). GitKraken offers forks here.

**Open on GitHub.** `Open on GitHub` on a remote's menu (the repository), a remote branch's menu and a local branch's with an upstream (the branch), and a commit's menu (the commit, on the active remote's repository; shown only when a GitHub remote exists). The core builds the address (constraint 4).

**Refusals** from GitHub are shown as the app's own sentences by kind (name taken; not allowed in that organisation; the sign-in lacks permission; rate limit; anything else `GitHub did not accept that.`), never GitHub's text.

## Part 4. Pull requests in the left panel

```
▾ PULL REQUESTS        Mine ▾   3
   ✓ #128  Fix the radius of chips            dino
   ● #131  Nest remote branches               ana       draft
   ✕ #119  Faster first paint                 dino
```

- A new section in the left panel, under REMOTE, shown when the repository that pull requests belong to (Part 1) is on GitHub and GitHub is connected. Not connected: one line, `Connect to GitHub to see pull requests`, which opens the Connect dialog.
- **A line:** a state mark, `#N`, the title, the author's login, `draft` when it is one. The state mark has three values, as GitKraken's: ready (checks passed and approved, or checks passed and no review asked), waiting (checks running, or a review pending), blocked (a check failed or changes were requested); with a spoken name each (`ready`, `waiting`, `blocked`). The tip gives head and base: `feature/x into main`.
- **Filter:** `Mine` (authored by the signed-in login; the default) or `All`. Saved per repository for the app's run.
- **What is listed:** open pull requests of that repository, newest first, the first 100; a last line `More on GitHub…` opens the repository's pull request page when there are more.
- **Refresh:** when the section is first shown, after fetch, pull, push, auto fetch, sign-in, creating or merging a pull request, and from `Refresh` on the section's menu. Never on a timer of its own. One GraphQL request per refresh; answers kept in memory only; an older answer never replaces a newer one.
- **Click** selects the pull request's head commit in the graph when the graph has it. **Double-click** checks it out.
- **Menu:** `Check out`, `Open on GitHub`, `Merge…`, `Copy number`.
  - **Check out.** Head in this repository: the same as switching to its remote branch (a local branch tracking it). Head in a fork: `git fetch -- REMOTE refs/pull/N/head:refs/heads/pr/N` then switch to `pr/N`; the branch name is built by the app from the number only.
  - **Merge…** opens a dialog: `Merge #N into BASE on GitHub?`, the title, a choice of `Create a merge commit` / `Squash and merge` / `Rebase and merge` (only those the repository allows; the first allowed is chosen), and the button `Merge #N`. It sends the head commit id the list showed, so a pull request that moved since is refused: `#N changed on GitHub. Refresh and look again.` Blocked or draft: the button is disabled with the reason (`Checks have failed`, `Changes were requested`, `This is a draft`); GitHub's own refusal (branch protection) gives `GitHub did not allow this merge.` After a merge: a notice with `Fetch` on it; nothing local is changed or deleted.
- **Creating** a pull request (existing dialog) gains `Into repository` when the repository on GitHub is a fork: the fork itself or the one it was forked from (the default), so a fork can propose to its parent. The `+` on the section's heading opens the dialog.
- The number chips in the toolbar stay.

## Exact words

Buttons and entries: `Fetch all`, `Pull (fast-forward if possible)`, `Pull (fast-forward only)`, `Pull (rebase)`, `Set as default`, `Set upstream…`, `Remove upstream`, `Fetch NAME`, `Delete REMOTE/NAME…`, `Delete REMOTE/NAME`, `Push LOCAL to REMOTE/NAME`, `Sign in`, `Connect…`, `Local only`, `On GitHub`, `Publish to GitHub…`, `Fork on GitHub…`, `Related`, `Open on GitHub`, `PULL REQUESTS`, `Mine`, `All`, `Check out`, `Merge…`, `Merge #N`, `Copy number`, `Refresh`, `More on GitHub…`, `Create a merge commit`, `Squash and merge`, `Rebase and merge`, `Into repository`.

Sentences are those quoted in the parts above, verbatim.

## Left to the builder

- The mechanics: how a run is marked for the sign-in's answer, how the repository's own configuration is read for condition 5 (it must be a fresh read at the run's start, inside the same turn as the run), the GraphQL query's exact text, how "the repository allows this merge method" is read (it may ride the same list request).
- Whether `-c credential.helper=` empties helpers set under `credential.<url>.helper` too on the Git versions the app supports; if it does not, find the setting that does, and prove it with a test in which a recording helper is configured at every level and is never run.
- Dialog layout, within the app's existing dialog patterns; icons drawn for the app.
- Steps, previews and undo for each new write, following the existing patterns (a remote deletion and a merge on GitHub are not undoable and say so).
- Tests: at least every condition of Part 2 one by one (each alone failing means no token), the recording-helper test, a tainted repository configuration of each family, upstream values that fail validation, both arrival orders for the list's refresh, the lease on a remote branch deletion, a merge refused because the head moved.
- Smoke lists in `docs/smoke/`, one per part, using only throwaway folders and never the person's settings.

## Known limits, accepted

- Organisations that restrict apps must approve memegit before its sign-in works for their repositories, over the API and over HTTPS alike.
- The owners offered when creating a repository are the account and the organisations seen in its repository list; an organisation with no repository yet is not offered.
- A pull request whose head is in a fork is checked out as `pr/N` with no upstream: it can be read and built, not pushed back.
- The list shows the first 100 open pull requests.
- Review and check state are as fresh as the last refresh.
- A person whose Git settings said "pull rebases" must choose `Pull (rebase)` once as the default.

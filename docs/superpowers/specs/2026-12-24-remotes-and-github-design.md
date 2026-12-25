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
3. **Upstream values are untrusted input.** `branch.<b>.remote` and `branch.<b>.merge` are read, validated (the remote is a listed name, or exactly `.` for a local branch; the merge value is `refs/heads/NAME` with a valid name) and only then used; a value that fails means "no upstream".
4. **Owner and repository** come only from a remote's address through the existing check, never from the interface or an answer. An address the app opens in the browser is built by the core from validated parts: `https://github.com/OWNER/REPO`, `…/tree/BRANCH` (each path part percent-encoded), `…/commit/OID` (40 or 64 hex digits), `…/pull/N`, `…/pulls`. The opener itself parses what it is given back into one of these shapes and refuses anything else, including GitHub's own routes (`login`, `settings`, …) in the owner's place.
5. **What is kept from GitHub's answers**: numbers, booleans, known enumeration values, logins that pass `is_login`, repository names that pass the app's shape check (a fork's, a parent's), names of branches that pass the ref-name shape check, commit ids (hex), and a pull request's title. A title is at most 256 characters after trimming, shown through `oneLine` / `visibleText`, in the list, its tip and the merge dialog only; never logged, never in a notification, never in a step's record.
6. **Requests** go only to the API host in `Endpoints`; no redirect is followed; answers are read up to 4 MiB; the next page is asked by number or by a cursor the answer gave, used only as an opaque value in the next request's body.
7. **Tests** never contact GitHub or any network host, never touch the real Keychain, never read or change `~/.ssh` or the person's real `~/.gitconfig`, never open a browser, never launch the app. The real client id is set, so a careless run would reach GitHub. Test repositories fetch from local folders only (`GIT_ALLOW_PROTOCOL=file` in the tests' Git helper from now on).
8. The person's own SSH setup is never changed or bypassed (unchanged).

## Approaches

**How the sign-in answers HTTPS.** Three ways: (A) the app answers Git's own password prompt through its prompt helper; (B) the app registers itself as a Git credential helper; (C) the app rewrites the remote's address or sends an `http.extraHeader`. Picked A. B writes a helper into configuration and has Git offer the token to every helper in the list on success; C puts the token on a command line or in a file. A adds no configuration and the token crosses one private socket to one child process.

**How the pull request list is read.** REST needs three or more requests per pull request for review and check state; GraphQL gives the list with both in one request to the same host. Picked GraphQL for the list (one request for the first 100 open pull requests, with the repository's allowed merge methods and its parent), REST for the actions (merge, create). A GraphQL answer that carries an `errors` list is a failure.

**How it is built.** First one small shared commit on `main` (the things more than one stream needs: a validated upstream and "which repository do pull requests belong to" in one place, a slot for a menu on a section's heading, a PUT request, the run's sign-in mark as an unused field, table lengths that are derived, not written). Then four streams side by side, each a worktree: sync model; sign-in for HTTPS; repositories on GitHub; pull request panel; merged by me in that order.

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
- With an upstream: two runs in one step, as GitKraken describes its own pull (`git fetch && git merge`). First `git fetch --prune -- REMOTE`; then, onto the upstream's remote-tracking branch, the app's existing merge with `--ff` (fast-forward if possible), with `--ff-only` (fast-forward only), or the app's existing rebase (rebase). A conflict is handled by the existing conflict flow. When the fetch fails nothing else runs. The person's `pull.rebase` / `pull.ff` no longer decide: the app's saved choice does. The setting `Fast-forward merges when possible` does not apply to a pull. (my call: one place to look; and only the fetch talks to the server, which Part 2 needs)
- Without: Pull is disabled, tip `NAME has no upstream. Set one from its menu.`
- The Pull button runs the saved default; the arrow beside it opens the four entries, the default one marked `(default)`; choosing a pull entry runs it once. The default is changed in Settings: `Default pull`, saved as `pull_mode`, fast-forward if possible at first. (GitKraken sets the default from the dropdown; one setting in one place is simpler.)
- A branch that is not checked out still pulls by fast-forward only, from its upstream.
- An upstream that is a local branch (`branch.<b>.remote` is `.`) keeps working: Pull merges or rebases onto that branch with the chosen mode and fetches nothing; Push asks where to push each time and leaves the upstream as it is.

**Fetch.** The toolbar's Fetch, `Fetch all` and auto fetch fetch every remote, one run per remote (`git fetch --prune -- NAME`), in the list's order; one remote failing does not stop the others, and the notice names those that failed. `Fetch NAME` on a remote's menu fetches that one. With no remote: disabled as today. (One run per remote, not `--all`: each run then has one address, which Part 2 needs.)

**Set upstream.** On a local branch's menu and the palette: `Set upstream…` opens a dialog with `Remote` and `Branch` (the remote's branches, the same name first; typing a name not in the list is allowed and means "will be created by the next push"). It runs `git branch --set-upstream-to=REMOTE/NAME -- LOCAL` when the remote branch exists, else writes the two settings with `git config`. `Remove upstream` (shown when one is set) runs `git branch --unset-upstream -- LOCAL`. Both are steps that can be undone.

**Delete a remote branch.** `Delete origin/x…` on a remote branch's menu. The dialog says `Delete x on origin? This removes the branch on the server for everyone. memegit cannot undo it.` and, when a local branch tracks it, names that branch and says it is kept. The button is `Delete origin/x`. It runs `git push --porcelain -- REMOTE :refs/heads/NAME`, with a lease on the commit id the app last saw (`--force-with-lease=refs/heads/NAME:OID`) so a branch that moved since is not deleted. Refused for the remote's `HEAD` pointer.

**Drag.** A local branch dropped on a remote branch offers `Push LOCAL to REMOTE/NAME` in the drop menu (does not change the upstream), beside what the menu has today.

**The active remote** keeps its chip, its menu entry and the double-click. It is now only a default: chosen in the first-push dialog and the set-upstream dialog, used by `Push tag`, and the repository for a new pull request when the current branch has no upstream. The tooltips stop saying it decides.

**Pull requests follow.** A pull request's repository is the remote the current branch pushes to (its upstream's remote; the active remote when it has none), through the existing check.

**Ahead and behind** are unchanged (they already count against the upstream).

## Part 2. The GitHub sign-in answers HTTPS

When connected, a fetch, a push or a clone to an `https://github.com/…` address does not ask the person anything. (A pull's server half is a fetch.)

**Which runs.** Only runs the core starts that do nothing but talk to the server: `fetch` of one remote, `push`, `clone`. Never a run that merges, rebases, checks out or commits in an existing repository: those can start programs the repository names (hooks, filters, a file-system monitor), and a program inside a run could ask the same question Git asks.

**When a run is eligible** (decided by the core before it starts the run, inside the same turn; if any fails the run is started exactly as before this work, with the person's own credential helpers and prompts, and no token):

1. GitHub is connected and the Keychain gives a token.
2. The address this run will use (for a push, the address Git pushes to, which a `pushurl` can change; for a clone, the typed address after the clone check) is exactly `https://github.com/OWNER/REPO` with an optional `.git`: host in lower case, no user, no port, accepted by the existing GitHub address check.
3. The repository's own configuration (its local and per-worktree files and any file they include; read fresh, in one `git config --show-scope` call keeping the `local` and `worktree` scopes) sets nothing that changes where Git connects, what it sends, or what it runs during a fetch or push: no key under `http.`, `url.`, `credential.`, `include.`, `includeIf.`, `protocol.`, `bundle.`, `maintenance.`, `trace2.`; none of `core.askPass`, `core.gitProxy`, `core.sshCommand`, `core.alternateRefsCommand`, `core.fsmonitor`, `extensions.partialClone`, `fetch.bundleURI`, `transfer.bundleURI`, `gc.recentObjectsHook`; for any remote, no `proxy`, `vcs`, `promisor`, `partialclonefilter`, `uploadpack`, `receivepack`. A clone has no such file yet. The person's own global and system settings are theirs and are honoured. (A downloaded folder can carry a `.git/config` that points Git at a proxy with checks off; the token must not go there.) When only this condition fails the person gets one notice per repository per app run: `This repository's own Git settings change how it connects. memegit will not use your GitHub sign-in here.`

4. For a push: the hooks folder Git would use (`core.hooksPath` from any scope, else the repository's `hooks`) holds no `pre-push` and no `reference-transaction` file. Git runs those inside the push; Git LFS and husky install one. With one present the push is started as before this work, with the notice `This repository runs its own program when you push. memegit will not use your GitHub sign-in for pushes here.` (once per repository per app run). (Settled while building: otherwise an LFS upload inside a sign-in push would be refused and the push would fail where it worked before.)

**A clone is two runs.** An eligible clone first clones without checking out (the sign-in run, no hooks), then checks the files out in a second, plain run with the person's own settings, helpers and prompts. Both are one step for the person. So the person's filters (Git LFS) and template hooks never run inside a sign-in run. A clone that is not eligible is one run, as before.

**The answer is spent first.** Every eligible run is started with `http.proactiveAuth=basic`: Git then asks for the credential before its first request, so the transport takes the run's one answer before anything else in the run could ask, for a public repository too. A run is eligible only when the installed Git honours that setting. (Settled by the security review: without it, the answer stayed unspent on a public repository and a program the repository's settings named, started by the fetch's automatic maintenance, could take it.)

**How an eligible run is started.** With these settings on the command line, after every other setting, so they win: `http.proactiveAuth=basic` and `http.emptyAuth=false`, each also for the run's exact address (a person's address-specific setting would otherwise win); for a fetch and a clone `maintenance.auto=false` and `gc.auto=0`; `credential.helper=` (empty: empties the list of credential helpers, so none is asked and none is told the token), `credential.useHttpPath=false` and `credential.https://github.com.useHttpPath=false`, `credential.https://github.com.username=x-access-token`, `http.sslVerify=true` and the same for the run's exact address (`http.ADDRESS.sslVerify=true`: an address-specific setting of the person's would otherwise win); for a fetch and a clone also `core.hooksPath=/dev/null` and `--no-recurse-submodules`; for a push also `push.recurseSubmodules=no`. From the run's environment are removed `GIT_SSL_NO_VERIFY` every `GIT_TRACE*` variable, `GIT_CURL_VERBOSE`, `SSLKEYLOGFILE` (a trace or a key log would let the token be read from a file) and configuration injected through `GIT_CONFIG_COUNT` and its keys and values. The run's prompt token is marked "sign-in" by the core when it is issued.

**How the question is answered.** Git then asks one question through the app's prompt helper. For a run marked "sign-in" the hub never raises a dialog. It answers with the token when the question is byte for byte `Password for 'https://x-access-token@github.com': ` (50 bytes) and it is this run's first question; any other question, and any later question, is refused silently. So a fetch runs no hook at all, and in a push the one answer is spent when Git connects, which is before Git runs `pre-push` or any other hook; a hook that asks gets nothing.

**When it does not work.** A sign-in run that fails after a refused or unexpected question, or that was answered and then fails with Git reporting `Authentication failed` or a 403 from the server (a revoked token; an organisation that restricts apps), ends with one notice, `memegit could not sign in to GitHub for this run. Connect again, or ask the organisation to allow memegit.`, with a `Connect…` button. One case is told apart: a push that GitHub refuses because the account cannot write to the repository (its `Permission to … denied to …` line) ends with `GitHub refused this push: your account cannot write to this repository. Fork it with Fork on GitHub… on the remote's menu, then push to your fork.` and no `Connect…`, since connecting again would not help. The sign-in is not dropped on Git's word alone (only the API's 401 drops it, as today). Auto fetch behaves as for any failure: the first failure of a streak shows its one notice (here with `Connect…`), and the status bar's `Auto fetch failing` covers the rest, as today.

**Not connected, HTTPS to GitHub:** before a foreground run starts, the notice `Connect to GitHub to use HTTPS without a password.` with `Connect…` is shown once per repository per app run; the run itself goes on as today.

**Auto fetch** uses the same path: an eligible run now works over HTTPS; it still never raises a dialog.

**SSH** is unchanged.

**Profile button.** At the right end of the toolbar: `Sign in` when not connected (opens the Connect dialog), the GitHub login when connected (opens Settings at the GitHub section). The login is shown through `oneLine`.

**Settings, GitHub section** gains one line under the account: `HTTPS to github.com uses this sign-in.`

## Part 3. Repositories on GitHub

**New repository.** The existing `New…` gains a dialog with two choices:
- `Local only`: a folder, as today.
- `On GitHub`: a folder; `Owner` (the account first, then the organisations seen among the person's repositories); `Name` (prefilled from the folder's name; letters, digits, `.`, `-`, `_`, 1 to 100, not `.` or `..`); `Description` (optional, at most 350 characters); `Private` (ticked: private is the default; GitKraken's default is not stated, private is the safe one). `Create` runs `git init`, creates the repository on GitHub empty (no README: the first push must not conflict), and adds it as `origin` with the HTTPS address when no SSH key is set up in the app, the SSH address when one is. Nothing is pushed: there is no commit yet.

**Publish.** `Publish to GitHub…` in the palette and on the REMOTE heading's menu, for an open repository: the same form without the folder. Creates the repository, adds the remote (`origin` when free, else the form asks for a name), and when the current branch has a commit pushes it and sets its upstream. A failure after creation says what exists: `OWNER/NAME was created on GitHub, but the push failed. Push again from the toolbar.` Publish sets the branch's upstream to the new remote before it pushes, so that is true whatever the branch followed before. When the push failed because the sign-in was refused (Part 2), the same sentence is followed by the sign-in sentence and the notice carries `Connect…`.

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
  - **Merge…** opens a dialog: `Merge #N into BASE on GitHub?`, the title, a choice of `Create a merge commit` / `Squash and merge` / `Rebase and merge` (only those the repository allows; all three when GitHub does not say; the first allowed is chosen), and the button `Merge #N`. It sends the head commit id the list showed, so a pull request that moved since is refused: `#N changed on GitHub. Refresh and look again.` Blocked or draft: the button is disabled with the reason (`Checks have failed`, `Changes were requested`, `This is a draft`); GitHub's own refusal (branch protection) gives `GitHub did not allow this merge.` After a merge: a notice with `Fetch` on it; nothing local is changed or deleted.
- **Creating** a pull request (existing dialog) gains `Into repository` when the repository on GitHub is a fork: the fork itself or the one it was forked from (the default), so a fork can propose to its parent. The `+` on the section's heading opens the dialog.
- The number chips in the toolbar stay.

## Exact words

Buttons and entries: `Fetch all`, `Pull (fast-forward if possible)`, `Pull (fast-forward only)`, `Pull (rebase)`, `(default)`, `Default pull`, `Set upstream…`, `Remove upstream`, `Fetch NAME`, `Delete REMOTE/NAME…`, `Delete REMOTE/NAME`, `Push LOCAL to REMOTE/NAME`, `Sign in`, `Connect…`, `Local only`, `On GitHub`, `Publish to GitHub…`, `Fork on GitHub…`, `Related`, `Open on GitHub`, `PULL REQUESTS`, `Mine`, `All`, `Check out`, `Merge…`, `Merge #N`, `Copy number`, `Refresh`, `More on GitHub…`, `Create a merge commit`, `Squash and merge`, `Rebase and merge`, `Into repository`.

Sentences are those quoted in the parts above, verbatim.

## Left to the builder

- The mechanics: where the run's sign-in mark and "answered once" live in the prompt hub, how the hub is given the token after start-up, the GraphQL query's exact text (a working one is in the builder check, `.superpowers/sdd/remotes-builder-check.md`).
- A test in which a recording credential helper is configured at every level (global, local, included, per-worktree, URL-specific) and is never run by an eligible run, and one in which a hook that runs the prompt helper with the exact question during a push gets nothing. (Checked by experiment on Git 2.54: the empty `credential.helper` given last empties every level.)
- Dialog layout, within the app's existing dialog patterns; icons drawn for the app.
- Steps, previews and undo for each new write, following the existing patterns (a remote deletion and a merge on GitHub are not undoable and say so).
- Tests: at least every condition of Part 2 one by one (each alone failing means no token and a run started as before), a repository configuration of each listed family, a question that differs by one byte, a second question, upstream values that fail validation, both arrival orders for the list's refresh, the lease on a remote branch deletion, a merge refused because the head moved.
- Smoke lists in `docs/smoke/`, one per part, using only throwaway folders and never the person's settings.

## Known limits, accepted

- Organisations that restrict apps must approve memegit before its sign-in works for their repositories, over the API and over HTTPS alike.
- The owners offered when creating a repository are the account and the organisations seen in its repository list; an organisation with no repository yet is not offered.
- A pull request whose head is in a fork is checked out as `pr/N` with no upstream: it can be read and built, not pushed back.
- The list shows the first 100 open pull requests.
- A `Cancel` pressed in the instant after the core has begun creating a pull request, before the dialog has heard it and shows `Creating…`, is too late: the pull request is created. A request sent to GitHub cannot be taken back, and closing the window would cost a round trip on every create.
- Review and check state are as fresh as the last refresh.
- A person whose Git settings said "pull rebases" must choose `Pull (rebase)` once as the default.
- An eligible fetch runs no hooks (`reference-transaction`, `pre-auto-gc`) and does not fetch submodules; an eligible push does not push submodules on demand.
- A fetch of a public repository now sends the sign-in to GitHub too (over a checked connection); with a revoked sign-in such a fetch fails with the sign-in notice until the person connects again or disconnects.
- An eligible fetch does no automatic maintenance; the next plain Git command does it.
- A repository set up as a partial clone, or with bundle addresses, does not use the sign-in.
- A clone that used the sign-in checks its files out with a second run, so a `post-checkout` hook from Git's template folder does not run for it.
- A push in a repository with a `pre-push` or `reference-transaction` hook (Git LFS, husky) does not use the sign-in: it works as before this work.
- A person who gives Git a proxy through `GIT_CONFIG_COUNT` in the environment loses it on sign-in runs; one in `~/.gitconfig` or `HTTPS_PROXY` is kept.
- Each run that talks to a server starts one more short `git config` read first.
- A person who turned certificate checks off for Git globally gets Git's certificate error on eligible runs: the sign-in is never sent unchecked.
- An address written `https://GitHub.com/…`, or with a user or a port, is not eligible: it works as before this work.
- A repository's hooks and settings can run programs as the person, as with Git itself; what this design guarantees is narrower: memegit does not hand such a program the token.

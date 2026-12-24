# Remotes and GitHub Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Push and pull follow each branch's upstream, HTTPS to GitHub uses the GitHub sign-in, repositories can be created, published and forked on GitHub, and open pull requests are listed and acted on in the left panel.

**Architecture:** One small foundation task lands on `main` first: the shared pieces more than one stream needs, with no change in behaviour. Then four streams are built side by side in their own worktrees from that commit and merged in order: **S** sync model (Tasks 2, 3), **H** sign-in for HTTPS (Tasks 4, 5), **R** repositories on GitHub (Tasks 6, 7), **P** pull request panel (Tasks 8, 9). In each stream the first task is the core and its commands, the second the interface. A stream changes only the files of its own tasks; a shared table or registration list gets one added line per item, never a reordering.

**Tech Stack:** Rust (core `crates/core`, commands `src-tauri`, prompt helper `crates/askpass`), Tauri 2, React 19 + TypeScript, Vitest. No new crate, no new npm package.

**Spec:** `docs/superpowers/specs/2026-12-24-remotes-and-github-design.md`. Read it first; it is the authority. Its "Exact words" and the sentences quoted in its parts are used verbatim. The builder check with file and line references for the places to change and a working GraphQL query: `.superpowers/sdd/remotes-builder-check.md` in the main checkout (`/Volumes/Development/apps/memegit`).

## Global Constraints

- The design's "Constraints" 1 to 8 bind every task, verbatim. In short: the token is in the Keychain and reaches Git only as the answer to one exact question under Part 2's conditions, never a command line, environment variable, file, configuration, log, event, error or the interface; names reach Git only when byte for byte listed (or a new name that passes `git check-ref-format --branch` and the app's shape check), after `--`; upstream values are validated before use; owner and repository come only from a remote's address through the existing check; addresses the app opens are built by the core from validated parts; from GitHub's answers only the listed kinds of value are kept, a title at most 256 characters, shown through `oneLine` / `visibleText`, never logged or put in a notification or a step's record; requests go only to the API host in `Endpoints`, no redirect followed, answers read up to 4 MiB.
- **Tests never contact GitHub or any network host**, never touch the real Keychain, never read or change `~/.ssh` or the real `~/.gitconfig`, never open a browser, never launch the app. The real client id is set: a careless run WOULD reach GitHub. API tests use the existing local test server and `MemoryStore`; the opener is the existing seam. A test repository's remote is a local folder at every moment a network-capable Git command runs; a remote's address may read as GitHub only when no such command runs, or with a local `pushurl` / explicit local address as the existing tests do.
- No request to GitHub on the interface's thread, inside a write turn, on a pointer move, per graph frame or before the first paint. Building a menu or the palette makes no call to the core.
- Every new write is a step with a preview and, where it can be undone, an undo, following the existing tables; a remote deletion and a merge on GitHub cannot be undone and say so.
- `src/ipc/bindings.ts` is generated: run `npm run bindings`, never edit it by hand.
- Exact words: the design's, verbatim. Reference names, paths, addresses, logins and titles reach the screen, a tip or a spoken name only through `oneLine` / `visibleText`. Colours from existing tokens; icons drawn for this app.
- Checks before a task is reported done: `source "$HOME/.cargo/env"`; `npm run bindings` (say whether `src/ipc/bindings.ts` changed); `npm run check` (exit 0; report the counts and the bundle size). The bench is run by the controller after merging.
- Each stream's interface task writes its smoke list `docs/smoke/milestone-17-<stream>.md` (`sync`, `sign-in`, `repositories`, `pull-requests`): steps a person can follow, using only a throwaway folder made by a script that touches nothing else.

## Review Focus

1. A branch whose upstream names a remote that no longer exists, a name starting with `-`, a merge value that is not `refs/heads/NAME`, or `.` → treated as no upstream (or a local upstream for `.`); nothing of it reaches Git or a sentence raw. Test in Task 1.
2. `Fetch all` with two HTTPS GitHub remotes where one is refused → the other is still fetched; the notice names the one that failed; a run never gets an answer meant for another run. Tests in Tasks 2 and 4.
3. The sign-in disappears between the eligibility check and Git's question (disconnect, Keychain refuses) → the question is refused silently, the run fails with the design's notice, no dialog, no token. Test in Task 4.
4. Creating a repository on GitHub fails after the local `git init` (name taken, organisation refuses, network gone) → the local repository exists and is opened, no remote is added, the sentence says what exists; nothing is half-configured. Test in Task 6.
5. A pull request list answer arrives after the repository's remote, the account or the filter changed, or the tab closed; a title with control or direction-override characters or 10,000 characters; a head branch name that is not a valid ref name → an older answer never replaces a newer one, the title is cut and shown marked, the entry with an invalid name is left out. Tests in Tasks 8 and 9.

---

### Task 1: Foundation (lands on main before the streams; no change in behaviour)

**Files:**
- Create: `crates/core/src/read/upstream.rs`, `crates/core/src/write/net.rs`
- Modify: `crates/core/src/read/mod.rs`, `crates/core/src/write/mod.rs`, `crates/core/src/write/remote_ops.rs` and `background_fetch.rs` (only to route existing fetch, push and clone runs through `net_plan`), `crates/core/src/github/http.rs` (a PUT), `crates/core/src/write/preview.rs` and `crates/core/src/steps/spec.rs` (derived lengths), the Git helpers of the tests in `crates/core` and `src-tauri` (`GIT_ALLOW_PROTOCOL=file`), `src/features/refs/RefsPanel.tsx` (a heading slot), their tests

**Interfaces (produced; later tasks rely on these exact names):**

```rust
// crates/core/src/read/upstream.rs
pub enum Upstream { Remote { remote: String, branch: String }, Local { branch: String } }
/// The validated upstream of a local branch (design, constraint 3); `None` when unset or invalid.
pub fn upstream_of(repo: &Repo, local: &str) -> Result<Option<Upstream>>;
/// The remote a branch's pull requests and first push default to: its upstream's remote when that is a remote, else the active remote.
pub fn home_remote(repo: &Repo, local: Option<&str>) -> Result<Option<String>>;

// crates/core/src/write/net.rs
pub enum NetRun { Fetch, Push, Clone }
pub enum NetTarget<'a> { Remote(&'a str), Address(&'a str) }
/// What a run that talks to a server is started with. In this task always plain: no settings, no arguments, nothing removed, `sign_in: false`.
pub struct NetPlan { pub config: Vec<(String, String)>, pub args: Vec<String>, pub env_remove: Vec<String>, pub sign_in: bool }
pub async fn net_plan(runner: &GitRunner, repo_dir: Option<&Path>, run: NetRun, target: NetTarget<'_>) -> NetPlan;
impl NetPlan { pub fn apply(self, cmd: GitCmd) -> GitCmd }   // config last on the command line; args where the run kind needs them
```

- `http.rs`: the request method gains `Put`, with a JSON body as `Post` has.
- `PreviewKey::ALL` and the step kinds' `ALL_KINDS` no longer carry a written length that every addition must edit (derive the length, or assert it from the enum).
- `RefsPanel.tsx`: a section's heading accepts an optional control (a node shown before its count) and an optional menu handler (context menu on the heading); unused by any section yet.
- Every existing fetch, push, clone and background fetch run is built as `net_plan(...).await.apply(cmd)`; the arguments Git receives are byte for byte what they were (a test pins the logged command line of each).

- [ ] **Step 1: Write the failing tests** for `upstream_of` and `home_remote` (Review Focus 1: a remote upstream; `.`; a remote that is not listed; a remote starting with `-`; a merge value `refs/tags/x`, `main`, empty; an unset upstream; `home_remote` with and without an upstream, with no remote at all), for `NetPlan::apply` (plain plan leaves the command unchanged; config goes last), for a PUT against the local test server.
- [ ] **Step 2: Run** them — fail. **Step 3: Implement.**
- [ ] **Step 4: Write the tests** that pin today's command lines for fetch, fetch all, push, push with upstream, clone, background fetch; route the call sites through `net_plan`; they stay green.
- [ ] **Step 5:** derived lengths; the tests' Git helpers set `GIT_ALLOW_PROTOCOL=file`; the heading slot with a test that a section renders a given control and calls the menu handler.
- [ ] **Step 6: Run** `npm run bindings` (no change expected), `npm run check`.
- [ ] **Step 7: Commit** `refactor: shared ground for remotes and GitHub (validated upstream, network run plan, PUT, heading slot)`.

### Task 2 (stream S): Sync model, core and commands

**Files:**
- Modify: `crates/core/src/write/remote_ops.rs`, `background_fetch.rs`, `branch_ops.rs` (upstream), `crates/core/src/read/refs.rs` (`upstream_on` no longer gated by the active remote), `crates/core/src/read/pull_request.rs` (the repository follows `home_remote`), `crates/core/src/write/preview.rs`, `crates/core/src/steps/` (spec, engine, wrap), `src-tauri/src/commands/remote.rs`, `src-tauri/src/settings.rs` (`pull_mode`), `src-tauri/src/auto_fetch.rs`, command registration, their tests

**Interfaces:**
- Consumes: `upstream_of`, `home_remote`, `net_plan` (Task 1). Every run that talks to a server stays built through `net_plan(...).apply(cmd)`.
- Produces (commands; names as the bindings will show them): `push_branch(id, branch, to: Option<PushTo { remote, name, set_upstream }>, op_id)`; `pull_branch(id, branch, mode: Option<PullMode>, op_id)` with `PullMode::{FfIfPossible, FfOnly, Rebase}`; `fetch_all(id, op_id)`; `fetch_remote(id, remote, op_id)`; `set_upstream(id, branch, remote, name)`; `unset_upstream(id, branch)`; `delete_remote_branch(id, remote, name, seen_oid)`; the references read gives each local branch its validated upstream kind (remote + name, or local + name) and each remote its branches as today; settings gain `pull_mode` (default `FfIfPossible`).

Behaviour: the design's Part 1, every paragraph. Notes for the core:
- Push with an upstream: `git push --porcelain --no-follow-tags -- REMOTE refs/heads/LOCAL:refs/heads/UPSTREAM`. With `to`: the same to the given remote and name, `--set-upstream` when `set_upstream`. The force-with-lease path is kept as it is, to the same target.
- Pull: one step, two runs (fetch of the upstream's remote, then the existing merge with `--ff` or `--ff-only`, or the existing rebase, onto the upstream's remote-tracking branch as `LOCAL@{upstream}` resolves it). A local upstream: no fetch. A branch not checked out: fetch then fast-forward only by `update-ref`, as today.
- Fetch all: one run per remote in the list's order, each through `net_plan`; a failure is recorded and the next remote runs; the result names the remotes that failed.
- Delete a remote branch: refused for `HEAD`; `git push --porcelain --force-with-lease=refs/heads/NAME:SEEN_OID -- REMOTE :refs/heads/NAME` where the remote and the name are byte for byte listed and `SEEN_OID` equals what the core reads now for `refs/remotes/REMOTE/NAME` (else STALE).
- Set upstream: `git branch --set-upstream-to=REMOTE/NAME -- LOCAL` when the remote branch exists, else the two settings written with `git config`; undo restores the two previous values.

- [ ] **Step 1: Write the failing tests** (local bare repositories as remotes): push follows an upstream on a non-active remote and a differently named upstream; push with `to` sets the upstream; pull in each mode on a behind, an ahead-and-behind and a conflicting branch (fast-forward only refuses the diverged one with Git's sentence; rebase and merge enter the existing conflict state); pull with a local upstream fetches nothing; pull with no upstream is refused; fetch all with one remote whose folder is gone still fetches the other and names the failed one (Review Focus 2); fetch one remote; set, change and unset an upstream with undo; an upstream to a branch not yet on the remote; delete a remote branch, a moved one refused by the lease, `HEAD` refused, a name not listed refused; the pull request context follows the upstream's remote; auto fetch fetches every remote.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p memegit-core`, `cargo test -p memegit`, then `npm run bindings` and `npm run check` (the interface may need the smallest changes to compile against the new commands: keep today's behaviour there; Task 3 does the interface).
- [ ] **Step 5: Commit** `feat(remotes): push and pull follow the upstream; fetch all remotes; set upstream; delete a remote branch`.

### Task 3 (stream S): Sync model, interface

**Files:**
- Modify: `src/features/remotes/Toolbar.tsx`, `push.ts`, `ops.ts`, `autoFetch.ts`, `src/features/actions/repoActions.ts`, `refActions.ts`, `paletteActions.ts`, the drop menu's entries, `src/features/settings/SettingsDialog.tsx`, `src/features/pulls/store.ts` (the key follows the upstream's remote), `src/test/bindings.ts`, their tests
- Create: `src/features/remotes/PushDialog.tsx`, `UpstreamDialog.tsx`, `DeleteRemoteBranchDialog.tsx`, `docs/smoke/milestone-17-sync.md`

- Consumes: Task 2's commands. The Pull button with its arrow uses the existing `Menu` component (as the Git flow button does).

- [ ] **Step 1: Write the failing tests**: Push with an upstream runs at once and its tooltip names the target; without one the dialog opens with the active remote and the branch's name, Enter pushes and sets the upstream; a local upstream asks every time and sets none; Pull runs the saved default, is disabled with the design's tip when there is no upstream, and the arrow lists the four entries with `(default)` on the saved one; `Default pull` in Settings saves; Fetch and `Fetch all` call fetch-all and a partial failure's notice names the remotes; `Fetch NAME` on a remote's menu; `Set upstream…` and `Remove upstream` on a local branch's menu and in the palette; `Delete REMOTE/NAME…` with the design's sentence, the tracked local branch named, the button's exact label, not offered for `HEAD`; a local branch dropped on a remote branch offers `Push LOCAL to REMOTE/NAME`; no tooltip says the active remote decides.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.**
- [ ] **Step 4: Run** `npm run bindings`, `npm run check`. **Step 5: Write** the smoke list.
- [ ] **Step 6: Commit** `feat(remotes): the pull menu, first push asks where, set upstream, delete a remote branch`.

### Task 4 (stream H): The sign-in answers HTTPS, core

**Files:**
- Modify: `crates/core/src/write/net.rs`, `crates/core/src/write/runner.rs`, `crates/core/src/prompt/` (`mod.rs`, `hub.rs`), `crates/core/src/write/background_fetch.rs` (only its prompt mode), `crates/core/src/github/account.rs` (handing the hub the token's source), `src-tauri/src/state.rs`, error kinds and their sentences, their tests
- Do not change: `remote_ops.rs` beyond what `net_plan`'s result needs (stream S is restructuring it), `crates/askpass` (the helper needs nothing new: it must not learn what a sign-in run is).

- Consumes: `net_plan` (Task 1). This task makes it return the eligible plan.
- Produces: `NetPlan { sign_in: true, .. }` for an eligible run, exactly as the design's Part 2 says ("When a run is eligible", "How an eligible run is started", "How the question is answered", "When it does not work"); an error kind for "a sign-in run failed after a refused question" carrying no text of Git's; an event or result flag for "this repository's own settings block the sign-in" and for "HTTPS to GitHub while not connected", each raised at most once per repository per app run (Task 5 shows them).

- [ ] **Step 1: Write the failing tests**: each eligibility condition alone failing gives a plain plan (not connected; the Keychain gives nothing; an address with `GitHub.com`, a user, a port, `http://`, another host; a `pushurl` elsewhere for a push; one test per listed configuration family in the local file, in an included file, in the per-worktree file); an eligible plan has every listed setting last, the fetch and push extras, and removes the listed environment variables; the hub answers the exact question once with the token and refuses a question differing by one byte, a second question, any question after the account disconnected (Review Focus 3), without raising a dialog in every case; a sign-in run never reaches the interface as a prompt; the token is in no log line, no step record, no event, no error (search the captured output for the token's bytes and for its base64 forms); a recording credential helper configured at every level is never run by an eligible `git credential fill` started with the plan's settings; a hook that runs the prompt helper with the exact question after the run's one answer was given gets nothing; background fetch with an eligible plan answers silently and with a plain plan refuses as today.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.**
- [ ] **Step 4: Run** `npm run bindings`, `npm run check`.
- [ ] **Step 5: Commit** `feat(github): the sign-in answers Git's HTTPS question for github.com, and nothing else`.

### Task 5 (stream H): Sign-in, interface

**Files:**
- Modify: `src/features/remotes/Toolbar.tsx` (the profile button only, at the right end), `src/features/github/GithubSection.tsx`, the notices' place for the three new notices, `src/test/bindings.ts`, their tests
- Create: `src/features/github/ProfileButton.tsx`, `docs/smoke/milestone-17-sign-in.md`

- [ ] **Step 1: Write the failing tests**: the profile button says `Sign in` and opens the Connect dialog when not connected, shows the login through `oneLine` and opens Settings at the GitHub section when connected, and makes no call to the core when rendered; each of the three notices (`Connect to GitHub to use HTTPS without a password.`, `This repository's own Git settings change how it connects. memegit will not use your GitHub sign-in here.`, `memegit could not sign in to GitHub for this run. Connect again, or ask the organisation to allow memegit.`) with its `Connect…` button where the design gives one, shown once per repository per app run; the Settings line `HTTPS to github.com uses this sign-in.`; no password dialog is raised for a sign-in run.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.** **Step 4: Run** `npm run bindings`, `npm run check`. **Step 5: Write** the smoke list (it cannot sign in for the person: steps say what to do with their own account and a repository of theirs, and what to see).
- [ ] **Step 6: Commit** `feat(github): a profile button; notices for HTTPS and the sign-in`.

### Task 6 (stream R): Repositories on GitHub, core and commands

**Files:**
- Create: `crates/core/src/github/repos_write.rs` (create, fork, related), `crates/core/src/github/web.rs` (addresses the app opens), `src-tauri/src/commands/github_repos.rs`
- Modify: `crates/core/src/github/mod.rs`, `repos.rs` (owners seen in the list), `src-tauri/src/commands/repo.rs` (init then create), command registration, error kinds, their tests

- Produces (commands): `github_owners(id?)` → the account's login first, then organisation logins seen in the repository list; `github_create(input: NewRepo { folder: Option<path>, owner, name, description, private }, op_id)` for `On GitHub` (with a folder: `git init` there first) and for publish (no folder: the open repository; adds the remote, pushes the current branch with `--set-upstream` when it has a commit); `github_fork(id, remote, name)` (asks for the fork, waits up to 30 s with cancellation, adds the remote); `github_related(id)` → the parent, if any, and the first 100 forks, as owner/repository pairs the app validated; `github_open(id, what: Open::{Repo { remote }, Branch { remote, name }, Commit { oid }})` through the opener seam.
- The remote added uses the SSH address when the app holds an SSH key, else the HTTPS address; both built by the app from the validated owner and name.
- Refusals map to the design's kinds; GitHub's text is never kept.

- [ ] **Step 1: Write the failing tests** (local test server): name and description validation (each bound, `.`, `..`, a control character); create for the account and for an organisation (the right path, the JSON body, `private` true by default in the type); each refusal kind; Review Focus 4 (create fails after `git init`: the repository exists and is returned, no remote, the sentence); publish adds the remote and pushes to a local bare stand-in through the test seam, and a push failure after creation gives the design's sentence; fork: the request, the wait, cancellation, still-not-there after the wait, a taken remote name refused; related: the parent and forks, invalid logins or names left out; each opened address built from validated parts with a branch name percent-encoded part by part and an object id of 40 or 64 hex digits only, anything else refused; nothing opens for a remote that is not on GitHub.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.** **Step 4: Run** `npm run bindings`, `npm run check`.
- [ ] **Step 5: Commit** `feat(github): create, publish and fork a repository; open repository, branch and commit on GitHub`.

### Task 7 (stream R): Repositories on GitHub, interface

**Files:**
- Create: `src/features/github/NewRepositoryDialog.tsx`, `ForkDialog.tsx`, `docs/smoke/milestone-17-repositories.md`
- Modify: the tab bar's `New…` action (`src/features/actions/appActions.ts`), `refActions.ts` (a remote's menu: `Fork on GitHub…`, `Open on GitHub`; branch and remote branch: `Open on GitHub`), the commit menu (`Open on GitHub`), `paletteActions.ts` (`Publish to GitHub…`), `RefsPanel.tsx` (the REMOTE heading's menu through Task 1's slot: `Publish to GitHub…`), `src/features/github/RepoPicker.tsx` (the `Related` group), `src/test/bindings.ts`, their tests

- [ ] **Step 1: Write the failing tests**: `New…` opens the dialog with `Local only` and `On GitHub`; `On GitHub` is disabled with a `Connect…` button when not connected; the form's fields, the prefilled name, `Private` ticked, each validation sentence, owners listed with the account first; Create calls the command once and a refusal is shown as the app's sentence with the fields kept; `Publish to GitHub…` in the palette and on the REMOTE heading's menu, asking for a remote name only when `origin` is taken; `Fork on GitHub…` only on a GitHub remote's menu, with the name field, the wait with Cancel, the still-being-made sentence; `Open on GitHub` on each menu the design names and only when a GitHub remote exists; the picker's `Related` group first, with the parent and forks, absent when there is none; building any of these menus calls nothing in the core.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.** **Step 4: Run** `npm run bindings`, `npm run check`. **Step 5: Write** the smoke list.
- [ ] **Step 6: Commit** `feat(github): new repository on GitHub, publish, fork, open on GitHub`.

### Task 8 (stream P): Pull request panel, core and commands

**Files:**
- Create: `crates/core/src/github/pull_list.rs` (the GraphQL list), `crates/core/src/github/pull_merge.rs`
- Modify: `crates/core/src/github/pulls.rs` (create: a base repository that is the fork's parent), `crates/core/src/read/pull_request.rs` (only what the list and a fork's parent need; the repository rule itself is stream S's), `crates/core/src/write/branch_ops.rs` or a new `write/pull_checkout.rs`, `src-tauri/src/commands/pulls.rs`, `src-tauri/src/state.rs` (what is held per repository), command registration, error kinds, their tests

- Consumes: `home_remote` (Task 1) for which repository the list belongs to; `Put` (Task 1).
- Produces (commands): `pr_list(id, filter: PrFilter::{Mine, All})` → `PullList { repo_key, items: Vec<PullItem>, more: bool, methods: Vec<MergeMethod>, parent: Option<owner/repo> }` with `PullItem { number, title, author, draft, state: Ready | Waiting | Blocked, head: String, head_in_fork: bool, head_oid, base }`; `pr_checkout(id, number, op_id)`; `pr_merge(id, number, method, head_oid, op_id)`; `pr_open_list(id)` (the repository's pull request page); `pr_create` accepts `into_parent: bool`.
- State: Ready when the check rollup is success or absent and the review decision is approved or none asked; Blocked when the rollup is failure or error, or changes are requested; Waiting otherwise.
- The list is one request (the first 100 open pull requests, newest first, the repository's allowed merge methods, its parent); `Mine` filters by the signed-in login in the core; an entry with an invalid number, login, branch name or object id is left out; a title is trimmed and cut to 256 characters.
- Checkout: head in this repository → the existing switch to the remote branch; head in a fork → `git fetch -- REMOTE refs/pull/N/head:refs/heads/pr/N` (through `net_plan`) then switch to `pr/N`; `N` is a number the core holds from the list.
- Merge: `PUT /repos/O/R/pulls/N/merge` with the method and the head object id from the list; the refusal kinds of the design; nothing local changes.

- [ ] **Step 1: Write the failing tests** (local test server): the query's body and the answer's parsing into each state; an `errors` list is a failure; Review Focus 5 (a 10,000-character title, control and direction-override characters kept for the interface to mark and cut to 256, an invalid branch name or login left out); `Mine` and `All`; `more` when 100 came back and GitHub says there are more; allowed methods absent → all three; the list belongs to the upstream's remote, else the active one; checkout of a same-repository head and of a fork's head (`pr/7`), an unknown number refused; merge sends the method and the object id, each refusal kind, a number not in the held list refused, zero requests after a cancelled look; create into the parent sends `head` as `LOGIN:BRANCH` to the parent's path.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.** **Step 4: Run** `npm run bindings`, `npm run check`.
- [ ] **Step 5: Commit** `feat(pulls): list open pull requests with their state; check out; merge; propose to a fork's parent`.

### Task 9 (stream P): Pull request panel, interface

**Files:**
- Create: `src/features/pulls/PullsSection.tsx`, `listStore.ts`, `MergePullDialog.tsx`, `docs/smoke/milestone-17-pull-requests.md`
- Modify: `src/features/refs/RefsPanel.tsx` (the new section, as lines of the panel's one list; its heading's `+`, the `Mine` / `All` control through Task 1's slot, the heading's menu with `Refresh`), `src/features/pulls/CreatePullDialog.tsx` (`Into repository`), `src/features/icons/icons.tsx` (three state marks), `src/test/bindings.ts`, their tests

- [ ] **Step 1: Write the failing tests**: the section is shown only for a GitHub repository; not connected it is the one line `Connect to GitHub to see pull requests`; a line shows the state mark with its spoken name, `#N`, the title through `oneLine` cut with an ellipsis, the author, `draft`; the tip `HEAD into BASE`; `Mine` is the default and `All` asks again; `More on GitHub…` as the last line when there are more; the list is asked when the section is first shown, after fetch, pull, push, auto fetch, sign-in, create and merge, and from `Refresh`, never on a timer, never while the section is folded away before it was ever shown; an older answer never replaces a newer one and an answer for another repository, remote, account or filter is dropped (Review Focus 5); a click selects the head commit through the panel's existing jump; a double-click and `Check out` call checkout; `Open on GitHub`; `Copy number`; `Merge…` opens the dialog with the design's sentence, only allowed methods, the first chosen, the button `Merge #N`, disabled with the reason for a blocked or draft one, each refusal's sentence, and a notice with `Fetch` after a merge; `Into repository` shown only for a fork with the parent as default; the section's lines are part of the panel's one list (heights, keyboard, only lines in view in the document with 100 pull requests); rendering the section and building its menus call nothing in the core.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.** **Step 4: Run** `npm run bindings`, `npm run check`. **Step 5: Write** the smoke list.
- [ ] **Step 6: Commit** `feat(pulls): pull requests in the left panel`.

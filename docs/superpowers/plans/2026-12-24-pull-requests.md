# Pull Requests Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** From the current branch, create a pull request on GitHub into a chosen branch (title, description, reviewers, assignees, labels, draft), and show the open pull requests of the current branch as number chips in the top bar that open them in the browser.

**Architecture:** The requests live in the core's GitHub module (`crates/core/src/github/pulls.rs`) beside the sign-in, validated there and tested against the local test server. A read of the repository (`pr_prepare`) gives the dialog everything Git knows; Tauri commands run every request off the main thread and outside the write turn, and hold what was found per open repository in memory. The interface gets a small store, a chip in `Toolbar.tsx`, and a dialog with three pickers.

**Tech Stack:** Rust (gix, ureq, serde, specta), Tauri 2 commands, React 19 + TypeScript, Vitest. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-24-pull-requests-design.md`. Read it first; it is the authority. Every sentence shown is in its "Exact words", Part 2, Part 3 and Part 4, and is used verbatim.

## Global Constraints

- The token stays in the core and the Keychain; it is sent only in the `Authorization` header to the API host in `Endpoints`. It appears in no log, event, error, step record, title or type that crosses to the interface.
- Requests go only to `endpoints.api`, HTTPS, no redirect followed (`max_redirects(0)` stays), next page by number. No address from an answer is requested or opened.
- Owner and repository come only from the active remote's address through the existing check in `crates/core/src/write/github_remote.rs` (`github.com`, accepted shapes). Never from the interface or an answer.
- Head and base sent to GitHub are names the core has just listed; what the interface sends is only compared with that list.
- Kept from an answer, and nothing else: a number (positive, at most 9 digits), `draft`, a base that is byte for byte a listed branch of the active remote; a login `is_login` accepts; a label name (at most 50 characters, none a control character or line break, else dropped) and colour (exactly six hex digits, else none); which known refusal it is. No title, body, message or address is kept, shown or logged.
- A label's name is shown only in the picker and the dialog's chosen list; never logged, never in a tip, notification or log entry.
- Title and description travel only as JSON in a request body: never in a command line, address, log entry or event.
- The app opens only `https://github.com/OWNER/REPO/pull/N` (and the existing sign-in page); the core builds it and refuses a number it does not hold for the repository, owner/repo and head as they are now.
- Answers are read up to `repos::MAX_PAGE_BODY` (4 MiB).
- People, labels and pull requests are kept in memory only.
- No request on the interface's thread or inside a write turn; nothing waits for GitHub.
- Builders and reviewers never contact GitHub, never touch the real Keychain, never open the browser, never launch the app, never read or change `~/.ssh` or the real `~/.gitconfig`. Tests use `crates/core/src/github/test_server.rs` and `MemoryStore` only; the function that opens the browser is behind a seam a test replaces.
- `src/ipc/bindings.ts` is generated (`npm run bindings`), never hand-edited.
- Never read `TIDEWATER_SPEC.md`; never commit it or `.superpowers/`.
- Checks before a task is reported done: `source "$HOME/.cargo/env"`; Rust tasks: `cargo test -p memegit-core github::`, `cargo check --workspace --all-targets`, `npm run bindings` (no difference left uncommitted); interface tasks: `npx tsc --noEmit`, `npx vitest run`; the last task: `npm run check` and `cargo bench -p memegit-core -- --gate` (40 gate lines; a failure under machine load is rerun on a quiet machine and every run reported with the load average).

## Review Focus

1. A branch name with characters an address cannot carry raw (`feature/a#b`, `fix+1`, `ünï`) → the `head=` query is percent-encoded and the request finds the branch's pull request. Test in Task 1.
2. The create button pressed twice quickly → one create request. Test in Task 5.
3. The remote's address in each accepted shape (`git@github.com:o/r.git`, `https://github.com/o/r`, `ssh://git@github.com/o/r.git`, a trailing `/`) → the same owner and repository. Test in Task 2.
4. The people list or the label list repeats an entry across pages (pages shift while read), or two labels differ only in letter case → each shown once (labels compared exactly, people by login ignoring case), order kept. Test in Task 1.
5. The repository's tab is closed, or the branch switched from a terminal, while a create is in flight → nothing crashes, the answer is dropped by the interface, the log entry is still written, and no chip is shown for the wrong branch. Tests in Task 3 (core side) and Task 4 (store side).

---

### Task 1: The requests (`crates/core/src/github/pulls.rs`)

**Files:**
- Modify: `crates/core/src/github/http.rs` (add `send_json`)
- Create: `crates/core/src/github/pulls.rs`
- Modify: `crates/core/src/github/mod.rs` (`pub mod pulls;`, the comment on `SCOPE` names pull requests too)

**Interfaces:**
- Consumes: `Endpoints`, `Answer`, `Failure`, `Secret`, `is_login`, `repos::MAX_PAGE_BODY`, `repos`' rate-limit reading (make its helper `pub(crate)` if needed), the test server.
- Produces (all in `pulls.rs`, `pub(crate)` unless noted):

```rust
/// Owner and repository on GitHub, both already checked by the address check.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GithubRepo { pub owner: String, pub name: String }

#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct OpenPull { pub number: u32, pub draft: bool, pub base: Option<String> }

#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct Label { pub name: String, pub colour: Option<String> }

/// Why a request failed; `sentence()` is the row of the spec's Part 4.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullProblem { AlreadyOpen, NoCommits, NoDrafts, UnknownBase, UnknownHead, Refused, SignedOut, NotAllowed, RateLimited, Unreachable }

pub struct NewPull<'a> { pub title: &'a str, pub body: &'a str, pub head: &'a str, pub base: &'a str, pub draft: bool }

pub enum Created { Number(u32), Unreadable }

pub const MOST: usize = 1000;      // entries kept per list
pub const PER_PAGE: u32 = 100;

pub fn list_open(e: &Endpoints, t: &Secret, repo: &GithubRepo, head: &str, base: Option<&str>, branches: &[String]) -> Result<Vec<OpenPull>, PullProblem>;
pub fn create(e: &Endpoints, t: &Secret, repo: &GithubRepo, new: &NewPull<'_>) -> Result<Created, PullProblem>;
pub fn set_assignees_labels(e: &Endpoints, t: &Secret, repo: &GithubRepo, number: u32, assignees: &[String], labels: &[String]) -> Result<(), PullProblem>;
pub fn request_reviewers(e: &Endpoints, t: &Secret, repo: &GithubRepo, number: u32, reviewers: &[String]) -> Result<(), PullProblem>;
/// (entries, capped): capped is true when more than MOST exist.
pub fn assignable(e: &Endpoints, t: &Secret, repo: &GithubRepo) -> Result<(Vec<String>, bool), PullProblem>;
pub fn labels(e: &Endpoints, t: &Secret, repo: &GithubRepo) -> Result<(Vec<Label>, bool), PullProblem>;
pub fn sentence(problem: PullProblem, branch: &str, target: &str) -> String;   // Part 4, verbatim
pub fn page_address(repo: &GithubRepo, number: u32) -> String;                 // https://github.com/OWNER/REPO/pull/N
```

- `http.rs`: `pub(crate) fn send_json(&self, method: &str, url: &str, token: &Secret, body: &serde_json::Value, limit: u64) -> Result<Answer, Failure>` for `POST` and `PATCH`; `post_json` becomes a call to it with `MAX_BODY`.
- Requests: `GET {api}/repos/{o}/{r}/pulls?state=open&head={o}:{head, percent-encoded}&per_page=100[&base={base, percent-encoded}]`; `POST …/pulls`; `PATCH …/issues/{n}` with `{"assignees":[…],"labels":[…]}`; `POST …/pulls/{n}/requested_reviewers` with `{"reviewers":[…]}`; `GET …/assignees?per_page=100&page=N`; `GET …/labels?per_page=100&page=N` (at most 10 pages each, then `capped`).
- `create`: `201` with an acceptable `number` → `Created::Number`; `201` with an unreadable body (too large, not JSON, no acceptable number), or a network or timeout failure after sending → `Created::Unreadable`; `422` → matched as the spec's Part 4 says (entry `field` `base`/`head` with `code` `invalid`; entry `message` starting `A pull request already exists`, `No commits between`, `Draft pull requests are not supported`; else `Refused`); `401` → `SignedOut`; `403`/`429` with the limit's signs → `RateLimited`; other `403`/`404` → `NotAllowed`; anything else → `Unreachable`.
- `set_assignees_labels`, `request_reviewers`: any `2xx` is success by status alone; the body is not parsed.

- [ ] **Step 1: Write the failing tests** in `pulls.rs` (`#[cfg(test)]`, the test server replaying GitHub's documented shapes). Names and what each asserts:
  - `the_open_list_keeps_number_draft_and_a_listed_base_only`: a reply with `number: 12, draft: true, base.ref: "develop", title, body, html_url` and `branches = ["develop"]` → `[OpenPull{12,true,Some("develop")}]`; with `branches = []` → base `None`; the debug print of the result holds neither the title nor the url.
  - `a_number_of_another_shape_is_dropped`: `0`, `-1`, `1234567890`, `"12"`, missing → not listed.
  - `the_head_is_percent_encoded` (Review Focus 1): head `feature/a#b` → the request line the server saw contains `head=o%3Afeature%2Fa%23b`; also `fix+1` and `ünï`.
  - `create_sends_the_five_fields_as_json_and_reads_the_number`.
  - `a_create_whose_answer_repeats_a_65536_character_description_is_read`: body larger than 64 KiB → `Created::Number`.
  - `an_unreadable_answer_to_a_create_is_unreadable_not_a_failure`: `201` with `{}`; `201` with 5 MiB; a connection cut after the request → `Created::Unreadable`.
  - `each_known_refusal_is_told_apart`: one case per row of Part 4, and a `422` that matches none → `Refused`.
  - `no_failure_and_no_debug_print_holds_the_token_or_githubs_text`.
  - `a_redirect_is_not_followed`: `302` on each of the six calls → `Unreachable`, and the server saw one request.
  - `follow_ups_succeed_on_status_alone`: `200` with a body of 5 MiB → `Ok`.
  - `people_keep_logins_of_the_right_shape_once`: logins `octocat`, `Octocat`, `bad login`, `-x`, a repeat on page 2 → `["octocat"]` (Review Focus 4).
  - `labels_keep_name_and_six_hex_digits`: name with `\n` dropped, 51 characters dropped, colour `zzzzzz` → `None`, `BUG` and `bug` both kept, an exact repeat kept once.
  - `a_list_stops_at_1000_and_says_so`: 11 full pages offered → 1000 entries, `capped == true`, 10 requests.
  - `the_page_address_is_built_from_the_three_parts`.
  - `every_sentence_is_the_specs` : `sentence` for each `PullProblem` equals the spec's text with `BRANCH`/`TARGET` filled.
- [ ] **Step 2: Run** `cargo test -p memegit-core github::pulls` — fails to compile.
- [ ] **Step 3: Implement** `send_json` and `pulls.rs` as above. Percent-encode with a small local function (unreserved characters kept), no new crate.
- [ ] **Step 4: Run** `cargo test -p memegit-core github::` — all pass; `cargo check --workspace --all-targets` clean.
- [ ] **Step 5: Commit** `feat(github): the pull request requests, validated`.

### Task 2: What Git knows (`pr_prepare`)

**Files:**
- Create: `crates/core/src/read/pull_request.rs`; Modify: `crates/core/src/read/mod.rs`
- Modify: `crates/core/src/write/github_remote.rs` (expose the owner-and-repository reading as `pub(crate) fn github_repo_of(address: &str) -> Option<GithubRepo>`, same rules as today's check)
- Modify: `crates/core/src/write/remote_ops.rs` only to share the push's choice of target without a write turn, if it is not already reachable from a read

**Interfaces:**
- Consumes: `GithubRepo` (Task 1); the existing reads of HEAD, branches, the active remote and its address; the push's target choice.
- Produces:

```rust
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum Standing { NotOnRemote, Same, Ahead(u32), BehindOrDiverged }

#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum NoPull { NoBranch, NotGithub }   // `Check out a branch first.` / `The active remote is not a GitHub repository.`

#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PrPrepare {
    pub branch: String,            // the current branch
    pub remote: String,            // the active remote
    pub remote_branch: String,     // the branch a push goes to there
    pub standing: Standing,
    pub targets: Vec<String>,      // the active remote's branches, short names, without remote_branch, by name
    pub preset: Option<String>,    // refs/remotes/REMOTE/HEAD's branch, else main, master, develop, when in targets
    pub title: String,             // the newest commit's subject, one line, at most 256 characters
}

/// Not serialized: what the commands need beside it.
pub struct PrContext { pub repo: GithubRepo, pub prepare: PrPrepare }

pub fn pr_context(repo: &gix::Repository /* or the read's own handle type */) -> Result<Result<PrContext, NoPull>>;
```

- [ ] **Step 1: Write the failing tests** (fixture repositories made in a temp folder, a second bare repository as the remote, as the read tests already do):
  - `a_detached_head_and_an_unborn_branch_have_no_pull_request` → `NoPull::NoBranch`.
  - `no_active_remote_or_an_address_elsewhere_is_not_github` → `NoPull::NotGithub` (no remote; `https://gitlab.com/o/r`; a local path).
  - `every_accepted_address_gives_the_same_owner_and_repository` (Review Focus 3).
  - `standing_is_counted_against_the_branch_a_push_goes_to`: no upstream and no same-named remote branch → `NotOnRemote`; no upstream but a same-named remote branch 2 behind the local → `Ahead(2)`; upstream of another name → `remote_branch` is that name; equal → `Same`; behind → `BehindOrDiverged`; diverged → `BehindOrDiverged`; an upstream configured whose remote branch is gone → `NotOnRemote`.
  - `targets_leave_out_the_head_and_the_remotes_head_pointer`, sorted by name.
  - `the_preset_is_the_remotes_head_then_main_master_develop`.
  - `the_title_is_the_newest_subject_on_one_line` (a subject of 300 characters is cut to 256; control characters removed).
- [ ] **Step 2: Run** `cargo test -p memegit-core pull_request` — fails.
- [ ] **Step 3: Implement.** One read; no `git` process, no request.
- [ ] **Step 4: Run** the tests and `cargo check --workspace --all-targets`.
- [ ] **Step 5: Commit** `feat(core): what a pull request dialog opens with`.

### Task 3: The commands and what is held

**Files:**
- Create: `src-tauri/src/commands/pulls.rs`; Modify: `src-tauri/src/commands/mod.rs`, the command registration, `src-tauri/src/state.rs`
- Modify: `crates/core/src/github/account.rs` (a way to run a request with the token and the existing drop-on-`401`), `crates/core/src/platform/github.rs` (`open_pull_page(address: &str)`, used only with `pulls::page_address`)
- Modify: `docs/superpowers/specs/2026-12-23-remote-management-design.md` (the sentence about what `repo` is used for names pull requests too)
- Regenerate: `src/ipc/bindings.ts`

**Interfaces:**
- Consumes: Tasks 1 and 2; `off_main`; the existing push (`remote_ops::push`) with its op id and cancel; `OpLog`.
- Produces, in `account.rs`: `pub fn with_token<T>(&self, f: impl FnOnce(&Endpoints, &Secret) -> Result<T, PullProblem>) -> Result<T, PullProblem>` — `SignedOut` with no sign-in; a `SignedOut` from `f` drops the sign-in exactly as a `401` on the repository list does.
- Produces, commands (all `async`, through `off_main`, none inside a write turn except step 1 and the push of `pr_create`):

```rust
#[derive(Serialize, specta::Type)] pub enum PrEntry { Ready(PrPrepare), Disabled(NoPull), SignIn, ConnectAgain }
#[derive(Serialize, specta::Type)] pub struct PickList<T> { pub entries: Vec<T>, pub capped: bool }
#[derive(Deserialize, specta::Type)] pub struct PrInput { pub branch: String, pub remote: String, pub target: String, pub title: String, pub body: String, pub draft: bool, pub reviewers: Vec<String>, pub assignees: Vec<String>, pub labels: Vec<String>, pub push: bool }
#[derive(Serialize, specta::Type)] pub enum FollowUp { Done, AssigneesLabels, Reviewers, Both }
#[derive(Serialize, specta::Type)] pub enum PrOutcome { Created { number: u32, follow_up: FollowUp }, OpenUnread { number: u32 } }

pr_entry(id: RepoId) -> Result<PrEntry, CoreError>            // no request
pr_people(id: RepoId) -> Result<PickList<String>, CoreError>  // the error's message is the spec's `Could not load …` line's cause, shown as that line by the interface
pr_labels(id: RepoId) -> Result<PickList<Label>, CoreError>
pr_create(id: RepoId, input: PrInput, op_id: u32) -> Result<PrOutcome, CoreError>   // the error's message is the sentence to show
pr_refresh(id: RepoId) -> Result<Vec<OpenPull>, CoreError>    // Ok(empty) for every silent case; Err only so the store keeps what it shows
pr_open(id: RepoId, number: u32) -> Result<(), CoreError>
```

- Held per open repository in `state.rs`: `Pulls { repo: GithubRepo, head: String, open: Vec<OpenPull>, asking: bool }`, replaced whole when owner/repo or head differ, removed when the repository closes. `pr_open` refuses a number not in `open` for the three as `pr_context` gives them now.
- `pr_create`, in order (spec Part 3): the fresh look inside the write turn (`input.branch`, `input.remote`, `input.target` compared with `pr_context`; a difference → `The branch or the remote changed. Open the dialog again.`); the push when `input.push` (its own log entry and step, cancellable by `op_id`); `create`; on `Created::Unreadable` one `list_open` with `base` → exactly one found → `OpenUnread`, else the `Unreachable` sentence; `set_assignees_labels` when either list is non-empty; `request_reviewers` when non-empty; reviewers, assignees and labels are checked first (`is_login`; labels by the rule of Task 1; counts at most 15, 10, 20; the account's own login removed from reviewers), title non-blank and at most 256 characters, body at most 65,536.
- The log entry: `command` `Create pull request BRANCH into TARGET`, `output` `#N` or the sentence, `step: None`, never the title, body, labels or logins.
- The opener is a function pointer in `AppState` (default `platform::github::open_pull_page`), replaced in tests.

- [ ] **Step 1: Write the failing tests** (in `src-tauri`, with `use_github_store`, a `MemoryStore` and the test server's `Endpoints::local`):
  - `the_entry_says_sign_in_connect_again_disabled_or_ready`.
  - `create_runs_push_create_assignees_labels_reviewers_in_order` (the server's request log).
  - `a_changed_branch_remote_or_target_does_nothing` (zero requests).
  - `a_failed_push_ends_before_any_request`.
  - `each_partial_failure_is_reported_and_nothing_is_retried` → `FollowUp::AssigneesLabels`, `Reviewers`, `Both`.
  - `an_unreadable_create_looks_once_and_skips_the_follow_ups` (found → `OpenUnread`; none → the sentence; two found → the sentence).
  - `the_log_entry_names_the_branches_and_the_number_only`: the entry and every event hold neither the title, the body, a label, a login nor the token.
  - `a_reviewer_assignee_or_label_of_another_shape_is_refused_before_any_request`.
  - `refresh_is_empty_and_silent_when_signed_out_not_github_detached_or_not_on_the_remote` (zero requests).
  - `refresh_with_an_account_that_lacks_repo_asks_nothing`.
  - `a_401_drops_the_sign_in`.
  - `open_refuses_a_number_it_does_not_hold_and_opens_the_built_address` (the test opener records `https://github.com/o/r/pull/12`; `13` refused; `12` refused after the branch changed).
  - `a_create_outlives_its_repository_closing` (Review Focus 5): closing the repository mid-create neither panics nor leaves an entry in `Pulls`; the log entry is written.
- [ ] **Step 2: Run** `cargo test -p memegit` (the `src-tauri` package's name) for these — fail.
- [ ] **Step 3: Implement**, register the commands, run `npm run bindings`.
- [ ] **Step 4: Run** `cargo test --workspace` for the touched packages, `cargo check --workspace --all-targets`, `npx tsc --noEmit`.
- [ ] **Step 5: Commit** `feat(pulls): commands, what is held, the browser address`.

### Task 4: The chip

**Files:**
- Create: `src/features/pulls/store.ts`, `src/features/pulls/PullChips.tsx`, `src/features/pulls/pullText.ts`, `src/features/pulls/pulls.test.tsx`
- Modify: `src/features/remotes/Toolbar.tsx` (the chips straight after the branch's name), the place each repository's operation events and references are observed (to call `refreshPulls`)

**Interfaces:**
- Consumes: `commands.prRefresh`, `commands.prOpen` (generated names).
- Produces: `refreshPulls(repoId: RepoId): void` (never two in flight for one repository; a late answer for another key is dropped; a failure keeps what is shown when the key is the same), `usePulls(repoId): readonly OpenPull[]`, `setPulls(repoId, pulls)` for the dialog after a create, `dropPulls(repoId)`; the key is `${activeRemote}\n${address}\n${branch}` from the references the interface holds. `pullText.ts` holds every sentence of the spec's "Exact words" as constants and small functions.

- [ ] **Step 1: Write the failing tests** (`pulls.test.tsx`):
  - chips `#12`, `#15 draft`, lowest first; four pull requests → three chips and `+1`, which is not a button.
  - a chip's accessible name and tip `Open pull request #12 on GitHub`; with a base the tip's second line `into develop`.
  - click, Enter and Space call `prOpen(repoId, 12)` once.
  - `refreshPulls` is called once for each moment of the spec's Part 5 (tab first shown; the current branch changes; the active remote or its address changes; a fetch, a pull, a push ends, an automatic fetch included; an account signs in) and not for an unrelated references change.
  - two calls while one is in flight make one request; an answer that arrives after the branch changed is dropped (Review Focus 5); a failed refresh keeps the chips of the same key and shows no notification.
- [ ] **Step 2: Run** `npx vitest run src/features/pulls` — fails.
- [ ] **Step 3: Implement.** The chip uses existing tokens (the ring of the `active` mark), a pull request icon drawn for the app in `src/features/icons/icons.tsx`, default cursor.
- [ ] **Step 4: Run** `npx tsc --noEmit` and `npx vitest run`.
- [ ] **Step 5: Commit** `feat(pulls): the number chip in the top bar`.

### Task 5: The dialog and where it starts

**Files:**
- Create: `src/features/pulls/CreatePullDialog.tsx`, `src/features/pulls/Picker.tsx`, `src/features/pulls/dialog.test.tsx`
- Modify: `src/features/actions/repoActions.ts`, `refActions.ts`, `paletteActions.ts`, `context.ts`, `previewKey.ts` if a preview key is required for a new action (none is previewed: it changes nothing in the repository until the push, which has its own), `src/features/layout/Workspace.tsx` (mounting the dialog), `src/features/refs/RefMenu.tsx` only if entries are listed there
- Create: `docs/smoke/milestone-15-pull-requests.md`

**Interfaces:**
- Consumes: `commands.prEntry`, `prPeople`, `prLabels`, `prCreate`; `refreshPulls`, `setPulls` (Task 4); `pullText.ts`; `Modal`; `addNotification` with an action; the existing sign-in dialog and the GitHub section's `Connect again`.
- Produces: the palette action id `github.createPullRequest`; `openCreatePull(repoId, target?: string)` on the workspace context.

- [ ] **Step 1: Write the failing tests** (`dialog.test.tsx`):
  - the entry's four forms: `Create pull request…`; `Create pull request from main into develop…` on another branch's menu (a local branch only with a counterpart on the active remote; a remote branch only of the active remote; never on the head's own remote branch); disabled with `Check out a branch first.` and `The active remote is not a GitHub repository.`; `Sign in to GitHub to create pull requests…` opens the sign-in dialog; `Connect GitHub again to create pull requests…` runs connect again.
  - the dialog's fields and presets from `PrPrepare`; `as NAME on REMOTE` only when the names differ; the target the menu gave wins over the preset.
  - the four states of the line and the button (not on remote; ahead 1 / ahead N; behind or diverged with the button disabled; same), with the spec's exact sentences.
  - the button disabled with a blank title or no target; title capped at 256 characters, description at 65,536.
  - each picker: `Loading…`; the failure line and `Try again` (which asks again); the filter; chosen entries as removable chips; the cap line `Showing the first 1,000.`; the limits 15, 10 and 20 (a 16th reviewer cannot be added); the account's own login absent from Reviewers; a label's colour dot only with a colour.
  - a list that failed does not disable the button.
  - pressing the button twice sends one `prCreate` (Review Focus 2); while it runs the fields are disabled and the button reads `Pushing…` then `Creating…`; Cancel is enabled only during the push.
  - each outcome: `Created/Done` → dialog closed, `Pull request #12 created.` with `Open on GitHub`, chips set; the three "was created, but" sentences; `OpenUnread` → its sentence; a failure → the dialog stays with the sentence and every field as it was.
  - a label's name appears in no notification text.
  - keyboard: Escape closes when idle and not while creating; Cmd+Enter presses the button; focus stays inside.
- [ ] **Step 2: Run** `npx vitest run src/features/pulls` — fails.
- [ ] **Step 3: Implement.** The app's own dialog look; the pickers are one component used three times.
- [ ] **Step 4: Write** the smoke list (one section per part of the spec, each step with what must be seen; run by the owner against a real repository, never by a builder).
- [ ] **Step 5: Run** `npm run bindings` (no difference), `npm run check`, `cargo bench -p memegit-core -- --gate`.
- [ ] **Step 6: Commit** `feat(pulls): the create dialog, its entries, the smoke list`.

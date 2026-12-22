# Graph Scope Chips Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Three chips above the commit graph (All, Current branch, Mine) choose which commits it shows, each scope a walk bounded by the commit limit.

**Architecture:** The scope becomes an input of the core's graph walk, beside the limit. Current branch changes only the walk's starting commits; Mine walks what All walks and gives rows only to the person's commits. The app's state keeps one scope per open tab and builds every graph of that tab in it; a scope change is a new graph generation, which the interface already follows. The interface reads the scope from what the core reports, never from the click.

**Tech Stack:** Rust (gix 0.91, `crates/core`), Tauri 2 commands with specta bindings (`src-tauri`), React 19 + TypeScript + Tailwind 4 + Vitest (`src`).

**Spec:** `docs/superpowers/specs/2026-12-22-graph-scope-chips-design.md`

## Global Constraints

- macOS only. No new dependency, in Cargo or npm.
- The interface never predicts: the chosen chip is the scope of the graph the core reports.
- A scope never reads more history than the commit limit allows. Mine counts walked commits toward the limit.
- No line between two rows that are not parent and child.
- Every existing gate of `cargo bench -p memegit-core -- --gate` still passes, and All's numbers do not move: first 2,000 rows < 150 ms, complete < 1,500 ms, added memory < 25 MB.
- Text that comes from a repository (the e-mail) is shown through the existing one-line and direction-mark helper (`oneLine`).
- Exact words, wherever they appear:
  - Chips: `All`, `Current branch`, `Mine`; the group's name: `Commits shown`.
  - Mine unavailable: `Set user.email in Git to see your commits.`
  - End line, All: `Showing the newest N commits. Change the limit in Settings.`
  - End line, Current branch: `Showing the newest N commits of this branch. Change the limit in Settings.`
  - End line, Mine: `Showing your commits among the newest N. Change the limit in Settings.`
  - Mine with no rows, history cut: `None of the newest N commits are yours. Git knows you as E.`
  - Mine with no rows, history not cut: `No commits here are yours. Git knows you as E.`
  - Search count suffix: ` in this branch`, ` in your commits`.
  - Notice after a scope change made to show a commit: `Showing all commits to show this one.`
  - Palette: `Graph: show all commits`, `Graph: show current branch`, `Graph: show my commits`; disabled reason `Already shown.`
  - N is the commit limit the graph was built with, written by `commitCount`.
- Run before reporting: `source "$HOME/.cargo/env"`, then the task's own tests, then `npm run check` (all of it must exit 0). After any change to a type that crosses to the interface: `npm run bindings`.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never commit `TIDEWATER_SPEC.md` or anything under `.superpowers/`. Never push.

## Review Focus

1. **All, Mine, All chosen quickly.** The tab ends in All, whatever order the graphs finish starting in. Pinned in Task 3.
2. **Clocks out of order in Mine.** Mine's rows are All's rows with the others removed, in the same order, in both walks; Mine needs the sorted walk exactly when All does. Pinned in Task 2.
3. **`HEAD` that is not a plain branch with a remote upstream** (detached, no commit yet, upstream deleted, upstream is a local branch): Current branch shows what the spec's list says, and never fails. Pinned in Task 1.
4. **No `user.email`, or one that differs only in case or surrounding space.** Mine shows nothing and says why; `A@Example.com` matches `a@example.com`. Pinned in Tasks 1, 2 and 4.
5. **A branch clicked while the scope leaves it out, whose commit All cannot show either.** One scope change, one notice (the older-than-loaded one), no loop of scope changes. Pinned in Task 4.

---

### Task 1: Core: the scope as an input of the walk, and Current branch

**Files:**
- Modify: `crates/core/src/graph/mod.rs`, `crates/core/src/graph/store.rs`, `crates/core/src/repo.rs`
- Modify (call sites of the changed signature): `crates/core/benches/graph.rs`, `src-tauri/src/state.rs`, `src-tauri/src/commands/read.rs`
- Test: `crates/core/tests/graph.rs`, `crates/core/tests/repo.rs`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces (in `memegit_core::graph`, re-exported from `mod.rs`):

```rust
/// Which commits a graph shows.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum GraphScope {
    /// HEAD and every branch, remote branch and tag.
    #[default]
    All,
    /// HEAD and the upstream of the checked-out branch.
    CurrentBranch,
    /// What `All` walks; rows only for commits whose author e-mail is `GraphOptions::email`.
    Mine,
}

/// What a walk is asked for.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct GraphOptions {
    pub limit: u32,
    pub scope: GraphScope,
    /// The person's e-mail, as `Repo::user_email` gives it. Only `Mine` uses it.
    pub email: Option<String>,
}

impl GraphOptions {
    /// Scope `All`, no e-mail.
    pub fn all(limit: u32) -> Self;
}

impl GraphStore {
    pub fn start(repo: &Repo, options: GraphOptions, on_progress: impl Fn(GraphLen) + Send + 'static) -> GraphStore;
    pub fn start_exact(repo: &Repo, options: GraphOptions, on_progress: impl Fn(GraphLen) + Send + 'static) -> GraphStore;
    /// Whether commit `oid` (a full 40-character id) has no row because of the scope.
    /// Meaningful once complete. Always `false` in scope `All`, for a commit that has a
    /// row, and for one `past_limit` is true for.
    pub fn outside_scope(&self, oid: &str) -> bool;
}

impl Repo {
    /// `user.email` as Git resolves it for this repository, trimmed; `None` when unset or empty.
    pub fn user_email(&self) -> Option<String>;
}
```

Until Task 2, scope `Mine` walks and shows what `All` does. No test in this task covers `Mine`.

- [ ] **Step 1: Change the signature and every call site, with no behaviour change.** `start`/`start_exact` take `GraphOptions`; `spawn`, `run`, `run_with` and `Walk::new` carry it. Call sites pass `GraphOptions::all(limit)`: `benches/graph.rs` (lines 112, 236, 238), `tests/graph.rs` (`complete`, `complete_exact`, `limited`, and the three direct calls), `src-tauri/src/state.rs:798-803`, `src-tauri/src/commands/read.rs:447`. Run `cargo test -p memegit-core --test graph` and `cargo test -p memegit`: all pass as before. Commit.

- [ ] **Step 2: Write the failing tests for `Repo::user_email`** in `crates/core/tests/repo.rs`:
  - `user_email_is_what_git_resolves`: a repository with `git config user.email " Ada@Example.com "` gives `Some("Ada@Example.com")`; it equals the trimmed output of `git config user.email` run in that repository.
  - `user_email_is_none_when_unset_or_empty`: with `user.email` unset in every scope the test controls (the test's Git environment must not see the machine's global configuration: use what `tests/common` already does to isolate it, and say in the report how) gives `None`; set to the empty string gives `None`.

- [ ] **Step 3: Implement `Repo::user_email`** with `gix_for_read()` and `config_snapshot()`, as `crates/core/src/read/refs.rs:181-191` reads configuration. Run the two tests: pass. Commit.

- [ ] **Step 4: Write the failing tests for Current branch** in `crates/core/tests/graph.rs`. A helper `scoped(repo: &Repo, scope: GraphScope, limit: u32, exact: bool) -> GraphStore` starts a store with `GraphOptions { limit, scope, email: None }` and waits. Each test runs for `exact` in `[false, true]`. History for most: `main` with commits m1, m2; branch `side` from m1 with s1; `refs/remotes/origin/main` at a commit u1 whose parent is m1 (made with `commit-tree` and `update-ref`); `main` checked out with upstream `origin/main` (set `branch.main.remote = origin`, `branch.main.merge = refs/heads/main`, and `remote.origin.url` and a fetch refspec so the tracking name resolves).
  - `current_branch_shows_head_and_its_upstream_only`: summaries are exactly {m2, u1, m1} (the order All gives them); s1 has no row.
  - `current_branch_keeps_labels_on_rows_it_shows`: the row of m1 still carries the label of a tag put on m1, and of any other branch pointing at m1.
  - `current_branch_follows_an_upstream_that_is_a_local_branch`: `branch.main.remote = .`, `branch.main.merge = refs/heads/side`: rows are {m2, s1, m1}.
  - `current_branch_is_head_alone_without_a_usable_upstream`: four cases, each giving exactly {m2, m1}: no upstream configured; upstream configured and `refs/remotes/origin/main` deleted; `branch.main.remote` naming a remote that does not exist; `HEAD` detached at m2.
  - `current_branch_of_a_branch_with_no_commit_shows_its_upstream`: `git checkout --orphan fresh`, upstream of `fresh` set to `origin/main`: rows are {u1, m1}. Without an upstream: a complete, empty graph, no error.
  - `current_branch_obeys_the_limit`: ten commits on `main`, limit 4: 4 rows, `truncated`, and `past_limit` of the fifth-newest is true.
  - `a_branch_left_out_by_the_scope_is_outside_it`: in `CurrentBranch`, `outside_scope(s1)` is true; `outside_scope(m1)` (has a row) is false; of a commit no reference points at (made with `commit-tree`) false; of `"not an id"` false. In `All` on the same repository, `outside_scope(s1)` is false. With ten commits on `main`, a tag on the second-oldest and limit 4: in `All`, `outside_scope` of the tagged commit is false and `past_limit` is true; in `CurrentBranch`, the fifth-newest commit (a parent of the last row) has `outside_scope` false and `past_limit` true, and the tagged commit, which that walk never reached, has `outside_scope` true.

- [ ] **Step 5: Run them: they fail** (s1 has a row; `outside_scope` does not exist).

- [ ] **Step 6: Implement.** In `Walk::tips` (`store.rs:769`): the labels are collected from every reference in every scope, as now; only what is pushed to `tips` depends on the scope. In `CurrentBranch` the tips are `HEAD`'s commit when it has one, then the upstream's commit when `HEAD` names a branch (born or not), an upstream is configured for it, and the upstream reference exists and peels to an object. The upstream reference: `branch.<name>.merge` itself when `branch.<name>.remote` is `.`, otherwise what `gix.branch_remote_tracking_ref_name(branch, Direction::Fetch)` returns. Any failure on the way means no upstream, never an error.
  `outside_scope`: false in `All`; otherwise true when the id is a key of `labels`, has no row and is not in `unloaded`. (Task 2 adds Mine's own case.) The store keeps its scope for this.
  Update the module comment of `graph/mod.rs` and the doc comments of `start` and `tips` to say what the scope changes.

- [ ] **Step 7: Run** `cargo test -p memegit-core --test graph` and `cargo test -p memegit-core --test repo`: pass. Run `cargo bench -p memegit-core --bench graph -- --gate` (needs `npm run fixtures` once): every gate passes; put the numbers in the report.

- [ ] **Step 8: `npm run check` exits 0. Commit.**

---

### Task 2: Core: Mine, and the bench for both new scopes

**Files:**
- Modify: `crates/core/src/graph/store.rs`, `crates/core/benches/graph.rs`
- Test: `crates/core/tests/graph.rs`

**Interfaces:**
- Consumes: `GraphScope`, `GraphOptions`, `GraphStore::start`/`start_exact`/`outside_scope` from Task 1; the test helper `scoped` there (give it an `email` argument or add a sibling).
- Produces: no new name. `GraphScope::Mine` now behaves as the spec says, and `outside_scope` is also true, in `Mine`, for a commit the walk took and gave no row.

What "mine" is: a person (`store.rs` interns `name \0 email`) is the person's own when `GraphOptions::email` is `Some(e)` and the commit's author e-mail equals `e` after both are trimmed and lowercased (`str::to_lowercase`). With `email: None` nobody is.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/graph.rs`. Commits by two authors are made with `git -c user.name=… -c user.email=… commit` (or `commit-tree` with the author environment), with explicit times where order matters. Each test runs for `exact` in `[false, true]` unless it says otherwise.
  - `mine_is_all_with_the_others_removed`: on the 3,000-commit fixture (`history()`, six authors, one of them `finley@example.com`), limit 1,000: the ids of Mine's rows equal the ids of All's rows at the same limit, filtered to rows whose author name is `Finley Rook`, in the same order. Also at limit `ALL`.
  - `mine_matches_the_email_whatever_its_case_or_spacing`: commits authored as `Ada@Example.com`; `email: Some(" ada@example.COM ")` shows them.
  - `mine_without_an_email_shows_nothing`: `email: None`: complete, 0 rows, no error.
  - `a_line_joins_only_a_row_and_its_parent`: history a1 ← b1 ← a2 ← a3 (a by the person, b by another; newest last): 3 rows a3, a2, a1; a3's row has an edge from its own lane to a2's lane; a2's row has no edge of its own (its parent has no row); no row has a passing edge. Checked by the same rule as `every_commits_lines_end_at_its_parents` (`tests/graph.rs:383`), adapted: every line that leaves a row ends at a row whose commit is a parent of it.
  - `a_merge_keeps_only_the_lines_to_the_persons_own_parents`: a merge by the person of one own parent and one foreign parent: one own edge.
  - `mine_counts_walked_commits_toward_the_limit`: ten commits, alternating authors, newest by the person, limit 4: exactly the person's commits among the newest 4 have rows (2 rows); `truncated` is true; `past_limit` of the fifth-newest is true.
  - `a_row_at_the_cut_keeps_its_line_to_an_own_parent_not_loaded`: the last walked commit is the person's and so is its parent (not loaded): its row has an own edge running off the bottom, as `rows_at_the_cut_keep_their_lines_toward_parents_not_loaded` (`:762`) checks for All; when that parent is by another author, it has none.
  - `mine_needs_the_sorted_walk_exactly_when_all_does`: on the repository of `a_side_branch_with_a_slow_clock_needs_the_exact_order` (`:427`), with its commits spread over two authors, the streaming store's `needs_exact()` in Mine equals All's (true); on a repository with ordered clocks both are false.
  - `the_sorted_walk_orders_mine_as_all`: on that slow-clock repository, exact Mine's row ids equal exact All's row ids filtered by author, in order.
  - `a_commit_walked_and_not_shown_is_outside_the_scope`: in Mine, `outside_scope` of a commit by another author within the limit is true; of an own commit (has a row) false; of a commit past the limit false, with `past_limit` true; of a stash-like commit false.
  - `mine_is_searched_and_found_by_row`: `search` returns only Mine's row numbers; `index_of` of an own commit is its row in Mine; `index_of` of a foreign commit is `None`.
  - `a_mine_walk_with_no_rows_reports_once_complete`: `on_progress` is called at least once, and its last call has `complete: true, known: 0`.

- [ ] **Step 2: Run them: they fail** (Mine shows All's rows).

- [ ] **Step 3: Implement in the streaming walk.** In `Walk::place` (`store.rs:997`): a commit that is not the person's gets `Status::Placed` and nothing else (no `lanes.place`, no columns, `self.placed` unchanged); its id goes to a list of hidden commits. A commit that is the person's is placed with only those of its parents that are still pending and are the person's (a parent's author is in `self.pending`). `Walk::take`'s test for a parent placed before its child (`:931-937`) is untouched, which is what makes Mine need the sorted walk when All does. Whether a person is the person's own is decided once per interned person, not per commit.

- [ ] **Step 4: Implement in the sorted walk.** `run_exact` (`:641`) and `lay_out_exact` (`:1060`): every taken commit is ordered as now (the children counts use every parent link); only the person's commits are given to `lanes.place` and pushed to `order`, with the parents filtered as in Step 3 (a parent not loaded keeps its line only when its author is the person's; its author is still in `self.pending` when the links are made). With no row placed the store stays empty (`Data::rows` reads `oids.len()` when `rows_to_nodes` is empty: do not hand over columns without an order).

- [ ] **Step 5: The hidden list.** On completion the store gets the ids of the commits taken and not shown, sorted (as `unloaded` is, `:616-627`); `outside_scope` in `Mine` is a binary search of it. Count it in `heap_bytes`.

- [ ] **Step 6: Run** `cargo test -p memegit-core --test graph`: pass, including every test that existed before.

- [ ] **Step 7: The bench.** In `crates/core/benches/graph.rs` the sample subprocess takes the scope; add samples, on the 100,000-commit fixture at limit `FIXTURE_COMMITS`, for `Mine` with `email: Some("finley@example.com")` (streaming and sorted) and `CurrentBranch` (streaming), each with gate lines held to the existing constants: time to `FIRST_ROWS` known < `FIRST_ROWS_MS` (streaming only), time to complete < `COMPLETE_MS`, added resident memory < `RESIDENT_LIMIT`. The Mine sample asserts it ended with at least `FIRST_ROWS` rows (a run with no rows measures nothing). All's existing samples and gate lines are unchanged. The sorted Mine store holds every walked commit's columns plus the hidden list: if it does not pass the memory gate, drop what the hidden commits do not need (their messages) before handing the columns over, and say so in the report.

- [ ] **Step 8: Run** `cargo bench -p memegit-core --bench graph -- --gate`: exit 0. Put every gate line in the report, All's beside the numbers from Task 1's report.

- [ ] **Step 9: `npm run check` exits 0. Commit.**

---

### Task 3: App state and commands: a scope per tab

**Files:**
- Modify: `src-tauri/src/state.rs`, `src-tauri/src/commands/read.rs`, `src-tauri/src/events.rs`, `src-tauri/src/lib.rs`, `src/ipc/bindings.ts` (generated: `npm run bindings`)
- Modify (only what the new fields break): `src/**/*.test.ts*` stand-ins that build a `GraphLength`, `GraphProgress`, `GraphIndex` or `GraphMatches`, and `src/features/graph/GraphCanvas.tsx` / `SearchBox.tsx` only if `tsc` fails without it.
- Test: the test modules of `state.rs` and `commands/read.rs`

**Interfaces:**
- Consumes from Task 1: `GraphScope`, `GraphOptions`, `GraphStore::start`/`start_exact`/`outside_scope`, `Repo::user_email`.
- Produces:

```rust
// state.rs
pub struct Graph {
    pub generation: u32,
    pub store: GraphStore,
    pub exact: bool,
    pub limit: u32,
    /// The scope it was built in.
    pub scope: GraphScope,
    /// `user.email` when it started.
    pub email: Option<String>,
}
impl AppState {
    /// Makes `scope` the scope of tab `id` and returns the graph now in place: a new one,
    /// one generation later, built in `scope`; or the current one when `scope` is the
    /// scope last asked for. The closed-tab error when `id` has no graph.
    pub fn set_graph_scope(&self, id: RepoId, scope: GraphScope) -> Result<Arc<Graph>>;
}

// commands/read.rs
pub struct GraphLength { pub generation: u32, pub known: u32, pub complete: bool, pub truncated: bool,
    pub scope: GraphScope, pub limit: u32, pub email: Option<String> }
pub struct GraphIndex { pub generation: u32, pub index: Option<u32>, pub past_limit: bool,
    /// The commit has no row because of the graph's scope; see `GraphStore::outside_scope`.
    pub outside_scope: bool }
pub struct GraphMatches { /* as now */ pub scope: GraphScope }
#[tauri::command]
pub async fn graph_set_scope(state: State<'_, AppState>, id: RepoId, scope: GraphScope) -> Result<GraphLength, CoreError>;

// events.rs
pub struct GraphProgress { pub id: RepoId, pub generation: u32, pub known: u32, pub complete: bool, pub truncated: bool,
    pub scope: GraphScope, pub limit: u32, pub email: Option<String> }
```

In TypeScript (generated): `type GraphScope = "All" | "CurrentBranch" | "Mine"`, `commands.graphSetScope(id, scope): Promise<GraphLength>`, and the new fields in snake case as above (`outside_scope`).

- [ ] **Step 1: Write the failing state tests** (beside the graph-generation tests near `state.rs:1440`, using `complete_graph` at `:1725` and the `before_install` hook):
  - `a_scope_change_replaces_the_graph_in_that_scope`: a repository with `main` and a branch `side` holding one more commit. After `set_graph_scope(id, CurrentBranch)` the returned graph has `generation` one higher and `scope == CurrentBranch`; once complete it has no row for `side`'s commit and `store.outside_scope` of it is true.
  - `the_scope_last_asked_for_again_changes_nothing`: the same scope twice: the second call returns the same generation.
  - `all_mine_all_asked_quickly_ends_in_all`: with `before_install` holding the Mine graph before it is put in place, a second thread asks for All; when both return, the tab's graph has `scope == All`, and the same holds after it completes and after a later `refs_changed`.
  - `every_later_graph_keeps_the_tabs_scope`: after `set_graph_scope(id, CurrentBranch)`: `refs_changed`, `replace_graph`, `set_graph_commit_limit` to another value, and a repository whose streaming walk needs the sorted walk (the fixture the existing exact-replacement test uses) each give a graph with `scope == CurrentBranch`.
  - `a_scope_belongs_to_its_tab`: two tabs; changing one leaves the other's graph and generation alone. A tab closed and opened again starts in `All`.
  - `a_graph_carries_the_email_it_started_with`: `user.email` set in the repository's own configuration: `graph.email` is it; after `git config user.email other@example.com` and `refs_changed`, the next graph carries the new one.
  - `a_scope_for_a_closed_tab_is_the_closed_tab_error`.

- [ ] **Step 2: Write the failing command tests** in `commands/read.rs` (beside `:414-600`):
  - `graph_len_says_the_scope_the_limit_and_the_email`.
  - `graph_set_scope_answers_with_the_new_graph`: the answer's `generation` is the new one and `scope` the one asked, before any row is known.
  - `graph_index_of_says_when_the_scope_left_a_commit_out`: `outside_scope` true for `side`'s commit in `CurrentBranch`; false, with `past_limit` true, for a commit past the limit.
  - `a_search_says_the_scope_it_searched`.
  - `graph_set_scope` joins `every_graph_command_on_a_gone_repository_gives_the_missing_folder_error`.
  - Progress: with a listener recording events, every event of a graph carries that graph's `scope`, `limit` and `email`.

- [ ] **Step 3: Run them: they fail to compile, then fail.**

- [ ] **Step 4: Implement.** The tab's scope (the one last asked for) lives in `GraphSlot`. Every place a graph is started for a tab that has a slot builds it in the slot's scope: `start_replacement` (`state.rs:735`) reads it under the lock it holds and hands it to `start_graph`; the first graph of a tab (`sync_graphs`, `:843`) is `All`. `start_graph` reads `repo.user_email()` and builds `GraphOptions`. `set_graph_scope` compares with the slot's scope under the lock, sets it, and replaces the graph as `replace_graph` does (`:667`), returning the slot's graph after the replacement. The progress listener (`graph_listener`, `lib.rs:104-121`) must be able to fill `scope`, `limit` and `email` for the generation that reports, including a generation not yet put in place: carry them from `start_graph` into the listener call. Register `graph_set_scope` in `specta_builder()` (`lib.rs:37-40`).

- [ ] **Step 5: `npm run bindings`**, then make `tsc --noEmit` and `vitest run` pass by adding the new fields to the stand-ins that build these types (scope `"All"`, a limit, `email: null`, `outside_scope: false`). No interface behaviour changes in this task.

- [ ] **Step 6: Run** `cargo test -p memegit`: pass. **`npm run check` exits 0. Commit.**

---

### Task 4: Interface: the chips, the words, and the graph following the scope

**Files:**
- Create: `src/features/graph/ScopeChips.tsx`, `src/features/graph/ScopeChips.test.tsx`, `src/features/graph/limitText.test.ts` (if none exists)
- Modify: `src/features/graph/limitText.ts`, `src/features/graph/GraphCanvas.tsx`, `src/features/graph/SearchBox.tsx`, `src/features/layout/Workspace.tsx`, `src/features/actions/context.ts`
- Test: `src/features/graph/GraphCanvas.test.tsx`, `src/features/graph/search.test.tsx`, `src/app.whole.test.tsx` (one appended test)

**Interfaces:**
- Consumes from Task 3 (in `src/ipc/bindings.ts`): `GraphScope`, `commands.graphSetScope`, and the fields `scope`, `limit`, `email` on `GraphLength` and `GraphProgress`, `outside_scope` on `GraphIndex`, `scope` on `GraphMatches`.
- Produces:

```ts
// limitText.ts
export function endLine(scope: GraphScope, limit: number): string;
export function noneMine(limit: number, truncated: boolean, email: string): string;
export function olderThanLoaded(limit: number): string;           // text unchanged
export function searchWhere(scope: GraphScope): string;           // "", " in this branch", " in your commits"
export const NO_EMAIL = "Set user.email in Git to see your commits.";
export const SHOWING_ALL = "Showing all commits to show this one.";
export const SCOPES: { scope: GraphScope; label: string }[];      // All, Current branch, Mine, in that order

// GraphCanvas.tsx
export type GraphInfo = { scope: GraphScope; limit: number; email: string | null };
// GraphHandle gains:  setScope(scope: GraphScope): void;
// Props gain:         onInfo?: (info: GraphInfo) => void;   // called when any of the three changes

// ScopeChips.tsx
export function ScopeChips(props: { info: GraphInfo | null; onChoose: (scope: GraphScope) => void }): JSX.Element;

// context.ts: WorkspaceContext gains (optional in the type, as `selectedOid` is, for test stand-ins)
graphInfo?: () => GraphInfo | null;
```

- [ ] **Step 1: Words.** Failing tests in `limitText.test.ts` for each sentence of Global Constraints with N = 1000 written `1,000` (`endLine` for the three scopes, `noneMine` cut and not cut, `searchWhere`); then implement. `endLine("All", n)` gives today's sentence. The e-mail in `noneMine` goes through `oneLine`.

- [ ] **Step 2: Chips: failing tests** in `ScopeChips.test.tsx`:
  - a `radiogroup` named `Commits shown` holds three `radio`s named `All`, `Current branch`, `Mine`; the one whose scope is `info.scope` has `aria-checked="true"`, the others `"false"`;
  - a click on an unchecked chip calls `onChoose` with its scope and does not change which chip is checked (the checked chip follows `info` only);
  - a click on the checked chip calls nothing;
  - Tab reaches only the checked chip; Right and Left move focus to the next and previous available chip, wrapping, and call `onChoose` with it;
  - with `info.email === null`, `Mine` has `aria-disabled="true"` and the title `NO_EMAIL`; a click on it and the arrow keys never choose it;
  - with `info === null`, no chip is checked and none can be chosen;
  - the checked chip differs from the others by more than a colour class (assert a border-width or font-weight class that the others lack).

- [ ] **Step 3: Implement `ScopeChips`** with plain buttons carrying `role="radio"`, the existing colour tokens (`bg-surface`, `border-border`, `border-accent`, `text-fg`, `text-fg-muted`), `rounded border px-2 py-0.5 text-xs`, and `focus-visible:outline-accent`. No new component library, no new token. Run the tests: pass. Commit.

- [ ] **Step 4: The graph view: failing tests** in `GraphCanvas.test.tsx` (the file's stand-in for `commands` gains `graphSetScope`):
  - `the scope, limit and e-mail a graph reports reach onInfo`: from `graph_len`'s answer and from a progress event of a newer generation; `onInfo` is not called again while none of the three changes.
  - `setScope asks the core and follows its answer`: `setScope("Mine")` calls `graphSetScope(id, "Mine")` once; the answer (a newer generation, `known: 0`) is applied: `onInfo` gets `scope: "Mine"` before any progress event.
  - `the end line names the scope and the limit`: a complete, cut graph in `CurrentBranch` with `limit: 1000` and `known: 1000` shows the Current branch sentence; in `Mine` with `known: 37`, `limit: 1000` the Mine sentence with `1,000`, one row below row 36.
  - `a complete Mine graph with no rows says so`: `known: 0`, cut: the cut sentence with the e-mail; not cut: the other; with `email: null`: `NO_EMAIL`. The text is in the same element the end line uses (`data-graph-end`), at row 0.
  - `the notice for a commit older than the limit names the limit, not the rows`: in `Mine` with `known: 37`, `limit: 1000`: `olderThanLoaded(1000)`.
  - `after a scope change the graph scrolls to the selected commit when it is kept`: selected commit at row 400 in the old graph and row 3 in the new: `scrollTop` shows row 3.
  - `after a scope change that drops the selection the graph is at the top`: `onSelect(null)` and `scrollTop === 0`.
  - `a new generation in the same scope keeps the position`: as the existing generation tests assert; must still pass unchanged.
  - `revealing a commit the scope left out changes the scope to All and shows it`: scope `CurrentBranch`, complete; `reveal(oid)`; `graph_index_of` answers `index: null, outside_scope: true`; then exactly one `graphSetScope(id, "All")`; when the All graph answers `index: 7` the commit is selected, scrolled to, and `notifyInfo(SHOWING_ALL)` is called once.
  - `a commit the scope left out that All cannot show either`: as above, and the All graph answers `index: null, past_limit: true` once complete: one `graphSetScope` call in total, `notifyInfo(olderThanLoaded(limit))` once, no `SHOWING_ALL`, and no further `graphSetScope` call when later progress events arrive.
  - `a selected commit the scope leaves out is deselected without changing the scope`: the selection (not a reveal) with `outside_scope: true`: `onSelect(null)`, no `graphSetScope`.
  - `a stash or unknown commit changes nothing`: `index: null, outside_scope: false, past_limit: false` on reveal: no `graphSetScope`, no notice (the existing test at `:529` still passes).

- [ ] **Step 5: Implement in `GraphCanvas.tsx`.** `apply` (`:243`) keeps `scope`, `limit` and `email` of the current generation and calls `onInfo` when one changes; `onEnd` uses `endLine(scope, limit)`, or the no-rows sentence for a complete Mine graph with `known === 0`. `locate` (`:326`) uses `limit` for `olderThanLoaded` and, for the commit to reveal only, turns `outside_scope` into one `setScope("All")` with the reveal kept; the notice is shown when that commit's row is then found. A scope change (a replaced graph whose `scope` differs from the one before) sets where the view goes: the selected commit's row once found, the top when the selection is dropped or there is none.

- [ ] **Step 6: Run** `npx vitest run src/features/graph`: pass. Commit.

- [ ] **Step 7: Search count: failing tests** in `search.test.tsx`: with `scope: "CurrentBranch"` the count reads `3 of 12 in this branch` (and `No matches in this branch`); with `"Mine"`, `2 matches in your commits`; with `"All"` every existing expectation is unchanged, including `in the newest 1,000 commits` for a cut graph. In a narrow scope the "in the newest N commits" wording is not used. Implement in `describe` (`SearchBox.tsx:158`). Pass.

- [ ] **Step 8: Workspace.** `Workspace.tsx:327-339`: the History section's bar shows `<ScopeChips>` before the search field, in one row; `info` is React state fed by the graph's `onInfo`; `onChoose` calls `graph.current?.setScope`. `WorkspaceContext.graphInfo` returns the latest `info`. Append one test to `src/app.whole.test.tsx`: with the whole app mounted and the stand-in core answering `graph_set_scope`, a click on `Current branch` sends `graph_set_scope` for the active tab, and the chip becomes checked only after the answer.

- [ ] **Step 9: `npm run check` exits 0** (the bundle gate included). **Commit.**

---

### Task 5: Palette actions, the palette's commit heading, and the documents

**Files:**
- Modify: `src/features/actions/appActions.ts`, `src/features/palette/commitSearch.ts`, `README.md`
- Create: `docs/smoke/milestone-9.md`
- Test: `src/features/actions/actions.test.tsx`, `src/features/actions/golden.test.tsx`, `src/features/palette/palette.test.tsx`

**Interfaces:**
- Consumes from Task 4: `WorkspaceContext.graphInfo`, `GraphHandle.setScope`, `NO_EMAIL`, `SCOPES`; from Task 3: `GraphMatches.scope`.
- Produces: three view actions with ids `view.scope.all`, `view.scope.branch`, `view.scope.mine`.

- [ ] **Step 1: Failing tests** in `actions.test.tsx`:
  - `viewActions` holds the three actions, after `view.search`, with the labels of Global Constraints, `preview: null` and no `command`;
  - the action of the scope shown (`graphInfo().scope`) is disabled with `Already shown.`; the others are enabled and `run` calls `ws.graph()?.setScope` with their scope;
  - `view.scope.mine` is disabled with `NO_EMAIL` when `graphInfo().email` is null (and with `Already shown.` when Mine is shown, whatever the e-mail);
  - when `graphInfo` is absent or returns null, all three are disabled with `The history is still loading.`
  Update the golden lists in `golden.test.tsx` for the three new rows.

- [ ] **Step 2: Implement in `viewActions`** (`appActions.ts:59-72`). Run: pass.

- [ ] **Step 3: The palette's commit heading: failing tests** in `palette.test.tsx`: for matches with `scope: "CurrentBranch"` the heading is `Commits in this branch`; with `"Mine"`, `Your commits`; with `"All"` it is what it is today, cut or not. Implement at `commitSearch.ts:59`. Pass.

- [ ] **Step 4: Documents.** `README.md`: a short paragraph where the graph is described: the three scopes, what each shows, that Mine goes by `user.email`, that every scope is bounded by the commit limit, and that the scope is per tab and starts at All. `docs/smoke/milestone-9.md`, in the form of `docs/smoke/milestone-8.md`, a checklist a person runs in the real app:
  1. the chips' look in light and dark theme, and the chosen chip told apart without colour;
  2. each scope on a repository with several branches and authors, against `git log --oneline HEAD @{upstream}` and `git log --all --author=<email>` limited to the newest N;
  3. keyboard: Tab to the group, arrows, and a screen reader announcing "Commits shown, radio group";
  4. Mine with `user.email` unset (chip disabled, tooltip);
  5. a branch clicked in the branch list while in Current branch (scope goes to All, the notice);
  6. scope change at a limit of 100,000 on a large repository feels immediate and never shows a blank graph;
  7. a rebase in progress in Current branch (HEAD alone), and the graph after it ends;
  8. two tabs keep their own scope; a restart starts at All.

- [ ] **Step 5: `npm run check` exits 0. Commit.**

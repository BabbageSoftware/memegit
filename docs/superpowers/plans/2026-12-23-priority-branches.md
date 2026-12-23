# Priority Branches Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The person orders a repository's most significant local branches; the left panel lists them first with their number, and the graph gives each a fixed lane, the first leftmost.

**Architecture:** The list is an app setting keyed by the repository's common Git directory. The app passes it to the graph walk in `GraphOptions`; the walk marks each commit on a priority branch's first-parent line and the lane assigner keeps the leftmost lanes for those lines. The interface reads and writes the list through two commands and orders the left panel itself.

**Tech Stack:** Rust (`memegit-core` with gix, `src-tauri` with tauri-specta), React 19 + TypeScript, vitest.

**Spec:** `docs/superpowers/specs/2026-12-23-git-flow-and-priority-branches-design.md`, Part 1 only. Part 2 (git flow) has its own plan later.

## Global Constraints

- At most 16 names on a list. Names are local branch short names.
- The list is never written into the repository, is not a step, and never waits for a running write.
- A name with no local branch stays on the list and takes no place: no number, no lane.
- With an empty list, or a list none of whose names is a branch, graph rows are exactly today's, row for row.
- Speed: with no priority branch the walk does nothing more than today. The first rows never wait for a pass over history: at most the commit limit of commits is read per branch, and no more than the rows being placed need. `cargo bench -p memegit-core --bench graph -- --gate` passes.
- The layout record (`Log`) and its replay (`Log::layout`) keep their format.
- Words, verbatim: `Make NAME a priority branch`, `Remove NAME from the priority branches`, `Priority branches…`, dialog title `Priority branches`, help line `The first is the most significant: on top in the list, leftmost in the graph.`, mark `no such branch`, labels `Move NAME up`, `Move NAME down`, `Add a branch:`, button `Done`. Palette id `branch.priority`.
- The working row is unchanged.
- `npm run check` passes at the end of every task. Bindings are regenerated with `npm run bindings`, never edited by hand.
- Work on a task branch from `main`. Never push. Never commit `TIDEWATER_SPEC.md`.

## Review Focus

1. Two priority branches at the same commit (`develop` just created from `main`): the first in order owns the commits; the second's lane is empty; nothing panics. Test in Task 2.
2. A settings file edited by hand: `priority_branches` of the wrong shape, with invalid names, repeats or 100 names. The bad parts are dropped and the rest of the file is kept. Test in Task 3.
3. Dropping a dragged branch on a priority line of the left panel, with and without filter text: the drop lands on the branch under the pointer, not on the branch that had that line by name order. Test in Task 4.
4. Two tabs on worktrees of one repository: a change of the list in one tab shows in the other's panel and graph. Test in Task 3 (both tabs get the change) and Task 4 (the panel reloads on a references change).
5. A branch on the list deleted or renamed outside the app while the dialog is open: its row turns to `no such branch` and its buttons still work. Test in Task 4.

## File Structure

- `crates/core/src/graph/layout.rs`: lane rule (modify).
- `crates/core/src/graph/mod.rs`: `GraphOptions.priority` (modify).
- `crates/core/src/graph/priority.rs`: which commit belongs to which priority line (create).
- `crates/core/src/graph/store.rs`: the walk uses it (modify).
- `crates/core/src/repo.rs`: `Repo::common_dir`, `is_branch_name` (modify).
- `crates/core/src/steps/mod.rs`, `engine.rs`: `UndoDone.renamed_branch` (modify).
- `src-tauri/src/settings.rs`, `state.rs`, `commands/priority.rs` (create), `commands/history.rs`, `commands/steps.rs`, `lib.rs`.
- `src/features/priority/priority.ts` (store and pure helpers), `PriorityDialog.tsx`, `priority.test.tsx` (create).
- `src/features/refs/RefsPanel.tsx`, `src/features/refs/actions.ts`, `src/features/actions/refActions.ts`, `paletteActions.ts`, `src/features/layout/Workspace.tsx` (modify).
- `docs/smoke/milestone-13-priority-branches.md` (create).

Order: Task 1, then Tasks 2 and 3 in parallel, then Task 4.

---

### Task 1: Lanes kept for priority lines

**Files:**
- Modify: `crates/core/src/graph/layout.rs`, `crates/core/src/graph/mod.rs`, `crates/core/src/graph/store.rs` (call sites only), every `GraphOptions { .. }` literal in `crates/` and `src-tauri/`.
- Test: the `tests` module of `layout.rs`.

**Interfaces:**
- Produces:
  - `GraphOptions { limit, scope, email, priority: Vec<String> }`; `GraphOptions::all` sets `priority: Vec::new()`. Doc: local branch short names, most significant first; a name that is no local branch is ignored. The walk ignores the field until Task 2.
  - `Lanes::reserve(&mut self, lanes: usize)`: keeps lanes `0..lanes` for priority lines; called before the first `place`.
  - `Lanes::place(&mut self, node: u32, parents: &[u32], is_merge: bool, line: Option<u16>, log: &mut Log) -> Result<(), TooManyLanes>`: `line` is the priority line the commit is on.

- [ ] **Step 1: Write the failing tests** in `layout.rs`. Give the test helper `layout` a reserved count and a line per commit: `layout(reserved: usize, commits: &[(u32, &[u32], Option<u16>)])`; the three existing tests pass `0` and `None` and keep their assertions.

```rust
#[test]
fn a_priority_commit_takes_its_lane_under_a_newer_ordinary_commit() {
    // 0: a feature's tip, newer. 1: main's tip. Both have parent 2, on main's line.
    let rows = layout(1, &[(0, &[2], None), (1, &[2], Some(0)), (2, &[], Some(0))]);
    assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [1, 0, 0]);
    assert_eq!(lines(&rows[0]), [(1, 1)]);
    // Main's line goes straight on; the feature's bends into lane 0 at commit 2.
    assert_eq!(lines(&rows[1]), [(0, 0), (1, 0)]);
    assert_eq!([rows[1].color, rows[2].color], [0, 0]);
    assert_ne!(rows[0].color, 0);
}

#[test]
fn a_second_line_bends_into_the_first_where_they_meet() {
    // 0: develop's tip (line 1). 1: main's tip (line 0). 2: on main's line, parent of both.
    let rows = layout(2, &[(0, &[2], Some(1)), (1, &[2], Some(0)), (2, &[], Some(0))]);
    assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [1, 0, 0]);
    assert_eq!(lines(&rows[0]), [(1, 1)]);
    assert_eq!(lines(&rows[1]), [(0, 0), (1, 0)]);
    assert_eq!([rows[0].color, rows[1].color], [1, 0]);
}

#[test]
fn an_ordinary_line_never_takes_a_reserved_lane() {
    // Nothing is on a priority line: both reserved lanes stay empty.
    let rows = layout(2, &[(0, &[1, 2], None), (1, &[3], None), (2, &[3], None), (3, &[], None)]);
    assert!(rows.iter().all(|r| r.lane >= 2));
    assert!(rows.iter().flat_map(|r| &r.edges).all(|e| e.from >= 2 && e.to >= 2));
    assert!(rows.iter().all(|r| r.color >= 2));
}

#[test]
fn a_merge_into_a_priority_line_opens_its_lane_right_of_the_reserved_ones() {
    // 0: a merge on main's line of 1 (main) and 2 (a release's tip).
    let rows = layout(2, &[(0, &[1, 2], Some(0)), (2, &[1], None), (1, &[], Some(0))]);
    assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [0, 2, 0]);
    assert_eq!(lines(&rows[0]), [(0, 0), (0, 2)]);
}

#[test]
fn a_line_whose_lane_is_taken_is_placed_as_an_ordinary_commit() {
    // Lane 0 waits for 2; commit 1 claims line 0 too.
    let rows = layout(1, &[(0, &[2], Some(0)), (1, &[], Some(0)), (2, &[], Some(0))]);
    assert_eq!([rows[0].lane, rows[1].lane, rows[2].lane], [0, 1, 0]);
}

#[test]
fn reserved_lanes_survive_a_checkpoint() {
    // As `layout_from_a_checkpoint_matches_layout_from_the_start`, with 2 reserved lanes
    // and every third commit `Some(0)`: rows 600..700 replayed equal the whole layout's.
}
```

- [ ] **Step 2: Run** `cargo test -p memegit-core --lib graph::layout`. Expected: FAIL, `reserve` and the fifth argument do not exist.

- [ ] **Step 3: Implement** in `Lanes` (new field `reserved: usize`):
  - `reserve(n)`: `reserved = n`, `slots` grown to `n` free lanes, `next_color = n`.
  - Trailing free lanes are popped only while `slots.len() > reserved`. `free_lane` looks from lane `reserved` on.
  - `line = Some(i)` counts only when `i < reserved` and lane `i` is free or waits for `node`; otherwise the commit is placed as `None`.
  - **On a line `i`:** the lane is `i`; the colour is lane `i`'s when it waited for `node`, else `i`. Every other lane waiting for `node` goes to `ended`. The first parent always continues in lane `i` (`CONTINUE`), also when another lane waits for it. Other parents as today.
  - **Not on a line:** the lane is the leftmost lane `>= reserved` waiting for `node`, else a free one with a new colour. Every other lane waiting for `node` goes to `ended`, reserved ones included. Parents as today.
  - `Log`, `RowRecord`, the op words and `Log::layout` do not change.
  - Update the two callers in `store.rs` (`Walk::place`, `lay_out_exact`) to pass `None`, and add `priority: Vec::new()` to every `GraphOptions` literal.

- [ ] **Step 4: Run** `cargo test -p memegit-core` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS; every earlier graph test unchanged and green.

- [ ] **Step 5: Commit** `feat(core): lanes kept for priority lines; GraphOptions carries the list`.

---

### Task 2: The walk puts priority lines in their lanes

**Files:**
- Create: `crates/core/src/graph/priority.rs`
- Modify: `crates/core/src/graph/store.rs`, `crates/core/src/graph/mod.rs` (module line and the `GraphOptions` and module docs), `crates/core/benches/graph.rs`
- Test: `crates/core/tests/graph.rs`

**Interfaces:**
- Consumes: Task 1's `Lanes::reserve`, `Lanes::place(.., line, ..)`, `GraphOptions.priority`.
- Produces: no new public API. `GraphRow.lane` and `.color` follow the spec's graph rules.

- [ ] **Step 1: Write the failing tests** in `tests/graph.rs`. Helper: `fn with_priority(repo: &Repo, scope: GraphScope, names: &[&str]) -> Vec<GraphRow>` (limit `ALL`, waits for completion, `email: None`), and `lane_of(rows, store, oid)`. Use `t.commit_at(msg, seconds)` so the order is fixed. Each test builds its repository with `t.git`.

```rust
// main: A - B. feature (from B): F, newer than everything on main.
#[test] fn main_keeps_the_left_lane_under_a_newer_feature()
// priority ["main"]: A and B lane 0, colour 0; F lane 1. Priority []: F lane 0 (today).

// main: A - M (merge of release R, --no-ff). develop from A: D1 - D2. release from D1: R.
#[test] fn a_git_flow_history_reads_main_then_develop()
// priority ["main","develop"]: A, M lane 0; D1, D2 lane 1; R lane >= 2.
// priority ["develop","main"]: D2, D1, A lane 0; M lane 1; R lane >= 2.

#[test] fn a_name_with_no_branch_takes_no_lane()
// priority ["nope","main"] gives the same rows as ["main"]; ["nope"] the same as [].

#[test] fn two_priority_branches_at_one_commit_give_it_to_the_first()
// develop created at main's tip; priority ["main","develop"]: every row lane 0; no row in lane 1.

#[test] fn commits_fetched_on_the_upstream_are_on_the_branchs_line()
// main at B, tracking refs/remotes/origin/main at D (B - C - D), set with `update-ref` and
// `branch.main.remote`/`.merge` plus a remote `origin`. priority ["main"]: B, C, D lane 0.

#[test] fn a_diverged_upstream_keeps_its_own_commits_out_of_the_lane()
// main: B - L. origin/main: B - U. priority ["main"]: L and B lane 0; U lane >= 1.

#[test] fn current_branch_keeps_priority_lanes_for_lines_it_only_passes()
// main: A. develop from A: D1 - D2 - D3. feature from D1: F, checked out. No upstream.
// Scope CurrentBranch, priority ["main","develop"]: rows are F, D1, A; F lane 2, D1 lane 1, A lane 0.

#[test] fn mine_carries_a_line_through_other_peoples_commits()
// main: A (me) - B (someone else) - C (me). Scope Mine, e-mail mine, priority ["main"]:
// rows C and A, both lane 0.

#[test] fn the_exact_walk_gives_the_same_priority_rows()
// On the git-flow history above, `start_exact` and `start` with ["main","develop"] give equal rows.

#[test] fn every_line_still_ends_at_its_parent_with_priority_branches()
// `assert_lines_reach_parents` on the 3,000-commit fixture with priority = its two
// branches with the most first-parent commits (read with `git for-each-ref`), All and exact.
```

- [ ] **Step 2: Run** `cargo test -p memegit-core --test graph`. Expected: the new tests FAIL (lanes are today's).

- [ ] **Step 3: Implement.** The spec's rule: a branch's line is the commits reached from its start by first parents; a commit on several lines belongs to the first in list order.

  In `priority.rs`, `pub(super) struct Lines` holding:
  - `starts: Vec<ObjectId>`, one per priority branch that exists, in list order (index = line = lane);
  - `claims: HashMap<ObjectId, u8>`, commits a line claims before the walk has reached them;
  - `cursors`, one per line whose start the walk does not start from: the next unclaimed commit of the chain, its committer time, and hops made.

  In `store.rs`:
  - `Walk` gains `lines: Lines` and `owner: Vec<u8>` per walk node (`u8::MAX`: on no line).
  - `tips()` already lists every local branch. For each name of `options.priority`, in order, that is a local branch with tip `L`: the start is the upstream's commit `U` (`upstream_of`) when `U != L` and the branch is behind it and not ahead (`read::refs::walk`, bounded by the commit limit: ahead 0, behind > 0); else `L`. `claims.entry(start).or_insert(line)`. Then `lanes.reserve(starts.len())`.
  - `reach`, when it makes a node: `owner.push(claims.get(&id).copied().unwrap_or(u8::MAX))`.
  - After the tips are reached: every start that is not a node gets a cursor.
  - `Walk::place`, before the `Mine` early return: `own = owner[node]`; when it is a line, the first entry of `parent_nodes` (the first parent as `take` recorded it) gets `owner[p] = owner[p].min(own)`. Then `lanes.place(.., line, ..)` with `own` as `Option<u16>`.
  - **Cursors** (only `CurrentBranch` has any): in `run`, when a node with time `t` is taken from the queue and before it joins its group, each cursor advances while its commit's committer time is `>= t` and its hops are under the commit limit: claim the commit (set `owner` when it is already a node, else `claims.entry(id).or_insert(line)` keeping the lower line), then move to its first parent, reading only that commit's parents and committer time. A missing or unreadable commit ends the cursor.
  - **Exact walk:** cursors run to their end right after the tips are reached. `lay_out_exact` takes `owner: &mut [u8]`, and when it pops a node does the same first-parent `min` and passes the line to `place`.
  - With `options.priority` empty: no `Lines` work at all, `reserve(0)`.

- [ ] **Step 4: Run** `cargo test -p memegit-core`. Expected: PASS, the earlier graph tests included (`the_same_repository_always_gives_the_same_rows`, the skew tests).

- [ ] **Step 5: Bench.** In `benches/graph.rs` add fresh-process samples for scope `All` and `CurrentBranch` with two priority branches of the fixture, held to the existing first-rows and complete gates. Run `npm run fixtures` then `cargo bench -p memegit-core --bench graph -- --gate`. Expected: exit 0; report the two new lines' numbers next to the unprioritised ones.

- [ ] **Step 6: Commit** `feat(core): the graph walk keeps a lane for each priority branch's line`.

---

### Task 3: The list in the app's settings, and its commands

**Files:**
- Modify: `crates/core/src/repo.rs`, `crates/core/src/steps/mod.rs`, `crates/core/src/steps/engine.rs`, `src-tauri/src/settings.rs`, `src-tauri/src/state.rs`, `src-tauri/src/commands/mod.rs`, `src-tauri/src/commands/history.rs`, `src-tauri/src/commands/steps.rs`, `src-tauri/src/lib.rs`, `src/ipc/bindings.ts` (generated), `src/test/bindings.ts`
- Create: `src-tauri/src/commands/priority.rs`
- Test: the `tests` modules of `settings.rs` and `state.rs`; `crates/core/tests/repo.rs`; `crates/core/tests/undo_refs.rs`

**Interfaces:**
- Consumes: Task 1's `GraphOptions.priority`.
- Produces:
  - core: `Repo::common_dir(&self) -> &Path` (canonical; equal for every worktree of a repository); `memegit_core::is_branch_name(name: &str) -> bool` (in-process: `refs/heads/<name>` is a valid reference name, and `name` is not empty, not `HEAD`, does not start with `-` or `refs/`).
  - core: `UndoDone.renamed_branch: Option<RenamedBranch>`, `pub struct RenamedBranch { pub from: String, pub to: String }` (serde, specta): set when the undone step was a branch rename; `from` is the name the step gave, `to` the name the undo brought back.
  - `settings::MAX_PRIORITY_BRANCHES: usize = 16`; `Settings.priority_branches: BTreeMap<String, Vec<String>>`, keyed by `common_dir` as a string.
  - `AppState::priority_branches(&self, id: RepoId) -> Result<Vec<String>>`
  - `AppState::set_priority_branches(&self, id: RepoId, names: Vec<String>) -> Result<Vec<RepoId>>`: saves; returns every open tab of that repository (same key), `id` included. The same list again saves nothing and returns no tabs.
  - `AppState::rename_priority_branch(&self, id: RepoId, from: &str, to: &str) -> Result<Vec<RepoId>>`: replaces `from` by `to` in place when it is on the list; no tabs when it is not.
  - commands `priority_branches(id) -> Vec<String>` and `priority_branches_set(id, names: Vec<String>) -> Vec<String>` (the list as saved); in TypeScript `commands.priorityBranches`, `commands.priorityBranchesSet`.

- [ ] **Step 1: Write the failing tests.**

```rust
// settings.rs
#[test] fn a_priority_list_of_the_wrong_shape_is_dropped_and_the_file_kept()
// {"theme":"Dark","priority_branches":"x"} and ..:[1,2] and ..:{"/r":"main"} each load with
// theme Dark and no lists; no settings.json.bad is written.
#[test] fn priority_names_are_cleaned_on_reading()
// {"/r":["main","", "-x","a..b","main","develop", 7]} loads as {"/r":["main","develop"]};
// 20 valid names load as the first 16; a key whose list ends empty is dropped.
#[test] fn a_change_of_the_priority_list_is_saved_with_sync()   // needs_sync is true

// state.rs (with the file's own fixture)
#[test] fn the_priority_list_is_kept_per_repository_and_survives_a_restart()
// set ["main","develop"] on tab a; tab b (another repository) reads []; a new AppState
// on the same config dir reads ["main","develop"] for a.
#[test] fn a_bad_priority_list_is_refused_and_changes_nothing()
// ["a..b"] => Err "“a..b” is not a branch name."; 17 names => Err
// "The priority list holds at most 16 branches."; ["main","main"] is saved as ["main"].
#[test] fn setting_the_priority_list_replaces_the_graph_with_one_built_with_it()
// after set(["main"]) and repo_changed(Refs) for the returned tabs, the tab's graph has a
// later generation and `graph.priority == ["main"]`. (The lanes themselves are Task 2's.)
#[test] fn two_tabs_on_worktrees_of_one_repository_share_the_list()
// open the main worktree and a linked one; set in the first returns both ids; the second
// reads the same list.
#[test] fn a_rename_keeps_the_branchs_place()
// list ["main","develop"]; rename_priority_branch(id,"develop","dev") => ["main","dev"];
// renaming a branch that is not on the list returns no tabs and saves nothing.

// crates/core/tests/undo_refs.rs
#[test] fn undoing_a_rename_says_which_branch_got_its_name_back()
// branch_rename("topic","topic2") then undo: renamed_branch == Some({from:"topic2", to:"topic"});
// undoing any other step: None.

// crates/core/tests/repo.rs
#[test] fn a_linked_worktree_has_its_repositorys_common_dir()
#[test] fn branch_names_are_checked_without_git()
// true: "main", "feature/login", "v1.0"; false: "", "HEAD", "-x", "refs/heads/x", "a..b",
// "a b", "x.lock", "a~1".
```

- [ ] **Step 2: Run** `cargo test -p memegit-core --test repo --test undo_refs` and `cargo test -p memegit --lib`. Expected: FAIL, the names do not exist.

- [ ] **Step 3: Implement.**
  - `settings.rs`: the field with `#[serde(deserialize_with = ...)]` in the style of the file's other lenient readers: anything but an object of arrays is empty; each list keeps strings that pass `is_branch_name`, first occurrence only, at most 16; empty lists are dropped. `Default` is empty.
  - `state.rs`: the three methods. `set_priority_branches` refuses (with the two messages above, `ErrorKind::Internal`, saving nothing) before it cleans repeats; an empty list removes the key. It saves like `set_graph_commit_limit` (`sync: true`, kept in memory only without a config dir). `start_graph` fills `GraphOptions.priority` from the settings for the repository's key, and `Graph` gains `pub priority: Vec<String>` (what it was started with, like `limit` and `email`).
  - `commands/priority.rs`: both commands run off the main thread like the settings commands. `priority_branches_set` calls `events::repo_changed(&app, tab, vec![ChangeScope::Refs])` for every tab returned, so each tab's graph is replaced and its interface reads again.
  - `commands/history.rs` `branch_rename`: on success, `rename_priority_branch(id, &old, &new)` before `repo_changed`. `commands/steps.rs` `undo_run`: on success with `renamed_branch`, the same with its `from` and `to`. In both, a tab returned other than `id` also gets `repo_changed(.., Refs)`. A failure to save the list is logged with `eprintln!` and does not fail the rename or the undo.
  - `engine.rs`: fill `renamed_branch` where `UndoDone` is built, from the undone step's kind and arguments.
  - Register both commands in `lib.rs`; `npm run bindings`; add the two commands to the test stand-in in `src/test/bindings.ts` (default: `priorityBranches` resolves `[]`, `priorityBranchesSet` resolves its argument).

- [ ] **Step 4: Run** `npm run check`. Expected: PASS.

- [ ] **Step 5: Commit** `feat(app): priority branches per repository in the settings, with their commands; the list follows a rename and its undo`.

---

### Task 4: The left panel, the menu, the dialog

**Files:**
- Create: `src/features/priority/priority.ts`, `src/features/priority/PriorityDialog.tsx`, `src/features/priority/priority.test.tsx`, `docs/smoke/milestone-13-priority-branches.md`
- Modify: `src/features/refs/RefsPanel.tsx`, `src/features/refs/actions.ts` (`DialogRequest`), `src/features/actions/refActions.ts`, `src/features/actions/paletteActions.ts`, `src/features/layout/Workspace.tsx`
- Test: `src/features/priority/priority.test.tsx`, `src/features/refs/RefsPanel.test.tsx`, `src/features/refs/menus.test.tsx`, `src/features/actions/golden.test.tsx`, `src/features/palette/palette.test.tsx`

**Interfaces:**
- Consumes: `commands.priorityBranches(id)`, `commands.priorityBranchesSet(id, names)` from Task 3.
- Produces, in `priority.ts`:
  - `MAX_PRIORITY = 16`
  - `priorityOf(repoId: RepoId): readonly string[]` (the list as last read; `[]` before), `usePriority(repoId): readonly string[]`
  - `loadPriority(repoId: RepoId): Promise<void>`; `setPriority(repoId: RepoId, names: string[]): Promise<void>` (a failure is told through the app's usual error notice and leaves the store as it was); `forgetPriority(repoId)`
  - `ranked(priority: readonly string[], locals: readonly { name: string }[]): string[]`: the names that are local branches, in list order
  - `byPriority<T extends { name: string }>(locals: readonly T[], priority: readonly string[]): T[]`: the ranked ones first in list order, then the rest in the order given
  - `DialogRequest` gains `{ kind: "PriorityBranches" }`.

- [ ] **Step 1: Write the failing tests.**

```ts
// priority.test.tsx
test("ranked keeps list order and skips names with no branch")
// ranked(["staging","main","develop"], [{name:"develop"},{name:"main"}]) → ["main","develop"]
test("byPriority puts ranked branches first and keeps the rest in order")
// locals a, develop, main, z; priority ["main","nope","develop"] → main, develop, a, z
test("the dialog lists the names in order with their numbers and marks a missing branch")
// list ["main","staging","develop"], locals main and develop: rows "1 main", "staging no such branch", "2 develop"
// (a missing name has no number)
test("Move develop up saves the new order at once")
// click the button named "Move develop up" → priorityBranchesSet(id, ["develop","main"])
test("the first row's up and the last row's down are disabled")
test("Remove takes the name off the list; a missing name can be removed too")
// button named "Remove staging from the priority branches"
test("Add a branch offers only local branches not on the list and appends the chosen one")
test("the picker is disabled at 16 names")
test("a branch that disappears while the dialog is open turns to no such branch")
// rerender with locals without develop: its row says "no such branch"; its buttons still call set
test("Done closes; there is no Cancel")

// RefsPanel.test.tsx
test("priority branches come first under LOCAL with their numbers")
// locals a, develop, main; priority ["main","develop"]: lines read main, develop, a;
// main's line has an element labelled "Priority 1", develop's "Priority 2", a's none
test("a detached HEAD's line stays above the priority branches")
test("the filter keeps priority order among the lines it keeps")
test("a drop on the second line lands on the second priority branch")
// drag a onto the line at index 1 with priority ["main","develop"]: the drop target is develop;
// the same with filter text "e" (develop, then … by name)
test("the panel reads the list again on every references read")
// priorityBranches resolves ["main"], then ["develop"] after a refresh: the order follows

// menus.test.tsx
test("a local branch offers Make NAME a priority branch, or Remove when it is one")
// ids branch.priority.add / branch.priority.remove, then branch.priority "Priority branches…";
// on the current branch, a branch checked out in another worktree, and any other branch
test("Make NAME a priority branch is disabled at 16 with its reason")
// "The priority list is full (16 branches)."
test("the priority entries are not disabled while a write runs")

// palette.test.tsx
test("Priority branches… is in the palette and opens the dialog")   // id branch.priority
```

- [ ] **Step 2: Run** `npx vitest run src/features/priority src/features/refs src/features/palette`. Expected: FAIL.

- [ ] **Step 3: Implement.**
  - `priority.ts`: a module store keyed by repository id, in the style of `src/features/steps/store.ts`.
  - `Workspace.tsx`: `loadPriority(repoId)` on mount and on every references read it already handles; `forgetPriority` when the tab's workspace goes; pass `usePriority(repoId)` to `RefsPanel` as `priority`; show `PriorityDialog` for the `PriorityBranches` request with the references as shown.
  - `RefsPanel.tsx`: one new prop `priority: readonly string[]`. Order the local branches once, where the panel takes the references it draws (`byPriority`), so every index into the local branches (lines, drop hit-test, the current branch's line, the drag mark) sees the same order. A ranked branch's line starts with its number in a fixed-width slot (`aria-label="Priority N"`); when at least one branch is ranked, the other local lines get an empty slot of that width so the names line up; with none ranked the lines are today's.
  - `refActions.ts`: for a `Local` target, after the branch's last entry in each of its three menus, a separator and: `branch.priority.add` (`Make NAME a priority branch`, disabled at 16 with `The priority list is full (16 branches).`) or `branch.priority.remove` (`Remove NAME from the priority branches`), then `branch.priority` (`Priority branches…`). `preview: null`. They do not take `busy`. They read `priorityOf(bench.repoId)` and call `setPriority`.
  - `paletteActions.ts`: `branch.priority`, `Priority branches…`, after `newWorktreeAction`.
  - `PriorityDialog.tsx`, in the app's `Modal`: title `Priority branches`, the help line, a row per name (number for a branch that exists, `no such branch` otherwise, three icon buttons with the labels above), `Add a branch:` with a select of the local branches not on the list, `Done`. Every press calls `setPriority` with the whole new list.
  - `docs/smoke/milestone-13-priority-branches.md`, in the form of `docs/smoke/milestone-12-auto-fetch.md`: choose two branches and see the panel order and the lanes; reorder; a newer feature does not take lane 1; `Current branch` and `Mine` keep the lanes; a fetched `main` shows its new commits in lane 1; remove all and see today's graph; rename a priority branch and undo it; quit and reopen; two tabs on two worktrees.

- [ ] **Step 4: Run** `npm run check`. Expected: PASS. Update `golden.test.tsx`'s expected local-branch menus for the three new entries, and nothing else in it.

- [ ] **Step 5: Commit** `feat(ui): priority branches: first under LOCAL with their numbers, the branch menu, the palette and the dialog`.

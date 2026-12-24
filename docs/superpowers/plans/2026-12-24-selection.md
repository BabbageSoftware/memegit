# Selection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Text is selectable only where it is typed or copied; the graph selects a run of commits along one line, with a menu for the run (cherry-pick, squash, drop, rebase, copy ids).

**Architecture:** Text selection is switched off by one style rule for the window and switched on by a short list of selectors, with one `selectstart` guard for Select All. A run is answered by the core (`graph_run`: first parents read from the repository, rows from the graph store) and held by commit ids in the workspace beside today's selected commit, which becomes the run's anchor. Squash and drop reuse the interactive rebase dialog through a preset; cherry-picking a run is one new write under the existing `CherryPick` step kind.

**Tech Stack:** Rust (`crates/core`, gix, the Git CLI), Tauri 2 commands with tauri-specta bindings, React 19 + TypeScript, Tailwind 4, CodeMirror 6, vitest, cargo test.

**Spec:** `docs/superpowers/specs/2026-12-24-selection-design.md`

**Code maps** (read the one for your side before the code; they give `path:line` for everything named here): `.superpowers/sdd/recon-selection-ui.md`, `.superpowers/sdd/recon-selection-core.md` (in the main checkout, git-ignored).

## Global Constraints

- Every sentence shown to a person is copied verbatim from this plan or the spec. New ones: `These commits include a merge.`; `These are the newest commits of BRANCH. Reset BRANCH to the commit below them instead.`; `A selection holds at most 200 commits.`; `N commits selected`; `Could not copy. Select the text and press ⌘C.`
- Menu labels: `Cherry-pick N commits`, `Squash N commits…`, `Drop N commits…`, `Rebase interactively from here…`, `Copy N commit ids`. N is at least 2.
- A commit id from the interface is untrusted: the core takes only full ids (`parse_oid`), checks each is a commit, and passes ids to Git after `--end-of-options`.
- Every write is a step (`self.step(`), is listed in `spec::STEPS` and `preview::OPERATIONS`, and has a preview key that a test runs (`TESTED`).
- A run is held by commit ids, never by row numbers. Row numbers mean something only inside one graph generation.
- Nothing is added to the graph's frame: no allocation per frame for a run (the id set is built when the run changes), no listener that lives longer than one press.
- A run holds at most `MAX_RUN = 200` commits and reaches at most `REACH = 5_000` rows from its anchor.
- The one-commit ways (click, its menu, the arrow keys, search, reveal) keep today's behaviour, except: a press that moves on a row that is not selected starts a run instead of dragging that commit.
- `npm run check` exits 0 at the end of every task. Bindings are generated (`npm run bindings`), never edited by hand.
- Git floor is 2.35: no `cherry-pick --empty=`.
- Commit by path, never `git add -A`; never commit `TIDEWATER_SPEC.md`; never push. Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Other sessions have uncommitted work in `crates/core/src/write/conflict_ops.rs`, `write/runner.rs`, `write/rebase_interactive.rs`, `read/rebase_list.rs`: do not edit those four files.

## Decisions the spec left open

- **The full id.** The details panel shows 10 characters today. It now shows the full id, which is what can be copied.
- **The operation log's command** sits inside a button, where a selection may not start. An open entry's output block starts with the full command as its first line (`$ ` + command); the block is selectable.
- **Refusals.** A refusal's text carries `select-text`, the one mark for copyable text. Being an alert (`role="alert"`) selects nothing by itself: a live error notice is one, and its title and buttons select nothing; its message and detail carry the mark. A scan of the sources fails if an alert other than the notice card comes without it.
- **Which child continues a line upward** (the spec's "the line the anchor's dot is drawn on"): among the rows above, the nearest row whose commit's first parent is the run's newest commit and whose colour equals that commit's colour; when none has that colour, the nearest such row.
- **With no run selected, a right click does not change the selection** (today's behaviour). With a run selected, a right click outside it selects that row first.
- **The palette** shows the run's entries in place of the anchor commit's while a run is selected.
- **Shift+Up or Shift+Down toward the anchor** shortens the run by one without asking the core.
- **`cherry_pick_run` takes ids newest first**, as the graph shows them, and applies them oldest first.
- **A commit of the run already on the branch** (an empty pick) stops the cherry-pick as one commit does today; `Skip` goes on with the rest.

## Review Focus

1. A run that holds a commit already applied on the branch: the pick stops in progress with Git's message; `Skip` goes on with the rest; one undo takes back every commit made. (Task 3)
2. The graph is read again while a run is selected or being dragged out (a fetch lands, the scope changes): the run stays when its commits still form one, else the anchor alone; no row of the old generation stays painted. (Task 4)
3. A drag that never gets its release (the window loses focus, the pointer is cancelled, Escape): listeners and the scroll timer are gone, and only the one click after a finished drag is swallowed. (Task 4)
4. Select All (⌘A, the Edit menu) with the focus outside a field, and in a read-only diff: nothing outside that field or diff is selected. (Task 1)
5. Ids that are not what the interface should send: one id, 201 ids, a repeated id, an abbreviated id, `--abort`, a merge commit: refused before Git runs, nothing in progress afterwards. (Task 3)

---

## Order

Tasks 1, 2 and 3 are independent (1: interface only; 2 and 3: core, both add a Tauri command, so their bindings are regenerated after merging). Task 4 needs Task 2. Task 5 needs Tasks 3 and 4. Task 6 last.

---

### Task 1: Text is selectable only where it is typed or copied

**Files:**
- Modify: `src/styles/theme.css` (`@layer base`)
- Create: `src/features/selection/guard.ts`, `src/features/selection/guard.test.ts`, `src/styles/selection.test.ts`
- Modify: `src/App.tsx` (install the guard once), `src/features/commit/CommitDetails.tsx`, `src/features/undo/UndoDialog.tsx`, `src/features/oplog/StepRow.tsx`, `src/features/notify/Card.tsx`, `src/features/confirm/ConfirmDialog.tsx`, `src/features/remotes/PromptDialog.tsx`, `src/features/remotes/CloneDialog.tsx`, `src/features/worktrees/RemoveWorktreeDialog.tsx`, `src/features/remotes/RemoveRemoteDialog.tsx`, `src/features/diff/DiffEditor.tsx`, and their tests

**Interfaces:**
- Produces: `installSelectionGuard(): () => void` and `selectable(target: EventTarget | null): boolean` in `guard.ts`; the class `select-text` (Tailwind's) as the one mark for copyable read-only text.

- [ ] **Step 1: Write the failing style test** `src/styles/selection.test.ts`, reading `theme.css` as `cursor.test.ts` does:

```ts
it("the window selects no text", () => {
  expect(decl(":root", "user-select")).toBe("none");
  expect(decl(":root", "-webkit-user-select")).toBe("none");
});
it("text entry, editors and refusals select text", () => {
  const sel = ruleWith("user-select", "text").selector;   // exactly one such rule
  for (const part of [TEXT_ENTRY, ".cm-content", '[role="alert"]']) expect(normal(sel)).toContain(normal(part));
});
```
`TEXT_ENTRY` is `src/features/menu/contextGuard.ts`'s. The new rule must not hold `cursor`, and must sit after the existing arrow rule so `cursor.test.ts` still passes unchanged.

- [ ] **Step 2: Run** `npx vitest run src/styles` — the two new tests fail, `cursor.test.ts` passes.

- [ ] **Step 3: Add the two rules** to `@layer base` in `theme.css`: `:root { user-select: none; -webkit-user-select: none; }` and one rule giving `user-select: text; -webkit-user-select: text;` to the text-entry selector, `.cm-content` and `[role="alert"]`. Run the style tests: pass.

- [ ] **Step 4: Write the failing guard tests** `guard.test.ts`:

```ts
it("a selection may start in a field, an editor, the terminal and copyable text", () => {
  for (const html of ['<input id="t">', '<textarea id="t"></textarea>', '<div class="cm-editor"><div id="t"></div></div>',
                      '<div class="xterm"><div id="t"></div></div>', '<p class="select-text"><b id="t">x</b></p>', '<p role="alert" id="t">x</p>'])
    expect(startsAt(html)).toBe(true);            // selectstart dispatched on #t is not cancelled
});
it("a selection may not start anywhere else, or on the page itself", () => {
  expect(startsAt('<p id="t">label</p>')).toBe(false);
  expect(startsAt(document.body)).toBe(false);    // what Select All with no field focused sends
});
it("a text node counts as its parent", () => { /* selectstart on the text node inside .select-text: allowed */ });
it("removing the guard removes the listener", () => { /* after the returned function runs, nothing is cancelled */ });
```

- [ ] **Step 5: Implement `guard.ts`**: one capture `selectstart` listener on `document` that cancels the event unless `selectable(e.target)`; `selectable` is `closest(TEXT_ENTRY + ", .cm-editor, .xterm, .select-text, [role=alert]")` on the target or, for a text node, its parent. Install it once in `App.tsx`. Run: pass.

- [ ] **Step 6: Mark the copyable text, test first.** In each component's existing test file add one assertion that the element holds `select-text`, then add the class:
  - `CommitDetails.tsx` header: summary, body, author line, committer line, id line. The id line shows `details.oid` in full (`break-all`), parents stay 7 characters. Test: `expect(screen.getByText(OID)).toHaveClass("select-text")` with `OID` 40 characters.
  - `UndoDialog.tsx`: the `Commands` list.
  - `StepRow.tsx`: the output `<pre>`; an open entry renders it whenever it is open (also with no output) and its text starts with `` `$ ${command}\n` ``. Test: opening an entry with command `git status` and output `clean` shows a `<pre>` whose text is `$ git status\nclean`.
  - `Card.tsx`: message and detail. `ConfirmDialog.tsx`: body. `PromptDialog.tsx`: the text. `CloneDialog.tsx`: the destination path. `RemoveWorktreeDialog.tsx`: the lines block. `RemoveRemoteDialog.tsx`: its sentences.
  - A refusal under a dialog's field that has no `role="alert"` (`remotes/RemoteFieldDialog.tsx`, `remotes/AddRemoteDialog.tsx`): `select-text`.

- [ ] **Step 7: Select All in a read-only diff, test first.** `DiffEditor` test: with the read-only view focused, `Mod-a` selects the whole document (`view.state.selection.main` spans `0..doc.length`) and the page's own Select All is not used. Implement with CodeMirror's `selectAll` on `Mod-a` for the read-only view. If the app's Edit menu takes ⌘A before the page sees the key, the guard cancels the page-wide selection (the event's target is the page); keep that.

- [ ] **Step 8: Run** `npm run check` — exit 0. **Commit:** `feat(selection): text is selectable only where it is typed or copied`.

---

### Task 2: The core says which commits a run takes

**Files:**
- Create: `crates/core/src/graph/run.rs`, `crates/core/tests/graph_run.rs`
- Modify: `crates/core/src/graph/mod.rs`, `crates/core/src/graph/store.rs` (reads the run needs: a row's id, colour and whether the store is complete), `src-tauri/src/commands/read.rs`, `src-tauri/src/lib.rs`, `crates/core/benches/graph.rs`, `src/ipc/bindings.ts` (generated)

**Interfaces:**
- Produces (Rust, `memegit_core::graph`):

```rust
pub const MAX_RUN: usize = 200;
pub const REACH: u32 = 5_000;

#[derive(Deserialize, specta::Type, Clone, Debug)]
pub enum RunTo {
    /// As far as this commit's row (a full id).
    Row(String),
    /// One commit above this one (the run's newest, a full id), on its line.
    Newer(String),
    /// One commit below this one (the run's oldest, a full id): its first parent.
    Older(String),
}

#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct RunCommit { pub oid: String, pub row: u32, pub summary: String, pub author: String, #[specta(type = i32)] pub time: i64, pub is_merge: bool }

#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct Run {
    /// Newest first. Empty when the anchor is not a row of this graph; one commit when nothing else is taken.
    pub commits: Vec<RunCommit>,
    /// Whether it stopped at `MAX_RUN` or `REACH`.
    pub capped: bool,
}

pub fn run(repo: &Repo, store: &GraphStore, anchor: &str, to: &RunTo) -> Result<Run>
```
- Produces (Tauri): `graph_run(state, id: RepoId, anchor: String, to: RunTo) -> Result<GraphRun, CoreError>` with `GraphRun { generation: u32, commits: Vec<RunCommit>, capped: bool }`; TypeScript `commands.graphRun(id, anchor, to)`.

**The rule** (`shown(c)`: `c` is a row of the store; `fp(c)`: the first parent read from the repository, when shown):
- Ids are checked with `parse_oid`; an id that is not a full id is an error. An anchor that is not shown gives `commits: []`. A `Row` target that is not shown gives the anchor alone.
- `Row(t)`, `t` below the anchor: from the anchor, take `fp` after `fp` while the next one's row is at or above `t`'s row.
- `Row(t)`, `t` above the anchor: follow `fp` from `t`; if it reaches the anchor before passing the anchor's row, the run is `t` down to the anchor. Otherwise climb from the anchor: the child of the current newest is, among rows above it and at or below `t`'s row, the nearest row whose commit's `fp` is that newest and whose colour equals its colour, or the nearest such row when none has that colour; repeat until no child.
- `Newer(f)`: the child of `f` by the same child rule, looked for up to `REACH` rows above; then as `Row(child)`. No child: the run as it is (`Row(f)`).
- `Older(f)`: `fp(f)`; then as `Row(fp)`. None: `Row(f)`.
- A target further than `REACH` rows from the anchor counts as the row at that distance, with `capped: true`. More than `MAX_RUN` commits: the `MAX_RUN` nearest the anchor, `capped: true`.
- While the store is still filling, id-to-row is a linear scan: never look an id up once per commit over the whole store; map the ids of the rows between the two ends once.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/graph_run.rs` on `TestRepo` (control row order with `commit_at`), each building a complete `GraphStore` and calling `run`. Names and what each asserts (ids as subjects, newest first):
  - `a_run_down_takes_first_parents_to_the_target_row`: linear `e d c b a`; anchor `d`, `Row(b)` gives `[d, c, b]`, `capped == false`, each `row` equals `index_of`.
  - `rows_of_another_line_between_are_not_taken`: `main`: `a m1 m2`, `topic` from `a`: `t1 t2`, times interleaved so rows are `m2 t2 m1 t1 a`; anchor `m2`, `Row(a)` gives `[m2, m1, a]`.
  - `a_run_down_stops_at_the_last_first_parent_above_the_target`: same repository; anchor `m2`, `Row(t1)` gives `[m2, m1]`.
  - `a_run_up_to_a_descendant_follows_its_first_parents`: anchor `a`, `Row(t2)` gives `[t2, t1, a]`; `Row(m2)` gives `[m2, m1, a]`.
  - `a_run_up_past_another_line_climbs_the_anchors_own_line`: anchor `t1`, `Row(m2)` gives `[t2, t1]`; `Row(m1)` gives `[t1]`.
  - `at_a_fork_the_climb_keeps_the_anchors_colour`: anchor `a` with children `m1` and `t1` and an unrelated newest root line `u` on top; `Row(u)` gives the chain through the child whose row colour equals `a`'s (assert by reading the rows' colours from `store.rows`, not by name), and that chain's every commit has the one below as first parent.
  - `a_merge_continues_by_its_first_parent`: `main` merges `topic` (`M`); anchor `M`, `Row(a)` gives `M` then `main`'s commits only; `commits[0].is_merge`.
  - `one_step_older_and_newer`: linear; anchor `c`: `Older(c)` gives `[c, b]`, `Older(b)` gives `[c, b, a]`, `Older(a)` (root) gives `[c, b, a]`; `Newer(c)` gives `[d, c]`; `Newer(e)` (tip) gives `[e, d, c]`.
  - `a_hidden_first_parent_ends_the_run`: scope `Mine` with the middle commit by another author; the run from the newest stops above it.
  - `the_run_is_capped_at_200_commits`: 250 linear commits; anchor tip, `Row(root)` gives 200 commits, the tip first, `capped`.
  - `ids_that_are_not_full_ids_are_refused_and_unknown_ones_give_no_run`: `anchor = "HEAD"` is `Err`; an anchor that is a full id of no commit gives `commits.is_empty()`; a `Row` of an unknown full id gives the anchor alone.

- [ ] **Step 2: Run** `cargo test -p memegit-core --test graph_run` — fails to compile (`graph::run` missing).

- [ ] **Step 3: Implement `graph/run.rs`** and the store reads it needs, by the rule above. Run the tests: pass.

- [ ] **Step 4: The Tauri command, test first.** In `src-tauri/src/commands/read.rs`, beside `graph_index_of`: `graph_run` reads the live graph and the repository off the runtime, answers with the graph's `generation`. Add to the missing-repository test the same `is_missing` assertion `graph_index_of_in` has. Register in `lib.rs`. Run `npm run bindings`.

- [ ] **Step 5: A gate in the bench.** In `crates/core/benches/graph.rs`, on the complete 100,000-commit store: `RUN_MS = 20.0` for `run(anchor = row 50_000, Row(row 52_000))` and for the same upward, slowest of 10, listed with the other gates. Run `cargo bench -p memegit-core --bench graph -- --gate` (needs `npm run fixtures`): every gate PASS; put the two numbers in the report.

- [ ] **Step 6: Run** `npm run check` — exit 0. **Commit:** `feat(graph): the core says which commits a run takes`.

---

### Task 3: Cherry-pick a run as one step

**Files:**
- Modify: `crates/core/src/write/history_ops.rs`, `crates/core/src/steps/spec.rs`, `crates/core/src/write/preview.rs`, `crates/core/tests/history_ops.rs`, `crates/core/tests/preview.rs`, `crates/core/tests/undo_refs.rs`, `crates/core/tests/conflict_ops.rs` (tests only; not `src/write/conflict_ops.rs`), `src-tauri/src/commands/history.rs`, `src-tauri/src/lib.rs`, `src/ipc/bindings.ts` (generated)

**Interfaces:**
- Produces (Rust): `impl RepoWriter { pub async fn cherry_pick_run(&self, oids: &[String]) -> Result<OpOutcome> }` (ids newest first; applied oldest first); `StepArgs::CherryPickRun { count: u32 }`; `PreviewKey::CherryPickRun` with template `git cherry-pick --end-of-options <commits>`.
- Produces (Tauri): `cherry_pick_run(app, state, id: RepoId, oids: Vec<String>, op_id: Option<String>) -> Result<OpOutcome, CoreError>`; TypeScript `commands.cherryPickRun(id, oids, opId)`.
- Step: `StepKind::CherryPick` (no new kind), titled `Cherry-pick N commits`.

- [ ] **Step 1: Write the failing tests.**
  - `history_ops.rs` `cherry_pick_run_applies_the_commits_oldest_first`: `topic` has `t1 t2 t3` touching three files; on `main`, `cherry_pick_run(&[t3, t2, t1])` is `Done`; `git log --format=%s -3` is `t3\nt2\nt1`; nothing in progress.
  - `cherry_pick_run_takes_two_to_200_full_ids_of_commits_once_each`: each of `&[t1]`, 201 ids, `&[t2, t2]`, `&[short(t2), t1]`, `&["--abort".into(), t1]`, `&[merge, t1]`, an id of no commit, is `Err`; after each, HEAD is unchanged and `status.in_progress` is `None`. The merge's message is the one-commit refusal's.
  - `cherry_pick_run_that_conflicts_stops_and_continue_finishes_the_rest`: `t2` conflicts with `main`; the result is `Conflicts`, `in_progress == Some(CherryPick)`; resolve, `op_continue` is `Done` and all three subjects are on `main`.
  - `a_commit_already_on_the_branch_stops_the_run_and_skip_goes_on` (Review Focus 1): `main` already holds `t2`'s change; the run is `Err` whose message ends `The cherry-pick is still in progress: continue or abort it.`; `op_skip` is `Done`; `main` gained `t1` and `t3` only.
  - `steps/spec.rs` `titles_follow_the_design_table`: `StepArgs::CherryPickRun { count: 4 }` under `CherryPick` titles `Cherry-pick 4 commits`.
  - `undo_refs.rs` `undo_of_a_cherry_pick_run_puts_the_branch_back`: after the three picks one undo leaves `main` at its old tip; and after the conflict-then-continue case the step is `CanBeUndone` and its undo does the same.
  - `preview.rs`: add `CherryPickRun` to `TESTED`; in `history_operations_run_their_templates` run `cherry_pick_run` and `assert_logged(&oplog, PreviewKey::CherryPickRun)`; `strictly_matches` lets `<commits>`, like `<paths>`, stand for several arguments.

- [ ] **Step 2: Run** `cargo test -p memegit-core --test history_ops cherry_pick_run` — fails to compile.

- [ ] **Step 3: Implement.** `cherry_pick_run`: before the turn, 2 to `MAX_RUN` ids, each `parse_oid`, none twice; in the turn `ensure_not_stopped`, then each through `single_parent_commit(.., "cherry-pick")`, then `run_may_stop(turn, GitCmd::new(["cherry-pick", "--end-of-options", <ids oldest first>]))`. Add `StepArgs::CherryPickRun`, its title arm, `("cherry_pick_run", &[StepKind::CherryPick])` in `STEPS`, the key in `PreviewKey`, `ALL` (length up by one, in every place that states it), `template()`, and `("cherry_pick_run", &[PreviewKey::CherryPickRun])` in `OPERATIONS`. Run the tests: pass.

- [ ] **Step 4: The Tauri command** in `commands/history.rs`, the shape of `cherry_pick` (`run_as_op`, then `repo_changed(.., ALL)` whatever the result); register it; `npm run bindings`.

- [ ] **Step 5: Run** `npm run check` — exit 0. **Commit:** `feat(history): cherry-pick a run of commits as one step`.

---

### Task 4: The graph selects a run

**Files:**
- Create: `src/features/graph/run.ts`, `src/features/graph/run.test.ts`, `src/features/graph/sweep.ts`, `src/features/graph/sweep.test.ts`, `src/features/commit/RunDetails.tsx`, `src/features/commit/RunDetails.test.tsx`
- Modify: `src/features/graph/GraphCanvas.tsx`, `src/features/graph/draw.ts`, `src/features/drag/drag.ts`, `src/features/drag/DragChip.tsx`, `src/features/actions/pairActions.ts`, `src/features/layout/Workspace.tsx`, `src/features/actions/context.ts`, and the tests `GraphCanvas.test.tsx`, `draw.test.ts`, `remoteMarks.perf.test.ts`, `drag.test.tsx`, `Workspace.test.tsx`

**Interfaces:**
- Consumes: `commands.graphRun(id, anchor, to: RunTo): Promise<GraphRun>`; `RunCommit`, `RunTo` from bindings (Task 2).
- Produces:

```ts
// run.ts
export type Run = { anchor: string; commits: RunCommit[]; capped: boolean };   // newest first, at least 2, the anchor at one end
export const runOf = (anchor: string, answer: { commits: RunCommit[]; capped: boolean }): Run | null;   // null under 2 commits or when the anchor is not an end
export const far = (run: Run): RunCommit;            // the end that is not the anchor
export const oldest = (run: Run): RunCommit;
export const idsOf = (run: Run): string[];           // newest first
export const shorter = (run: Run): Run | null;       // the far end back by one; null when only the anchor is left
export const sameRun = (a: Run | null, b: Run | null): boolean;   // same anchor and ids
export const holdsMerge = (run: Run): boolean;
// sweep.ts
export function watchSweep(e: PointerEvent, capture: Element, on: { start(): void; move(x: number, y: number): void; end(reason: "up" | "cancel"): void }): void;
// GraphCanvas props, added
run: Run | null;
onRun: (run: Run | null) => void;
onRunMenu?: (run: Run, x: number, y: number) => void;
// drag.ts
export type DragSource = … | { kind: "Run"; run: Run };      // dragName: `${n} commits`
// context.ts, WorkspaceContext
run?: () => Run | null;
// draw.ts, DrawInput
run: ReadonlySet<string> | null;
```
- `pairEntries` returns `[]` for a `Run` source in this task (Task 5 fills it).
- The workspace owns the run: `const [run, setRun]`; `setSelectedOid(oid)` clears it unless `oid === run.anchor`; it is not saved in `viewState`.

**Behaviour** (spec Part 2; the gestures in the view, `GraphView`):
- `click(y, detail, shift)`: with Shift, a selected commit and a loaded row that is not the anchor: ask `{ Row: row.oid }`. Without Shift: `choose` as today, and the run is dropped.
- A primary press with no modifier: on a reference's pill, drag it as today. On a row that is selected (the commit, or any commit of the run): `watchPress` as today, the source being the run when there is one. On any other loaded row: `watchSweep`; on `start` the pressed row is chosen (it becomes the anchor), each `move` asks `{ Row: oid of the row under the pointer }` when that row changed, `end("cancel")` (Escape, blur, pointercancel) leaves the anchor alone selected. The hover card's press follows the same rule.
- `watchSweep`: window listeners for this press only; starts after 4 px (`THRESHOLD`, exported from `drag.ts`); cancels the press's `mousedown` default once, so the caller gives the scroller the focus; holds the pointer on `capture` once started; swallows the one click after a started sweep (`swallowNextClick`, exported from `drag.ts`); every end removes every listener.
- While a sweep is on and the pointer is within 24 px of the scroller's top or bottom edge, or past it, the scroller scrolls on animation frames (6 px a frame at the edge, up to 24 px a frame 48 px past it) and the row under the pointer is asked again. The frame loop ends with the sweep.
- Asking: one `graphRun` in flight; a newer ask waits and replaces any other waiting one. An answer of another generation than the view's is dropped and asked again after the new rows arrive. An answer gives `runOf(anchor, answer)`: the view takes it (id set, one frame), tells the owner (`onRun`), says `N commits selected` in the graph's live region, and, when `capped`, `A selection holds at most 200 commits.`
- `key(key, shift)`: Shift+ArrowDown: when the far end is above the anchor, `shorter(run)`; else ask `{ Older: far }`. Shift+ArrowUp: the mirror, with `{ Newer: far }`. With no run the far end is the anchor. After the change the far end's row is scrolled into view (`RunCommit.row`). `Escape` with a run: the anchor alone, handled; with none: not handled, as today. Arrows without Shift: as today, and the run is dropped.
- A new generation with a run held (Review Focus 2): ask `{ Row: far }` again; `sameRun` keeps it (rows renewed), anything else drops it to the anchor. `locate()` finding the anchor gone clears both, as it clears the selection today.
- Right click: on a row of the run, `onRunMenu(run, x, y)`. With a run held, on a row outside it: `choose` that row, then `onMenu` as today. With no run: today's behaviour. The context-menu key and Shift+F10 with a run: `onRunMenu` below the far end's row.
- Painting: `drawGraph` fills a row when `r.oid === selectedOid || run?.has(r.oid)`; the set is built when the run changes.
- `RunDetails` (`{ run: Run }`), shown by the workspace in place of `CommitDetails` while a run is selected: a heading `N commits selected`; when `capped`, `A selection holds at most 200 commits.`; a list newest first, each line the id's first 7 characters (mono), the summary, the author and the date as `CommitDetails` formats one. No diff. Ids and summaries carry `select-text`.

- [ ] **Step 1: Write the failing tests for `run.ts` and `sweep.ts`.**
  - `run.test.ts`: `runOf` gives null for one commit and for an answer whose ends are not the anchor; `far` and `oldest` for the anchor at either end; `shorter` from 3 to 2 to null, from either side; `sameRun` ignores `row`; `holdsMerge`.
  - `sweep.test.ts`: `a press moved 3 px starts nothing and its click goes through`; `moved 4 px calls start once, then move with each point`; `the release ends it with "up" and the click after it is swallowed, the next one is not`; `Escape, a blurred window and a cancelled pointer end it with "cancel"` (Review Focus 3); `after any end the window has no listener of the sweep` (count `addEventListener`/`removeEventListener` on `window`); `the press's mousedown default is cancelled once`.

- [ ] **Step 2: Run** `npx vitest run src/features/graph/run.test.ts src/features/graph/sweep.test.ts` — fail (modules missing). **Implement both.** Run: pass.

- [ ] **Step 3: Write the failing graph tests** in `GraphCanvas.test.tsx` (add `graphRun` to the file's hoisted `commands`; `core.runFor(anchor, to)` answers with rows of the stub; rendering takes `run`/`onRun` from a small owner that keeps them in state, as the workspace will). New `describe("a run of commits")`:
  - `Shift+click asks the core from the anchor to that row and paints every commit of the answer`: `graphRun` called with `(3, oid(2), { Row: oid(5) })`; `onRun` called with a run of the answered ids; `recordCalls()` shows a `fillRect` in `theme.selection` at each answered row and at no row between that the answer lacks.
  - `a plain click, an arrow key and Escape go back to one commit`.
  - `a press on an unselected row moved 10 px selects that row and extends to the row under the pointer`; `while the pointer keeps to one row the core is asked once`; `a second ask waits for the first, and only the last waiting one is sent`.
  - `a press on the selected row moved 10 px drags the commit, as before`; `a press on a row of the run drags the run` (`currentDrag()?.source.kind === "Run"`); `a press on a branch's pill of an unselected row drags the branch`.
  - `near the bottom edge a sweep scrolls the graph and asks for the new row; the scrolling stops with the sweep`.
  - `Shift+Down extends by one older commit, Shift+Up toward the anchor shortens without asking`; `the far end is scrolled into view`.
  - `the live region says "3 commits selected"`, and the capped sentence when `capped`.
  - `a new generation asks again: the same commits keep the run, others leave the anchor` (Review Focus 2); `an answer of an old generation is dropped`.
  - `a right click on a row of the run asks for the run's menu; on a row outside it selects that row and asks for its menu; with no run it selects nothing`; `the context-menu key with a run asks for the run's menu`.
  Update the tests the new press rule changes, in `describe("dragging from the graph")` (they render `selectedOid={null}` and press a bare row): render with the pressed row selected where the test is about dragging a commit, and keep one test that a bare unselected row no longer drags. `draw.test.ts`, `remoteMarks.perf.test.ts`: `run: null` in every `DrawInput`; one new `draw.test.ts` case paints two rows of a set and not the row between.

- [ ] **Step 4: Run** `npx vitest run src/features/graph` — the new tests fail. **Implement** in `GraphCanvas.tsx`, `draw.ts`, `drag.ts` (`THRESHOLD`, `swallowNextClick` exported; the `Run` source and its name), `DragChip.tsx` (`N commits`), `pairActions.ts` (`[]` for a run). Run: pass, with `remoteMarks.perf.test.ts` unchanged in what it asserts.

- [ ] **Step 5: The workspace and the details, test first.** `RunDetails.test.tsx`: heading `3 commits selected`, three lines newest first with 7-character ids, the capped sentence only when capped. `Workspace.test.tsx`: `a run reported by the graph shows the run's details in place of the commit's`; `selecting another commit drops the run`; `a tab shown again has the anchor selected and no run` (`viewOf(repoId).selectedOid` is the anchor); `ws.run()` gives the run. Implement `RunDetails.tsx`, the workspace's `run` state and `onRunMenu` (it sets `menu` to `{ kind: "Run", run, x, y }`; Task 5 draws it), and `WorkspaceContext.run`.

- [ ] **Step 6: Run** `npm run check` — exit 0. **Commit:** `feat(graph): select a run of commits along one line`.

---

### Task 5: The run's menu

**Files:**
- Create: `src/features/actions/runActions.ts`, `src/features/actions/runActions.test.ts`, `src/features/graph/RunMenu.tsx`, `src/features/clipboard/copy.ts`, `src/features/clipboard/copy.test.ts`
- Modify: `src/features/refs/actions.ts` (`cherryPickRun`, `writeLabels`, `DialogRequest`), `src/features/rebase/plan.ts`, `src/features/rebase/RebaseDialog.tsx`, `src/features/actions/pairActions.ts`, `src/features/actions/paletteActions.ts`, `src/features/drag/DropMenu.tsx`, `src/features/layout/Workspace.tsx`, and the tests `plan.test.ts`, `rebase.test.tsx`, `pairActions.test.ts`, `actions.test.tsx`, `golden.test.tsx`, `menus.test.tsx`, `Workspace.test.tsx`

**Interfaces:**
- Consumes: `Run`, `idsOf`, `oldest`, `holdsMerge` (Task 4); `commands.cherryPickRun` (Task 3).
- Produces:

```ts
// runActions.ts
export const RUN_HOLDS_MERGE = "These commits include a merge.";
export const newestOfBranch = (branch: string) => `These are the newest commits of ${branch}. Reset ${branch} to the commit below them instead.`;
export function runMenuEntries(bench: Workbench, run: Run, busy: string | null): Entry[];
// refs/actions.ts
export const cherryPickRun = (bench: Workbench, run: Run) => op(bench, writeLabels.cherryPickRun(run), (opId) => commands.cherryPickRun(bench.repoId, idsOf(run), opId));
// writeLabels.cherryPickRun: `Cherry-picking ${n} commits`
// DialogRequest, the RebaseInteractive variant gains:
preset?: RebasePreset;
// rebase/plan.ts
export type RebasePreset = { action: "Squash" | "Drop"; ids: string[] };
export function presetLines(lines: Line[], preset: RebasePreset | undefined): Line[];
// clipboard/copy.ts
export function copyText(text: string): Promise<boolean>;   // false, with the notice `Could not copy. Select the text and press ⌘C.`, when the clipboard refuses
```

**The entries**, in order (`n` commits, `shown` the current branch as shown, `noHead`, `DETACHED`, `HOLDS_MERGE` as `commitActions.ts` has them):

| id | label | title | preview | disabled, first that applies |
|---|---|---|---|---|
| `run.cherryPick` | `Cherry-pick n commits` | `Applies these n commits on top of shown, oldest first` | `CherryPickRun` | busy; `RUN_HOLDS_MERGE` when `holdsMerge(run)`; `noHead` |
| separator | | | | |
| `run.squash` | `Squash n commits…` | `Joins these n commits into one. Opens the interactive rebase to edit the message.` | `RebaseInteractive` | busy; `noHead`; `DETACHED`; `HOLDS_MERGE` when `holdsMerge(run)` |
| `run.drop` | `Drop n commits…` | `Removes these n commits from shown. Opens the interactive rebase to confirm.` | `RebaseInteractive` | as squash; then `newestOfBranch(branch)` when the run's newest commit is the current branch's tip |
| `run.rebaseInteractive` | `Rebase interactively from here…` | `Reorders, rewords, squashes or drops the oldest of these commits and every later one of shown` | `RebaseInteractive` | as squash |
| separator | | | | |
| `run.copyIds` | `Copy n commit ids` | none | none | never |

- No entry carries a `ghost`.
- `run.squash` opens `{ kind: "RebaseInteractive", from: { Commit: oldest(run).oid }, ontoName: null, preset: { action: "Squash", ids: every id but the oldest } }`; `run.drop` the same with `{ action: "Drop", ids: every id }`; `run.rebaseInteractive` with no preset.
- `presetLines` sets the action on the lines whose id is listed and leaves the others; it never sets `Squash` on the last (oldest) line. The dialog applies it once, where it sets its lines from the list it read. Preset actions are not "edited": Escape closes without asking, as an untouched dialog does.
- `run.copyIds` copies `idsOf(run).join("\n")`.
- A run dropped on the current branch or the working row offers `run.cherryPick` (the menu's own entry). Dropped on another local branch `B`: id `pair.switch.cherryPickRun`, label `` `Switch to ${B}, then cherry-pick ${n} commits` ``, title `TWO_STEPS`, disabled as `run.cherryPick` except `noHead`; it switches, then picks only if the switch succeeded, with the existing notice when the second write did not run. `DropMenu`'s label reads `n commits and B`.
- The palette, while `ws.run?.()` gives a run: the run's entries (separators dropped) in the place of the selected commit's entries.
- `RunMenu` (`{ bench, run, x, y, onClose }`): `<Menu label={`${n} commits`}>` over `runMenuEntries`, as `CommitMenu` is built; the workspace draws it for `menu.kind === "Run"`.

- [ ] **Step 1: Write the failing tests.**
  - `plan.test.ts`: `presetLines` with `Squash` on `[d, c]` of `d c b a` gives `Squash Squash Pick Pick`; with `Squash` naming the oldest too leaves it `Pick`; with `Drop` on all four gives four `Drop` and `blocker(..)` is `NOTHING_LEFT`; with `undefined` returns the lines.
  - `rebase.test.tsx`: `a squash preset opens with those lines set and the joined message in the oldest's field`; `Escape on an untouched preset closes without asking`; `Rebase sends the plan with the preset's actions`.
  - `runActions.test.ts`: ids and labels in order for a run of 3; each disabled reason in its order (busy, merge, unborn, detached); `Drop` disabled with `newestOfBranch("main")` when the run's newest is `main`'s tip and enabled when it is not; `run.squash` opens the dialog request above (assert the `preset` ids); `run.cherryPick` calls `commands.cherryPickRun(repoId, [newest … oldest], opId)`; `run.copyIds` writes the ids joined by newlines and is enabled while busy.
  - `copy.test.ts`: writes through `navigator.clipboard.writeText`; a rejection gives `false` and one error notice with the sentence.
  - `pairActions.test.ts`: a `Run` source on the current branch gives `["run.cherryPick"]`; on another branch `["pair.switch.cherryPickRun"]` with its label; a failed switch runs no pick.
  - `actions.test.tsx`: with a run in the stub workspace the palette lists `run.*` with their preview keys in place of `commit.*` (extend the test that names every id with its preview key); without a run the list is unchanged.
  - `golden.test.tsx`: `run menu, three commits`, `run menu, a merge in it`, `run menu, the branch's newest commits`, `run menu, busy`. `menus.test.tsx`: no `run.*` entry carries a ghost.
  - `Workspace.test.tsx`: `the run's menu opens for the run and closes`.

- [ ] **Step 2: Run** `npx vitest run src/features/actions src/features/rebase src/features/clipboard` — the new tests fail.

- [ ] **Step 3: Implement** the files above. Run the same command: pass.

- [ ] **Step 4: Run** `npm run check` — exit 0. **Commit:** `feat(graph): a menu for the selected run: cherry-pick, squash, drop, rebase, copy ids`.

---

### Task 6: The smoke list and the design's record

**Files:**
- Create: `docs/smoke/milestone-15-selection.md`
- Modify: `docs/superpowers/specs/2026-12-24-selection-design.md` (a section `Settled during the build`, before `Left to the builder`)

- [ ] **Step 1: Write the smoke list** in the form of `docs/smoke/milestone-14-git-flow.md`: what it checks and how long; `You need:` with the build command, VoiceOver, and one `sh` block that makes `~/sel-smoke` with `main` (8 commits), `topic` forked from the third (4 commits, dated so the rows interleave with `main`'s), one merge of a side branch into `main`, and a `g` wrapper. Sections, every step `N. [ ]` with one action and exactly what to see, UI strings in backticks as the code has them (read them from the code, not from this plan):
  1. Text: drag over the toolbar, tabs, left panel, file list, a dialog's labels, the graph: nothing highlights, the pointer stays an arrow; double click a label: nothing; ⌘A with the focus in the graph: nothing; drag in the commit message field, a search box, a dialog's field: text selects; the diff of a commit: text selects, ⌘A selects the diff only; the terminal; the details panel's id (40 characters), message, author; an undo dialog's commands; an open operation log entry (`$ ` line and output); an error's detail; a refusal under a dialog's field.
  2. A run by Shift+click: down, up to a descendant, across interleaved rows (the other line's rows stay unselected), over the merge.
  3. A run by drag: from an unselected row; the graph scrolls at an edge; Escape mid-drag; release outside the window.
  4. Keys: Shift+Down, Shift+Up, both directions and back to one; Escape; VoiceOver says `N commits selected`.
  5. Kept: fetch or commit elsewhere (`g commit`) with a run selected; change the scope; open another tab and come back (the anchor alone).
  6. The menu: each entry's label for the count; disabled reasons (a merge in the run; the branch's newest commits; a detached HEAD); `Copy N commit ids` pasted in the terminal.
  7. Cherry-pick a run onto another branch: one timeline row `Cherry-pick 3 commits`, ⌘Z takes all back; a conflict in the second commit: banner, resolve, Continue, the rest follows, one undo; a commit already on the branch: the message, `Skip`, the rest follows.
  8. Squash and drop: the dialog opens filled in, the joined message, `Rebase`, one commit, undo; drop of a run below the tip; a run on another branch: the dialog's refusal.
  9. Drag: a selected commit to a branch (today's menu); a run to the current branch and to another (`Switch to …, then cherry-pick N commits`); an unselected row no longer drags.
  10. Gates: `npm run check`; `cargo bench -p memegit-core --bench graph -- --gate`; `scripts/measure-scroll.sh` with a run selected (screen unlocked).
  Every step must be one that can happen in the repository the script makes, in the order given: run the script and check each `g` command and each state the steps name.

- [ ] **Step 2: Record what was settled**: the section `Decisions the spec left open` of this plan, and whatever the build ruled since, as bullets in the design.

- [ ] **Step 3: Commit:** `docs(smoke): selection; docs(design): what was settled while it was built`.

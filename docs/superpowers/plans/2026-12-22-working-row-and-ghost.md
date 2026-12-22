# Working Row, Drag and Ghost Preview Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A row pinned above the commit graph shows the working tree's state and stands for the current branch; before a merge, rebase, cherry-pick, revert or reset is chosen the core says what it would do and the graph marks it; a branch, tag or commit can be dragged onto that row to choose one of those actions.

**Architecture:** One new read in the core (`forecast`) answers, in-process and bounded, what an action would do to the branch. The interface keeps one ghost per repository tab: actions name the forecast to ask for, menus report the item that has the focus, the working row says the answer in a sentence and the graph draws dashed marks from the rows it already has. Drag is pointer events with capture; a drop on the working row only opens a menu built from the existing action definitions.

**Tech Stack:** Rust (gix 0.91, `crates/core`), Tauri 2 commands with specta bindings (`src-tauri`), React 19 + TypeScript + Tailwind 4 + Vitest (`src`).

**Spec:** `docs/superpowers/specs/2026-12-22-working-row-and-ghost-design.md`

## Global Constraints

- macOS only. No new dependency, in Cargo or npm.
- The interface never predicts: every word and mark of a ghost comes from a `Forecast` the core returned. Where the core is not sure it answers `Unknown`.
- A drop never runs an action; it opens a menu.
- With no ghost and no drag, a frame of the graph does what it does today plus one null check. While no button is down, pointer movement over the graph or the branch list runs nothing but an early return. No React render per pointer move.
- The working row is always present and always 24 px tall.
- Every existing gate still passes and its numbers do not move: `cargo bench -p memegit-core -- --gate`, the bundle limit, and (when run) `scripts/measure-scroll.sh`, `scripts/measure-stage.sh`.
- Repository text (branch names, summaries) goes through the existing one-line helper (`oneLine`) and is shown as text.
- `B` is the current branch's name as `headName` gives it (`HEAD` when detached). `X` is a reference's short name, or the first 7 characters of a commit id. Counts are written by `commitCount` (`src/features/graph/limitText.ts`); `1 commit` is singular, every other number takes `commits`.
- Exact words, wherever they appear:
  - Working row: `Working changes`; summary parts in this order, zero parts left out, joined by ` · `: `Merge in progress` | `Rebase in progress` | `Cherry-pick in progress` | `Revert in progress`, `N conflicted`, `N staged`, `N changed`, `N untracked`; nothing to name: `No changes`; before the first status: no summary. Accessible name: `Working changes: ` + the parts joined by `, `, or `Working changes: no changes`.
  - While dragging, not over the row: `Drop X here to choose what to do with B`.
  - Drop menu's name: `X and B`.
  - Ghost sentences:
    - `Merge: B already contains X. Nothing would change.`
    - `Merge: B would move forward N commits to X, with no merge commit.`
    - `Merge: a new merge commit would join X into B, bringing in N commits.`
    - `Rebase: B is already on top of X. Nothing would change.`
    - `Rebase: B would move forward N commits to X.`
    - `Rebase: up to N commits of B would be copied onto X.`
    - `Cherry-pick: a copy of X would be added on top of B.`
    - `Cherry-pick: B already contains X, so there may be nothing to copy.`
    - `Revert: a new commit undoing X would be added on top of B.`
    - `Revert: B does not contain X, so there may be nothing to undo.`
    - `Reset: B is already at X. Nothing would change.`
    - `Reset: B would move to X; N commits would leave it and M would join it.`
    - `Reset: B would move back to X; N commits would leave it.`
    - `Reset: B would move forward M commits to X.`
    - `Merge: no preview for this one.` and the same with `Rebase:`, `Cherry-pick:`, `Revert:`, `Reset:`.
  - Ghost pills: `B` (Moves), `B +N` (Copies).
- Ghost marks: accent colour, line dash `[4, 3]`, line width 1.5, clipped to the lane column; only rows in view are marked.
- Run before reporting: `source "$HOME/.cargo/env"`, then the task's own tests, then `npm run check` (all of it must exit 0). After any change to a type or command that crosses to the interface: `npm run bindings`.
- Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never commit `TIDEWATER_SPEC.md` or anything under `.superpowers/`. Never push.

## Review Focus

1. **A forecast that disagrees with what Git then does** (a setting, an ancestor, a half-finished operation). Each outcome class is checked against the real command in a scratch repository. Pinned in Task 1.
2. **Menu focus changing faster than the core answers, or the menu closing first.** Only the answer to the latest request is ever shown; after the menu closes no ghost appears. Pinned in Task 3.
3. **The click after a drag.** It selects no row, presses no working row, jumps to no branch; and the first real click after a drop (on a drop-menu item) is not eaten. Pinned in Task 4.
4. **Presses that must not become drags:** the scrollbar's 16 px, a row that is not loaded, a secondary button, a modifier key, less than 4 px of movement (still a click that selects). Pinned in Task 4.
5. **The repository changing under a ghost or a drag:** references change while a ghost is shown (asked again); the graph is replaced during a drag (the source is held by name and id, the drop still names the same thing). Pinned in Tasks 3 and 4.

---

### Task 1: Core and command: the forecast

**Files:**
- Create: `crates/core/src/read/forecast.rs`, `crates/core/tests/forecast.rs`, `crates/core/benches/forecast.rs`
- Modify: `crates/core/src/read/mod.rs`, `crates/core/src/read/refs.rs` (the walk), `crates/core/Cargo.toml` (`[[bench]] name = "forecast"`, `harness = false`), `src-tauri/src/commands/read.rs`, `src-tauri/src/lib.rs`, `src/ipc/bindings.ts` (generated: `npm run bindings`), `src/test/bindings.ts` only if `tsc` or a test needs a stand-in for the new command
- Test: `crates/core/tests/forecast.rs`, the test module of `src-tauri/src/commands/read.rs`

**Interfaces:**
- Consumes: nothing from other tasks.
- Produces (in `memegit_core::read::forecast`):

```rust
/// The action a forecast is asked about.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, PartialEq, Eq, Debug)]
pub enum ForecastKind { Merge, Rebase, CherryPick, Revert, Reset }

/// What the action would do to the current branch. Ids are full 40-character ids.
#[derive(Serialize, Deserialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum Forecast {
    /// It would change nothing.
    Nothing,
    /// The branch would point at existing commit `to`: `leaves` commits stop being part of it, `joins` become part of it.
    Moves { to: String, leaves: u32, joins: u32 },
    /// One new commit on top of HEAD with these parents (HEAD's commit first), bringing in `joins` commits.
    Adds { parents: Vec<String>, joins: u32 },
    /// Up to `commits` commits of the branch would be copied on top of `onto`.
    Copies { onto: String, commits: u32 },
    /// Git would most likely find nothing to do and stop.
    Moot,
    /// Not worked out.
    Unknown,
}

/// Commits the forecast's walk reads before it gives up.
pub const WALK_LIMIT: usize = 10_000;

/// `rev` is a full reference name or a full commit id; a tag is followed to its commit.
pub fn forecast(repo: &Repo, kind: ForecastKind, rev: &str) -> Result<Forecast>;
```

  and the Tauri command `forecast(state, id: RepoId, kind: ForecastKind, rev: String) -> Result<Forecast, CoreError>`, run through `blocking` as `refs_list` is; in the interface `commands.forecast(id, kind, rev)` and the generated types `Forecast`, `ForecastKind`.

**The rules** are the spec's section "The core says what would happen", in that order; copy them from there. `head` is HEAD's commit, `target` the commit `rev` names, `ahead`/`behind` the walk's counts of commits only `head` / only `target` has.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/forecast.rs`, on scratch repositories (`common::TestRepo`). Each line is one test; names may differ, assertions may not:

| Set-up | Asked | Expected |
|---|---|---|
| `main` at A; `f` two commits ahead of A | Merge `refs/heads/f` | `Moves { to: f, leaves: 0, joins: 2 }` |
| same, `merge.ff=false`; again with `merge.ff=no` | Merge `refs/heads/f` | `Adds { parents: [A, f], joins: 2 }` |
| `f` is an ancestor of `main` | Merge `refs/heads/f` | `Nothing` |
| `main` 1 ahead, `f` 3 ahead of the fork | Merge `refs/heads/f` | `Adds { parents: [main, f], joins: 3 }` |
| same, `merge.ff=only` | Merge | `Unknown` |
| fast-forward case, `branch.main.mergeoptions=--no-ff` | Merge | `Unknown` |
| fast-forward case, `merge.verifySignatures=true` | Merge | `Unknown` |
| annotated tag `v1` on `f`'s commit | Merge `refs/tags/v1` | `Moves { to: f's commit, .. }` |
| `f` equals `main` | Rebase `refs/heads/f` | `Nothing` |
| `main` is an ancestor of `f`, 2 behind | Rebase `refs/heads/f` | `Moves { to: f, leaves: 0, joins: 2 }` |
| `f` is an ancestor of `main`, no merge between | Rebase `refs/heads/f` | `Nothing` |
| `main` 2 ahead, `f` 1 ahead of the fork | Rebase `refs/heads/f` | `Copies { onto: f, commits: 2 }` |
| `f` is an ancestor of `main`, a merge commit between | Rebase `refs/heads/f` | `Copies { onto: f, commits: (all commits main has and f has not) }` |
| same, `rebase.rebaseMerges=true` | Rebase | `Unknown` |
| commit C on another branch | CherryPick C | `Adds { parents: [main], joins: 1 }` |
| commit C below `main` | CherryPick C | `Moot` |
| commit C below `main` | Revert C | `Adds { parents: [main], joins: 1 }` |
| commit C on another branch | Revert C | `Moot` |
| `main`'s own commit | Reset | `Nothing` |
| `main` 2 ahead, C 1 ahead of the fork | Reset C | `Moves { to: C, leaves: 2, joins: 1 }` |
| a repository with no commit on the current branch, another branch existing | every kind | `Unknown` |
| a merge stopped on a conflict | every kind | `Unknown` |
| a `--depth 1` clone (`file://` URL), a second branch fetched at depth 1 | Merge of it | `Unknown` |
| HEAD detached at a commit | Merge of a descendant | `Moves` |
| `rev` names a tree or does not exist | any | `Err` |

  Plus two kinds of test the table does not show:
  - **The limit.** A target farther away than the walk's limit answers `Unknown` for Merge and for CherryPick, and one within it answers; by a unit test with a small limit inside `forecast.rs` or by a generated history, the builder's choice.
  - **Truth.** For each of: Merge/Moves, Merge/Adds (with `merge.ff=false`), Merge/Nothing, Rebase/Nothing (linear ancestor), Rebase/Copies (diverged), Rebase/Moves, CherryPick/Moot, Revert/Moot: ask the forecast, then run the app's own command in the scratch repository (`git merge --no-edit --end-of-options <rev>`, `git rebase --end-of-options <onto>`, `git cherry-pick --end-of-options <oid>`, `git revert --no-edit --end-of-options <oid>`) and assert what Git did is in that class: HEAD's commit unchanged; or HEAD's commit equal to `to`; or one new commit whose parents are `parents`; or the branch's new commits sit on `onto` and number at most `commits`; or, for Moot, HEAD's commit unchanged.

- [ ] **Step 2: Run them and see them fail**

Run: `cargo test -p memegit-core --test forecast`
Expected: does not compile (`forecast` is not defined).

- [ ] **Step 3: Generalise the walk in `read/refs.rs`**

Today's `ahead_behind(graph, local, upstream) -> Result<(u32, u32)>` becomes usable for any two commits and reports, beside the two counts: whether any commit counted as ahead is a merge (a count later taken back by `mark` takes its merge back too), and whether it gave up. It gives up when it has taken `limit` commits from the queue, and when a commit it must read is not in the repository (today's `mark` returns quietly there, which stays right for the branch list). The branch list keeps calling it without a limit and without the shallow rule, with the results it has today; one function with options or two functions sharing the loop is the builder's choice.

- [ ] **Step 4: Write `forecast` in `read/forecast.rs`**, export it from `read/mod.rs`. Configuration through gix's `config_snapshot`, as `Repo::user_email` reads it; `merge.ff` and `rebase.rebaseMerges` by Git's boolean rules (`merge.ff` also `only`; `rebaseMerges` set to anything but a false value counts as set). A stopped operation through `read::status::in_progress`.

- [ ] **Step 5: Run the tests**

Run: `cargo test -p memegit-core --test forecast` and `cargo test -p memegit-core --test read_refs`
Expected: all pass; the branch list's counts are unchanged.

- [ ] **Step 6: The command.** Add `forecast` to `src-tauri/src/commands/read.rs`, register it in `src-tauri/src/lib.rs`, add one test in the module's tests that the command answers `Moves` for a fast-forward in a scratch repository, then run `npm run bindings`.

- [ ] **Step 7: The bench** `crates/core/benches/forecast.rs`, in the style of `benches/graph.rs` (fixture `target/fixtures/history`, file cache warmed, medians, `--gate`). Three gates, printed as the other benches print theirs:
  - `forecast near` — Merge of the commit 50 first-parent steps below HEAD: median < 5 ms;
  - `forecast far merge` — Merge of the history's root commit, answer asserted `Unknown`: median < 50 ms;
  - `forecast far cherry-pick` — CherryPick of the root commit, answer asserted `Unknown`: median < 50 ms.

  If the far gates cannot be met at 10,000, lower `WALK_LIMIT` until they are, and say so in the report with the measured numbers; do not raise a gate.

- [ ] **Step 8: Verify and commit**

Run: `cargo bench -p memegit-core --bench forecast -- --gate`, then `npm run check`
Expected: three gates PASS; check exits 0.

```bash
git add crates/core src-tauri src/ipc/bindings.ts src/test
git commit -m "feat(core): forecast what a merge, rebase, cherry-pick, revert or reset would do"
```

---

### Task 2: Interface: the working row

**Files:**
- Create: `src/features/working/WorkingRow.tsx`, `src/features/working/workingText.ts`, `src/features/working/working.test.tsx`
- Modify: `src/features/layout/Workspace.tsx`, `src/features/graph/GraphCanvas.tsx`
- Test: `src/features/working/working.test.tsx`, `src/features/graph/GraphCanvas.test.tsx`, `src/app.whole.test.tsx` (one appended test)

**Interfaces:**
- Consumes: `useStatus(repoId)` (`src/features/changes/statusStore.ts`), `GraphHandle.focus()`.
- Produces:

```ts
// workingText.ts
/** The summary's parts, in the spec's order; [] when there is nothing to name; null before the first status. */
export function workingParts(status: Status | null): string[] | null;
/** Parts joined by " · "; "No changes" for []; "" for null. */
export function workingSummary(status: Status | null): string;
/** "Working changes: a, b" | "Working changes: no changes" | "Working changes" (before the first status). */
export function workingName(status: Status | null): string;

// WorkingRow.tsx
type Props = {
  repoId: RepoId;
  /** No commit is selected. */
  selected: boolean;
  onChoose: () => void;
  /** Down was pressed on the row. */
  onDown: () => void;
  ref?: Ref<HTMLButtonElement>;
};
export function WorkingRow(props: Props): JSX.Element;

// GraphCanvas.tsx: one new optional prop
/** Up was pressed with the first row selected or with no commit selected. Without it, Up behaves as before. */
onLeaveTop?: () => void;
```

- [ ] **Step 1: Write the failing tests**

`working.test.tsx`:
  - `workingParts`: null status → `null`; clean → `[]`; `{staged: 3, unstaged: 5 tracked + 2 untracked}` → `["3 staged", "5 changed", "2 untracked"]`; `{conflicted: 2, in_progress: "Rebase"}` → `["Rebase in progress", "2 conflicted"]`; `in_progress: "CherryPick"` → first part `Cherry-pick in progress`; `1 staged` stays `1 staged`.
  - `workingSummary`: `"3 staged · 5 changed · 2 untracked"`, `"No changes"`, `""`.
  - `workingName`: `"Working changes: 3 staged, 5 changed, 2 untracked"`, `"Working changes: no changes"`, `"Working changes"`.
  - The row is a `button` named by `workingName`; `aria-pressed` is `"true"` exactly when `selected`; a click calls `onChoose`; ArrowDown calls `onDown` and nothing else does; before any status the row renders with the same height class as after (assert the class or style that fixes 24 px is present in both).
  - A status change delivered through the store updates the row's text.

`GraphCanvas.test.tsx` (appended):
  - with row 0 selected, ArrowUp calls `onLeaveTop` once and `onSelect` is not called;
  - with no commit selected, ArrowUp calls `onLeaveTop`; ArrowDown still selects the first row in view;
  - without the `onLeaveTop` prop, ArrowUp with no commit selected selects the first row in view, as today.

`app.whole.test.tsx` (appended): with a commit selected, choosing the button named `Working changes: …` shows the pane named `Working changes`.

- [ ] **Step 2: Run them and see them fail**

Run: `npx vitest run src/features/working src/features/graph/GraphCanvas.test.tsx`
Expected: FAIL (module not found; `onLeaveTop` never called).

- [ ] **Step 3: Build `workingText.ts` and `WorkingRow.tsx`.** The row: 24 px tall (`ROW_HEIGHT`), full width of the history pane, the graph's font size, a hollow ring 7 px across whose centre is 13 px from the left edge (the x of lane 0's dots: `PAD + LANE_WIDTH / 2` from `draw.ts`), then `Working changes`, then the summary in the muted colour, one line, cut with an ellipsis. Selected: the selection tint (`--mg-selection`). Keyboard focus ring as the scope chips draw theirs. It reads the status itself (`useStatus`), so a status change renders this component only.

- [ ] **Step 4: Place it and wire the keys.** In `Workspace.tsx`, between `SearchBox` and `GraphCanvas`: `selected={selectedOid === null}`, `onChoose` = the existing deselect (`setSelectedOid(null)`), `onDown={() => graph.current?.focus()}`; `GraphCanvas` gets `onLeaveTop` = deselect, then focus the row. In `GraphCanvas.tsx`'s `key()`: ArrowUp with `onLeaveTop` given and (`selectedOid === null` or `selectedIndex === 0`) calls it and returns true.

- [ ] **Step 5: Run the tests, then everything**

Run: `npx vitest run src/features/working src/features/graph src/app.whole.test.tsx`, then `npm run check`
Expected: PASS; check exits 0.

- [ ] **Step 6: Commit**

```bash
git add src/features/working src/features/layout/Workspace.tsx src/features/graph src/app.whole.test.tsx
git commit -m "feat(graph): a working-changes row pinned above the graph"
```

---

### Task 3: Interface: the ghost

**Files:**
- Create: `src/features/ghost/ghostStore.ts`, `src/features/ghost/ghostText.ts`, `src/features/ghost/ghost.test.tsx`
- Modify: `src/features/actions/types.ts`, `src/features/actions/refActions.ts`, `src/features/actions/commitActions.ts`, `src/features/menu/Menu.tsx`, `src/features/refs/RefMenu.tsx`, `src/features/graph/CommitMenu.tsx`, `src/features/graph/draw.ts`, `src/features/graph/GraphCanvas.tsx`, `src/features/working/WorkingRow.tsx`
- Test: `src/features/ghost/ghost.test.tsx`, `src/features/refs/menus.test.tsx`, `src/features/graph/GraphCanvas.test.tsx`, `src/features/working/working.test.tsx`, `src/features/actions/golden.test.tsx` (updated where the new field shows)

**Interfaces:**
- Consumes: `commands.forecast(id, kind, rev)`, types `Forecast`, `ForecastKind` (Task 1; read their generated shape in `src/ipc/bindings.ts`); `WorkingRow` (Task 2); `onRepoChanged` (`src/ipc/events.ts`).
- Produces:

```ts
// actions/types.ts
/** The forecast an action asks for while it is about to be chosen. */
export type GhostAsk = { kind: ForecastKind; rev: string; /** X */ name: string; /** B */ branch: string };
// Action gains:   ghost?: GhostAsk;

// ghost/ghostStore.ts
export type Ghost = { ask: GhostAsk; forecast: Forecast };
/** Asks the core and shows its answer; null clears at once. A newer call wins; a late answer is dropped. */
export function showGhost(repoId: RepoId, ask: GhostAsk | null): void;
export function currentGhost(repoId: RepoId): Ghost | null;
export function subscribeGhost(repoId: RepoId, listener: (ghost: Ghost | null) => void): () => void;
export function useGhost(repoId: RepoId): Ghost | null;

// ghost/ghostText.ts
export function ghostSentence(ghost: Ghost): string;
export type GhostMarks = { label: { oid: string; text: string } | null; parents: string[] };
/** What the graph draws; null when the outcome has no marks. */
export function ghostMarks(ghost: Ghost): GhostMarks | null;

// graph/draw.ts: DrawInput gains   ghost: GhostMarks | null;
// menu/Menu.tsx: Props gain        onItemFocus?: (index: number) => void;   // index into `items`
```

- [ ] **Step 1: Write the failing tests**

`ghost.test.tsx`:
  - `ghostSentence`: one assertion per sentence of the Global Constraints (15 lines plus the four other `no preview` prefixes), with `B = "main"`, `X = "feature"`, including: `joins: 1` → `1 commit`; `joins: 1200` → `1,200 commits`; Reset with `leaves 2, joins 1`, with `leaves 2, joins 0`, with `leaves 0, joins 3`; a branch name holding a line break is shown on one line.
  - `ghostMarks`: Moves → `{ label: { oid: to, text: "main" }, parents: [] }`; Copies with 3 → label text `main +3`; Adds → `{ label: null, parents }`; Nothing, Moot, Unknown → `null`.
  - Store: `showGhost(ask)` calls `commands.forecast` once and listeners get `{ ask, forecast }` when it answers; a second `showGhost` before the first answers: the first answer, arriving later, is never delivered; `showGhost(null)` delivers `null` at once and a later answer to the cleared request delivers nothing; while a new request is unanswered the previous ghost stays current; a rejected call delivers `null`; a `RepoChanged` whose scopes include the references scope while a ghost is shown calls `commands.forecast` again with the same arguments, and one without it does not.

`menus.test.tsx` (appended):
  - the reference menu's `ref.merge` entry carries `ghost = { kind: "Merge", rev: "refs/heads/<name>", name: "<name>", branch: "<current>" }`, `ref.rebase` the same with `Rebase`; the commit menu's five entries carry `CherryPick`, `Revert`, `Reset`, `Reset`, `Reset` with `rev` the full commit id and `name` its first 7 characters; no other entry has a ghost;
  - in an open commit menu, moving the focus with ArrowDown from `Cherry-pick …` to `Revert …` calls `commands.forecast` with `Revert`; focus on `New branch here…` clears the ghost; closing the menu clears the ghost; an answer that arrives after the menu closed shows no ghost;
  - moving the pointer onto an enabled item gives it the focus; a disabled item is not focused by the pointer.

`GraphCanvas.test.tsx` (appended, with the mocked 2D context):
  - a ghost label for a row in view: `setLineDash` is called with `[4, 3]` and the label text is drawn (`fillText`) before that row's own first label;
  - ghost parents in view: a path starting at x 13, y 0 and an `arc` around each parent's dot are drawn dashed;
  - ghost marks naming only commits out of view: `setLineDash` is not called with a dash;
  - no ghost: `setLineDash` is never called with a non-empty array, and the frame's `fillText` and `stroke` call counts equal those of the same frame drawn with marks that name only commits out of view.

`working.test.tsx` (appended): with a ghost in the store the row shows its sentence in place of the summary, a polite live region holds the same sentence, and with an Adds ghost the row carries `data-ghost="adds"`; with the ghost cleared the summary is back.

- [ ] **Step 2: Run them and see them fail**

Run: `npx vitest run src/features/ghost src/features/refs/menus.test.tsx src/features/graph/GraphCanvas.test.tsx src/features/working`
Expected: FAIL.

- [ ] **Step 3: `ghostText.ts` and `ghostStore.ts`.** The store is a module-level map by repository, like the status store; it subscribes to `onRepoChanged` only while a ghost is requested.

- [ ] **Step 4: Actions and menus.** Fill `ghost` in `refActions.ts` (`ref.merge`, `ref.rebase`) and `commitActions.ts` (`commit.cherryPick`, `commit.revert`, `commit.reset.soft|mixed|hard`); `branch` is the `current` those builders already compute. In `Menu.tsx`: a pointer entering an item that is not disabled focuses it; an item receiving focus calls `onItemFocus(index)`; update the file's header comment. `RefMenu` and `CommitMenu` pass `onItemFocus` → `showGhost(repoId, entry.ghost ?? null)` only when the entry is not disabled, and clear the ghost when they unmount.

- [ ] **Step 5: The graph's marks.** `GraphCanvas` follows the ghost store for its repository (no render of `Workspace`), keeps `ghostMarks(...)`, schedules a frame when it changes, and passes it to `drawGraph`. In `drawGraph`, only when `ghost` is not null: before a row's own labels draw the dashed pill (stroke only, accent text, same height and radius as a branch pill) when `row.oid === ghost.label.oid`; for each row whose oid is in `ghost.parents`, a dashed ring of radius `DOT_RADIUS + 3` around its dot and a dashed curve with vertical tangents from `(laneX(0), 0)` to the dot; lines and rings inside the lane column's clip. Restore the dash to `[]` afterwards.

- [ ] **Step 6: The working row** shows `ghostSentence` in the accent colour in place of the summary while a ghost is current, repeats it in a polite live region (visually hidden), and sets `data-ghost` to the outcome's name in lower case; with `adds` the ring is drawn dashed in the accent colour.

- [ ] **Step 7: Run the tests, then everything**

Run: the Step 2 command, then `npx vitest run src/features/actions`, then `npm run check`
Expected: PASS (golden expectations updated only for the added `ghost` field); check exits 0.

- [ ] **Step 8: Commit**

```bash
git add src/features
git commit -m "feat(graph): a ghost of what a history action would do, from the core's forecast"
```

---

### Task 4: Interface: drag onto the working row, and the documents

**Files:**
- Create: `src/features/drag/drag.ts`, `src/features/drag/DragChip.tsx`, `src/features/drag/DropMenu.tsx`, `src/features/drag/drag.test.tsx`, `src/features/actions/pairActions.ts`, `docs/smoke/milestone-10.md`
- Modify: `src/features/graph/draw.ts`, `src/features/graph/GraphCanvas.tsx`, `src/features/refs/RefsPanel.tsx`, `src/features/working/WorkingRow.tsx`, `src/features/layout/Workspace.tsx`, `README.md`
- Test: `src/features/drag/drag.test.tsx`, `src/features/graph/GraphCanvas.test.tsx`, `src/features/refs/RefsPanel.test.tsx`, `src/features/working/working.test.tsx`

**Interfaces:**
- Consumes: `refMenuEntries`, `commitMenuEntries` (existing); `Action.ghost`, `showGhost`, `Menu`'s `onItemFocus` (Task 3); `WorkingRow` (Tasks 2, 3).
- Produces:

```ts
// drag/drag.ts
export type DragSource = { kind: "Ref"; target: RefTarget } | { kind: "Commit"; commit: CommitTarget };
/** X for a source: the reference's short name, or the commit id's first 7 characters. */
export function dragName(source: DragSource): string;

// actions/pairActions.ts
/** The actions for `source` and the current branch, in the drop menu's order; disabled ones included. */
export function pairEntries(bench: Workbench, source: DragSource, busy: string | null): Action[];

// graph/draw.ts
/** The label of `row` drawn under canvas x, or null. Shares the label layout with the draw loop. */
export function labelAt(row: GraphRow, x: number, graphWidth: number, width: number, text: TextFitter): RefLabel | null;
```

  The rest of `drag.ts` (the press watcher, the drag state the working row and the chip read, how a drop reaches `Workspace`) is the builder's to shape, within the behaviour below.

**Behaviour** is the spec's section "Drag", all of it. The points a builder would otherwise guess:
- A press is watched from `pointerdown` (primary button, no ctrl/meta/shift/alt key) and becomes a drag at 4 px of movement; then the pointer is captured by the graph's scroller or by the branch list's `<nav>` (never by a line of the list), `user-select` is off on the body for the drag's length, and the chip appears.
- In the graph nothing starts from the rightmost 16 px of the scroller, from a row whose data is not loaded, or below the last row. A press on the pill of a local branch that is not the current one, of a remote branch or of a tag drags that reference (`RefTarget` with the row's commit id); anywhere else on the row drags the commit. Which local branch is current comes from `bench.refs()`.
- In the branch list: local branches that are not the current one, remote branches and tags that have a commit.
- "Over the working row" is the pointer's position inside the row's `getBoundingClientRect()`, tested on each move.
- Over the row: `showGhost` with the `ghost` of the first of `pairEntries(...)` that is not disabled (or `null`). Leaving the row: `showGhost(null)`.
- Drop on the row: if `pairEntries` is not empty, the drop menu opens at the pointer (`Menu` named `X and B`, items from `pairEntries`, `onItemFocus` as the other menus). Otherwise nothing.
- Pointer up elsewhere, `pointercancel`, Escape, or the window's `blur`: the drag ends, the ghost is cleared, nothing else happens.
- After any drag a capture-phase `click` listener on `window` stops the next click; it is removed by that click, by the next `pointerdown` or `keydown`, or after 300 ms, whichever is first.
- The chip is positioned by writing its `style.transform` in the move handler; React state changes only when the drag starts, enters or leaves the row, and ends.

- [ ] **Step 1: Write the failing tests** (jsdom; stub `setPointerCapture`/`releasePointerCapture` on `Element.prototype`; fake timers for the 300 ms)

`drag.test.tsx`:
  - `dragName`: a branch → its name; a commit → 7 characters.
  - `pairEntries`: a reference → ids `["ref.merge", "ref.rebase"]`; a commit → `["commit.cherryPick", "commit.revert", "commit.reset.soft", "commit.reset.mixed", "commit.reset.hard"]`; a reference while the current branch has no commit → `[]`; with `busy` every entry is disabled with the busy text; labels equal the reference and commit menus' labels for the same subject.
  - A drag from a branch-list line ending on the working row opens a menu named `feature and main` whose items are `Merge feature into main` and `Rebase main onto feature`, with the first focused; `commands.merge` is not called.
  - While that drag is over the row `commands.forecast` is called with `Merge`; moving off the row clears the ghost; over the row the row shows no `Drop … here` text but the ghost's sentence; off the row it shows `Drop feature here to choose what to do with main`.
  - A drag that ends off the row opens nothing and clears the ghost; Escape during a drag ends it and a later pointer-up on the row opens nothing; window `blur` likewise.
  - After a drag, a `click` dispatched on the working row, on a branch-list line and on the graph's scroller reaches none of their handlers (`onChoose`, `onJump`, `onSelect` not called).
  - After a drop, a `pointerdown` then `click` on the menu's first item runs it (the swallow is gone); with no click at all, 300 ms later a click on the working row calls `onChoose`.
  - A press with the secondary button, with `metaKey`, or moved 3 px starts no drag; the 3 px press followed by `click` still calls the line's `onJump`.
  - The source survives a references read that reorders the list during the drag: the menu still names `feature`.

`GraphCanvas.test.tsx` (appended):
  - `labelAt`: for a row with labels `[Local main, Remote origin/main]` at the x of the second pill → that label; left of the first pill and right of the last → `null`; the pills' x positions equal those `drawGraph` drew (compare with the `roundRect` calls of a drawn frame).
  - a press on row 3 moved 10 px starts a drag of that row's commit (by oid); a press on the pill of `feature` drags `{ kind: "Ref", target: { kind: "Local", name: "feature", … } }`; a press on the current branch's pill or on the `Head` pill drags the commit;
  - a press at `clientX` within 16 px of the scroller's right edge, on a row not loaded, or below the last row starts nothing;
  - a press moved 3 px then `click` selects the row as today; a drag does not call `onSelect`;
  - a graph replaced (new generation) during a drag: the drop still names the commit pressed.

`RefsPanel.test.tsx` (appended): the current branch's line, a stash line and a tag without a commit start no drag.

`working.test.tsx` (appended): while a drag is over the row it carries `data-drop="over"`; while a drag is live elsewhere, `data-drop="ready"`; with `pairEntries` empty for the source it has neither and its text does not change.

- [ ] **Step 2: Run them and see them fail**

Run: `npx vitest run src/features/drag src/features/graph/GraphCanvas.test.tsx src/features/refs/RefsPanel.test.tsx src/features/working`
Expected: FAIL.

- [ ] **Step 3: `labelAt` and `pairEntries`.** Move the label layout of `drawGraph`'s text loop into one function that yields each label's box, used by the draw loop and by `labelAt`; the drawn frame must not change (the existing draw tests stay green untouched).

- [ ] **Step 4: The drag itself** (`drag.ts`, `DragChip.tsx`), the press watchers in `GraphCanvas.tsx` and `RefsPanel.tsx`, the drop state in `WorkingRow.tsx` (outline in the accent colour while over; the `Drop X here…` text while a drag is live elsewhere), `DropMenu.tsx`, and the wiring in `Workspace.tsx`.

- [ ] **Step 5: Run the tests, then everything**

Run: the Step 2 command, then `npm run check`
Expected: PASS; check exits 0; the bundle stays under its limit.

- [ ] **Step 6: The documents.**
  - `README.md`: one paragraph beside the scope chips' one: the working row, the ghost, dragging onto the row, and that a drop only opens a menu.
  - `docs/smoke/milestone-10.md`, in the form of `milestone-9.md`, with steps a person runs in the real window: the row's text for a clean tree, staged/changed/untracked files and a stopped merge; row click and "← Working changes" both return; Up from the first row and Down from the working row; the row does not scroll away; a ghost for each outcome (fast-forward merge, merge commit, already contained, rebase copies, cherry-pick of a commit from another branch and of one below HEAD, reset with commits leaving) with its sentence and marks, from a right-click menu by pointer and by keyboard (Shift+F10); marks disappear when the menu closes; VoiceOver reads the sentence after the item; dragging a branch from the list and a commit, a branch pill and a tag pill from the graph; the chip follows; dropping on the row opens the menu and nothing has run; dropping elsewhere and Escape do nothing; **dragging the graph's scrollbar scrolls and shows no chip**; a plain click still selects; the wheel scrolls during a drag; no text gets selected; a drag while a fetch replaces the graph; dark theme; the smallest window; then the four launch gates (`scripts/measure-*.sh`).

- [ ] **Step 7: Commit**

```bash
git add src/features README.md docs/smoke/milestone-10.md
git commit -m "feat(graph): drag a branch, tag or commit onto the working row to choose an action"
```

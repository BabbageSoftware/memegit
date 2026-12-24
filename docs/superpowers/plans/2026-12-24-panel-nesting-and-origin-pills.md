# Panel Nesting, the Working Row and Origin Pills Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The left panel nests remote branches under their remote and groups branches into folders, a worktree's name is always readable, the working row leaves the graph while there is nothing to say, and the graph shows where the remote branch is.

**Architecture:** Interface only. The panel's lines become one list of visible lines built once per change of the references, the filter or a fold by a pure function (`refs/tree.ts`), which drawing, the section heights, the drop hit test and the keyboard all read. Whether the working row is shown is one pure rule (`working/shown.ts`) fed by the status, the drag, the selection and an open menu. Which remote labels fold into a local pill and which icon each remote label carries are worked out once per references read (`graph/remoteMarks.ts`) into lookups the canvas reads.

**Tech Stack:** React 19, TypeScript, Tailwind 4 tokens, a canvas-drawn graph, Vitest. No Rust, no new dependency, no change to `src/ipc/bindings.ts`.

**Spec:** `docs/superpowers/specs/2026-12-24-panel-nesting-and-origin-pills-design.md`. Read it first; it is the authority. Its "Exact words" are used verbatim.

**Three streams, built side by side** in three worktrees from the same commit of `main`: **A** = Tasks 1 and 2 (`src/features/refs/`), **B** = Task 3 (`src/features/working/`, `layout/Workspace.tsx`, `graph/GraphHeader.tsx`, `graph/CommitMenu.tsx`), **C** = Task 4 (`src/features/graph/` pills, `refs/branchRemotes.ts`). A stream changes no file of another stream's list; if it must, it stops and says so.

## Global Constraints

- Interface only. `src/ipc/bindings.ts` is not touched; no Rust file changes; no new dependency.
- The panel's lines are worked out once per change of the references, the filter or a fold, never per line drawn; only the lines in view are in the document.
- The graph allocates nothing per frame and compares a few numbers per pointer move; nothing new runs at launch before the first paint.
- No row appears or disappears under an open menu or because of a hover or a focused menu entry.
- A line's click target, drop target and keyboard position are where it is drawn: the panel's drop hit test and the graph's pill hit test use the same layout the drawing uses.
- Reference names, paths and addresses are shown only as plain text on one line (`oneLine`, `visibleText` from `src/features/oplog/text`), never as HTML.
- Colours from existing tokens only. Icons are drawn for this app, in the style of `src/features/icons/icons.tsx` (the three server marks in `src/features/icons/hostPaths.ts` stay as they are).
- Every new control has a name for a screen reader, is reachable by keyboard, and keeps 4.5:1 text contrast on the current line's tint. The cursor is the default one except in an input field.
- Exact words (spec, "Exact words"): `Amend last commit…`; the screen-reader endings `, main worktree`, `, shown in this window`, `, holds the current branch`; a folder's name `NAME, folder, N branches`; unchanged: `active`, `no branches yet`, `locked`, `missing`, `The main worktree cannot be removed.`, `On NAME (HOST)`, `Working changes`; removed: the chips `main worktree` and `here`.
- Never launch the app, never contact the network, never read `TIDEWATER_SPEC.md`, never commit it or `.superpowers/`.
- Checks before a task is reported done: `npx tsc --noEmit`; `npx vitest run` (all pass); `npm run build` and `scripts/check-bundle.sh` (report the initial bundle size before and after). A stream's worktree has no `target`: no cargo command is run in it; the controller runs `npm run check` and the bench after merging.
- Each stream writes its smoke steps in a new file: `docs/smoke/milestone-16-<stream>.md` (`panel`, `working-row`, `origin-pills`), one section per part of the spec it built.

## Review Focus

1. A repository with thousands of branches (2,000 locals, 5,000 remote branches in deep folders) → building the tree is one pass, scrolling stays virtualized, folding a folder does not rebuild lines that did not change shape. Test in Task 1 (a count of the lines in the document and a bound on the builder's work).
2. A branch and a folder with the same name (`release` and `release/1.0`, which Git allows only across remotes or as local `release` beside remote `origin/release/1.0`), and names that differ only in letter case (`Feature/a`, `feature/b`) → each is its own line or folder; nothing is merged or lost. Test in Task 1.
3. A drag over the panel while a folder is folded, then unfolded mid-drag by the keyboard → the drop lands on the branch whose line is under the pointer, never on a hidden one. Test in Task 1.
4. The status flips clean ↔ dirty many times a second (a build writing files) while a menu is open and after it closes → the row's state is held under the menu, lands once when it closes, and the selection moves to HEAD's commit at most once per clean arrival. Test in Task 3.
5. Two remotes on the same server with the same branch at different commits (`origin/main` behind, `fork/main` equal to local `main`) → the local pill carries one icon (the fork's kind), `fork/main` is folded on that row, `origin/main` keeps its own pill with its icon on its own row; hit test, hidden count, hover card and spoken text agree. Test in Task 4.

---

### Task 1 (stream A): One list of lines: remote nesting and folders

**Files:**
- Create: `src/features/refs/tree.ts`, `src/features/refs/tree.test.ts`, `src/features/refs/folds.ts`
- Modify: `src/features/refs/RefsPanel.tsx` (its header comment too), its tests (`src/features/refs/*.test.tsx`)

**Interfaces:**
- Produces (in `tree.ts`):

```ts
export type FoldKey = string;                      // `${"Local" | "Remote"}\n${remote ?? ""}\n${prefix}`; a remote's own line: `Remote\n${remote}\n`
export type TreeLine =
  | { kind: "branch"; depth: number; short: string; full: string; index: number }   // index into the section's branch list
  | { kind: "folder"; depth: number; name: string; prefix: string; key: FoldKey; count: number; open: boolean; holdsCurrent: boolean }
  | { kind: "remote"; name: string; key: FoldKey; count: number; open: boolean };
/** Folders by the spec's rules 1–3 and 12–13 over `names` (already in display order); a folded folder's lines are left out. */
export function foldersOf(names: readonly string[], section: "Local" | "Remote", remote: string | null, folded: ReadonlySet<FoldKey>, current: string | null): TreeLine[];
```

- Produces (in `folds.ts`): a per-repository store of folded `FoldKey`s that outlives the panel's mount and lives as long as the section folds do today (find where `closed` is kept and whether it survives a restart; folders do the same); `useFolds(repoId)`, `toggleFold(repoId, key)`, `forgetFolds(repoId, keep: ReadonlySet<FoldKey>)`.
- `RefsPanel.tsx`: `lines()` and `remoteLines()` are built from `TreeLine`s; `layout`, the drop surface's `hit`, the current branch's line and the drag mark all read that same list (a folder's line is one line; a branch inside a folded folder is none). Priority branches, HEAD's own line and stray remote branches stay flat as the spec says. While the filter has text the lists are flat with full names (a remote's branches still without the remote's name).

- [ ] **Step 1: Write the failing tests** in `tree.test.ts`:
  - `a_folder_needs_two_branches`: `["features/login","features/search","hotfix-1","sdd/mem-probe"]` → a folder `features` (count 2) with `login`, `search` at depth 1; `hotfix-1` and `sdd/mem-probe` flat with full names.
  - `deeper_levels_and_joined_levels`: `["release/2026/q1","release/2026/q2"]` → `release` ▸ `2026` ▸ `q1`,`q2`; `["release/2026/q1","release/hotfix"]` → `release` ▸ `2026/q1`, `hotfix`.
  - `a_folder_stands_where_its_name_sorts`.
  - `a_folded_folder_hides_its_lines_and_keeps_its_count`; `holdsCurrent` is true only on the outermost folded folder that holds the current branch; open folders above it are not marked.
  - `an_empty_part_is_a_plain_line`: `a//b`, `a/` flat with full names.
  - `same_name_and_letter_case` (Review Focus 2).
  - `one_pass_for_many_names` (Review Focus 1): 7,000 names build in one walk (assert on a counter the function accepts for tests, or on time with a generous bound; say which).
- [ ] **Step 2: Run** `npx vitest run src/features/refs/tree.test.ts` — fails.
- [ ] **Step 3: Implement** `tree.ts` and `folds.ts`.
- [ ] **Step 4: Write the failing panel tests**: a remote's line has a fold arrow and its branch count after `active`, folds on a click on the arrow and on Left / Right with the line focused, and keeps its menu and double-click; `no branches yet` has neither arrow nor number; branches under a remote read `main`, not `origin/main`, with the full name in the tip, the menu's label and what actions get; a branch inside a folder shows the part after the folder's prefix and its tip starts with the full name; a folder line is a button named `features, folder, 2 branches` with `aria-expanded`, folds on click, Enter, Space, Left, Right, has no menu, is not dragged, takes no drop; a folded folder holding the current branch carries the tint and bar and `, holds the current branch`; priority branches stay first, flat, numbered, outside every folder; the filter flattens and emptying it restores the folds; the drop hit test agrees with the drawn lines with folders folded and open (Review Focus 3); a fold whose folder is gone is forgotten; only the lines in view are in the document with 7,000 branches.
- [ ] **Step 5: Run** them — fail. **Step 6: Implement** in `RefsPanel.tsx`. Indent: 12 px per depth on top of the section's.
- [ ] **Step 7: Run** `npx tsc --noEmit`, `npx vitest run`.
- [ ] **Step 8: Commit** `feat(refs): remote branches nest, branches group into folders`.

### Task 2 (stream A): Worktree lines

**Files:**
- Modify: `src/features/refs/RefsPanel.tsx`, `src/features/icons/icons.tsx` (a `HomeIcon`), `src/features/icons/icons.test.tsx`, the panel's tests
- Create: `docs/smoke/milestone-16-panel.md` (Parts 1, 2, 3 of the spec)

- [ ] **Step 1: Write the failing tests**: the main worktree's line starts with the home icon and its name ends `, main worktree` for a screen reader; a linked one starts with the worktree icon; no `main worktree` chip and no `here` chip anywhere; the worktree this window shows has the current line's tint and bar, `aria-current="true"`, and its name ends `, shown in this window`; `locked` and `missing` stay chips; in a narrow panel the branch's name is cut before the worktree's name (the name's element does not shrink below its text until the branch's has shrunk to nothing: assert on the classes or styles that decide it); the main worktree's tip is unchanged.
- [ ] **Step 2: Run** — fail. **Step 3: Implement.** **Step 4: Run** `npx tsc --noEmit`, `npx vitest run`, `npm run build`, `scripts/check-bundle.sh`.
- [ ] **Step 5: Write** the smoke file. **Step 6: Commit** `feat(refs): a worktree's name first, an icon for the main one, the shown one highlighted`.

### Task 3 (stream B): The working row steps aside

**Files:**
- Create: `src/features/working/shown.ts`, `src/features/working/shown.test.ts`
- Modify: `src/features/working/WorkingRow.tsx`, `src/features/layout/Workspace.tsx`, `src/features/graph/GraphHeader.tsx`, `src/features/graph/CommitMenu.tsx` (and `src/features/actions/commitActions.ts` if the menu's entries are made there), `src/features/graph/GraphCanvas.tsx` only for the Up key from the first row, their tests
- Create: `docs/smoke/milestone-16-working-row.md` (Part 4 of the spec)

**Interfaces:**
- Produces (in `shown.ts`):

```ts
export type RowFacts = { statusRead: boolean; files: number; operation: boolean; dragOffers: boolean; nothingSelected: boolean };
/** The spec's Part 4 rule: the first status read, and any of files, an operation, a drag that offers the row, no commit selected. */
export function rowShown(f: RowFacts): boolean;
/** Whether the selection leaves the working changes for HEAD's commit now: clean, idle, nothing selected, a HEAD commit exists, and `moment` is one of the three. */
export function leavesForHead(f: RowFacts, moment: "firstStatus" | "becameClean" | "committed", headOid: string | null): boolean;
```

- The value in the layout is `rowShown(...)` held while a menu is open (reference, commit or drop menu) and brought up to date when it closes.
- The preview sentence: in the row when shown; otherwise in the graph's header line, over the column titles, accent colour, cut with an ellipsis; the polite live region stays in the document always.
- `Amend last commit…` on the menu of the commit HEAD points at: the same action as the palette's `changes.amend` (same words, same preview), no second palette entry.

- [ ] **Step 1: Write the failing tests** in `shown.test.ts`: each line of the rule alone and in pairs; nothing shown before the first status; `leavesForHead` true only at the three moments with a clean, idle tree, nothing selected and a HEAD commit; false with files, an operation, a selection, or no commits.
- [ ] **Step 2: Run** — fails. **Step 3: Implement** `shown.ts`.
- [ ] **Step 4: Write the failing component tests**: the row is not in the document when clean and a commit is selected, and the graph's scroller starts where the row was; it is there with files, with an operation, while a drag offers it, and when nothing is selected; a repository opened clean selects HEAD's commit by id (a detached HEAD's commit included) and nothing scrolls; going dirty → clean with nothing selected selects HEAD's commit; a commit or amend from the box that leaves the tree clean selects the new HEAD commit; an empty repository keeps the working changes and the row; `← Working changes`, `Commit…`, `Amend last commit…` and showing a file's diff show the row on a clean tree until a commit is selected; a hover or a focused menu entry never shows the row and its sentence appears in the header line instead, with the live region saying it; an open menu holds the row's state through status flips and it lands once on close, the selection moving at most once (Review Focus 4); a drag that begins while the row is hidden brings it in and a drop on it is taken (the row's box is read at the pointer's position, not at mount); Up from the graph's first row focuses the row only when it is shown; the commit HEAD points at has `Amend last commit…` on its menu, other commits do not, and choosing it opens the working changes with `Amend` on.
- [ ] **Step 5: Run** — fail. **Step 6: Implement.** **Step 7: Run** `npx tsc --noEmit`, `npx vitest run`, `npm run build`, `scripts/check-bundle.sh`.
- [ ] **Step 8: Write** the smoke file. **Step 9: Commit** `feat(working): the working row is shown only when there is something to say`.

### Task 4 (stream C): The graph shows where the remote is

**Files:**
- Modify: `src/features/refs/branchRemotes.ts`, `src/features/graph/remoteMarks.ts`, `src/features/graph/draw.ts`, `src/features/graph/GraphCanvas.tsx` (labels: drawing, hit test, hidden count, hover card, spoken description), their tests (`src/features/graph/*.test.ts*`, `src/features/refs/branchRemotes.test.ts`)
- Create: `docs/smoke/milestone-16-origin-pills.md` (Part 5 of the spec)

**Interfaces:**
- `branchRemotes.ts` produces, once per references read:

```ts
/** Per local branch: its counterpart on each configured remote (its upstream when on that remote, else the same name there), with that branch's commit id (null when it has none). */
export type Counterpart = { remote: string; branch: string; oid: string | null; server: Server };
export function counterparts(refs: Refs_Serialize | null): ReadonlyMap<string, readonly Counterpart[]>;
```

- `remoteMarks.ts` produces, from that, once per references read:

```ts
export type PillMarks = {
  /** Local branch → the marks its pill carries: only counterparts on the same commit id as the branch. */
  local: ReadonlyMap<string, BranchMarks>;
  /** Remote branch (full name, `origin/main`) → the local branches it folds into when their pill is on the same row. */
  foldsInto: ReadonlyMap<string, readonly string[]>;
  /** Remote label (full name) → its server's kind, for the icon its own pill starts with; the generic kind for a branch of no configured remote. */
  kindOf: ReadonlyMap<string, HostKind>;
};
export function pillMarks(refs: Refs_Serialize | null): PillMarks;
/** Whether `label` (a Remote label) is left out on a row with these labels: it folds into a Local label present on the row. Allocates nothing. */
export function foldedOnRow(label: RefLabel, row: readonly RefLabel[], marks: PillMarks | null): boolean;
```

- `draw.ts`: `placeLabels` skips a label for which `foldedOnRow` is true (it is not counted among the row's labels, placed or hidden) and gives a Remote pill the room of one mark before its name (`MARK_SIZE + MARK_GAP`); a Remote pill cut to fit keeps its icon and shortens its name. Every caller of `placeLabels` (drawing, `labelAt`, `hiddenLabels`, the hover card's list, the spoken description) passes the same `PillMarks`, so they agree by construction. `src/features/pulls/entry.ts` decides its one branch's counterpart by its own copy of the old rule: leave that file alone (another work owns it) and say in your report whether `counterparts` could replace it later.

- [ ] **Step 1: Write the failing tests** for `counterparts` and `pillMarks`: upstream on the remote; no upstream but the same name on a remote; upstream on one remote and the same name on another (one counterpart per remote); a remote branch with a null commit id is never "same commit"; same commit → the local carries the mark and the remote folds into it; different commits → the local carries nothing and nothing folds; a remote's `HEAD` pointer gets a kind and never folds; a branch of no configured remote gets the generic kind; two locals whose counterpart is the same remote branch → it folds into both.
- [ ] **Step 2: Run** — fails. **Step 3: Implement** both.
- [ ] **Step 4: Write the failing canvas tests** (the existing fake-canvas harness of the graph's tests): a row with Local `main` and Remote `origin/main`, same commit → one pill, `main` then the icon; the hit test, the hidden count (0), the hover card (`On origin (github.com)`) and the spoken text (`main, on origin`) agree; a row with only Remote `origin/main` → an outlined pill that starts with the icon, then `origin/main`; a remote label whose local branch's label is on another row is drawn (never left out); the narrowest column: a remote pill keeps its icon and shortens its name, then joins the hidden labels whole; Review Focus 5 (two remotes, same server); a frame with 1,000 rows of labels allocates nothing in `placeLabels` (as the existing allocation test asserts for marks).
- [ ] **Step 5: Run** — fail. **Step 6: Implement** in `draw.ts` and `GraphCanvas.tsx`. **Step 7: Run** `npx tsc --noEmit`, `npx vitest run`, `npm run build`, `scripts/check-bundle.sh`.
- [ ] **Step 8: Write** the smoke file. **Step 9: Commit** `feat(graph): a remote branch's pill carries its server's icon; a local pill only when on the same commit`.

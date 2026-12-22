# Undo Timeline Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Every write the person starts in memegit becomes a step in a per-repository timeline of the newest 30, and Cmd+Z (or the operation log, or the palette) shows what undoing the newest undoable step puts back and does it only when nothing it would overwrite has changed since.

**Architecture:** The core wraps every public write method of `RepoWriter` in one wrapper (`RepoWriter::step`) that takes the turn, records what the kind can change (HEAD and in-progress state always; references, an index copy and raw file content through per-area recorders), runs the body with every operation-log entry tagged with its repository and step, records again, and files the step in the repository's `Timeline` (Task 1). Undo is a generic engine (Task 1) that runs a per-kind planner returning guarded actions; the planners for reference kinds (Task 3), index and content kinds (Task 4) and the kinds that need both (Task 5) live in separate files behind fixed signatures. The bridge exposes the list, an event and `undo_plan` / `undo_run` / `undo_cover`, and the interface holds one steps store (Task 2); the operation log panel becomes the timeline with a per-repository receipt (Task 6); Cmd+Z, the undo dialog, the palette action and the confirmations' sentence come last (Task 7).

**Tech Stack:** Rust stable 1.100 (edition 2024, async closures available), `gix` 0.91, Tauri 2 with `tauri-specta`; React 19, TypeScript, Tailwind CSS 4, Vitest, Testing Library. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-22-undo-timeline-design.md` — read it whole before any task, including "Settled after the builder check" (cited as S1–S14) and "Calls made without asking" (C1–C11). Facts about today's code: `.superpowers/sdd/recon-undo-timeline.md`. The Git behaviour verified for this design: `.superpowers/sdd/builder-check-undo.md` (losses L1–L13, experiments T1–T17).

**Build order:**

| Group | Tasks | Built | Merged in this order |
|---|---|---|---|
| 1 | Task 1 Core steps and the undo engine | alone | 1 |
| 2 | Task 2 Bridge and steps store · Task 3 Undo of reference steps · Task 4 Undo of index and content steps | at once, three worktrees | 2, 3, 4 |
| 3 | Task 5 Undo of reset mixed/hard and apply/pop · Task 6 Timeline panel and receipt · Task 7 Cmd+Z, dialog, palette, confirmations | at once, three worktrees | 5, 6, 7 |

Tasks of one group never import each other's new code. Task 1 fixes every name the others use: Tasks 3, 4 and 5 fill the bodies of three files Task 1 creates as stubs; Tasks 6 and 7 use only Task 2's store and the generated bindings, and mock them in tests. After merging Group 2 and again after Group 3, run `npm run bindings` (generated file; a conflict in `src/ipc/bindings.ts` is resolved by regenerating, never by hand) and `npm run check`. Task 8 is conditional: it is built only if the smoke check of Task 7 finds the system's Edit menu swallowing Cmd+Z.

**Shared files and who owns which part:**

| File | Owner and part |
|---|---|
| `crates/core/src/steps/refs.rs`, `files.rs`, `mixed.rs` | Task 1 creates them as stubs with the exact signatures below; Task 3 owns `refs.rs`, Task 4 `files.rs`, Task 5 `mixed.rs` afterwards (bodies and private items; the stub signatures stay) |
| `crates/core/src/write/preview.rs` | Task 1 adds the `("undo_run", &[])` entry to `OPERATIONS`; Task 3 adds the new `PreviewKey` variants, their templates, `ALL` entries, and fills `undo_run`'s key list; Task 5 appends `PreviewKey::DiscardTracked` to `undo_run`'s list |
| `crates/core/tests/preview.rs` | Task 3 only (new test + `TESTED`) |
| `crates/core/tests/common/mod.rs` | Task 1 only (`RepoState`, `TestRepo::state`, `undo_newest`) |
| `crates/core/src/write/*_ops.rs`, `queue.rs`, `runner.rs`, `crates/core/src/oplog.rs` | Task 1 only |
| `crates/core/src/platform/{mod.rs,unix.rs}` | Task 4 only |
| `crates/core/Cargo.toml` | Task 4 only (`[[bench]] name = "undo"`) |
| `src-tauri/src/{lib.rs,state.rs,events.rs}`, `src-tauri/src/commands/steps.rs` | Task 2 only |
| `src/test/bindings.ts` | Task 2 only (defaults for the four new commands) |
| `src/ipc/bindings.ts` | generated: Tasks 1, 2, 3 regenerate; on a merge conflict, regenerate |
| `src/App.tsx` | Task 6: the `repoId={active?.id ?? null}` prop on `<StatusBar …>`. Task 7: imports of `installUndoShortcut` and `UndoDialog`; `const activeRef = useRef(activeId); activeRef.current = activeId;` and `useEffect(() => installUndoShortcut(() => activeRef.current), []);` directly after the `installPaletteShortcut` effect; `<UndoDialog activeId={activeId} />` directly after `<Palette />` |
| `src/app.whole.test.tsx` | Tasks 6 and 7 each append one test at the end; on merge keep both |
| `src/features/oplog/*`, `src/features/status/*`, `src/features/layout/{panelState.ts,BottomPanel.tsx}` | Task 6 only (Task 1 adds the three new fields to the `OpLogEntry` literals in `oplog.test.tsx` and `status.test.tsx`, nothing else) |
| `src/features/confirm/*`, `src/features/changes/{ChangesPanel.tsx,CommitBox.tsx,requests.ts}`, `src/features/refs/actions.ts`, `src/features/actions/*`, `src/features/palette/Palette.tsx`, `README.md`, `docs/smoke/milestone-8.md` | Task 7 only |

## Global Constraints

- Standing decisions (`.superpowers/sdd/2026-12-22-palette-and-receipts/implementer-rules.md`, still in force):
  - Integers that cross the bridge are `u32` (or `i64` with `#[specta(type = i32)]` as `OpLogEntry.started_ms` does, or `f32`), never `usize` or `u64`.
  - Interface calls: `commands.x().then(use, e => report(toCoreError(e)))`. A rejected promise never vanishes.
  - The core owns all state and decides; the interface re-reads and never predicts. (One approved exception: whole-file stage/unstage rows move at once.)
  - `src/ipc/bindings.ts` is generated by `npm run bindings`; never edit it by hand.
  - Platform-specific code only under `crates/core/src/platform/`.
  - Text from a repository (titles, paths, branch names, commands) is shown through `visibleText` / `oneLine` (`src/features/oplog/text.ts`).
- Every Git command goes through `GitRunner` and is logged, undo's too. In-process work that changes the repository is logged as one line in words (exact words below).
- Every task ends with `npm run check` exit 0 before its commit. Rust commands start with `source "$HOME/.cargo/env"`. A task that changes a type or command on the bridge runs `npm run bindings`.
- No implementer launches the app or runs `scripts/measure-*.sh` or a bench `--gate`; the controller does after merging. `target/fixtures` is shared and read-only.
- No new npm or cargo dependency. Colours only from `src/styles/theme.css` tokens.
- Anti-goals are hard rules: no `git reset --hard`, `git clean`, `git checkout --force`, `--force` of any kind in undo; no reference of the app's in the repository; nothing of the app's in the repository outside `<git dir>/memegit/` (the unreachable content objects that hold saved file content excepted, as the design says); no content restored through Git's filters (the in-process writer restores bytes; the one exception is undo of stash apply and pop, which restores clean tracked files from the index with `git restore --worktree`, as the design says); undo never writes or deletes through a symbolic link; undo never moves a branch the step did not move; no Cmd+Z in a text field, the editor or the terminal.
- Constants (Rust, `crates/core/src/steps/mod.rs` unless named):
  - `pub const MAX_STEPS: usize = 30;`
  - `pub const MAX_COPY_BYTES: u64 = 256 * 1024 * 1024;`
  - `pub const UNDO_DIR: &str = "memegit/undo";` (relative to `Repo::git_dir()`, the worktree's git directory)
  - Bench gates (`crates/core/benches/undo.rs`): `STAGE_RECORD_GATE = 10 ms`, `DISCARD_COPY_GATE = 150 ms`, `UNDO_STAGE_GATE = 150 ms`, each a median of 15 runs after 2 warm-ups. `scripts/measure-stage.sh` must still report under 100 ms; every phase-1 gate still passes.
- User-facing strings are copied verbatim from this plan; tests assert them. In-process log lines (the `command` of the entry, exactly):
  - `memegit puts the saved staging area in place`
  - `memegit writes the saved content of 1 file back` / `memegit writes the saved content of 3 files back`
  - `memegit removes 1 file the step created` / `memegit removes 2 files the step created`
  - `memegit notes the saved data this undo uses` (output: one line per saved item, see Task 1)
  - `memegit keeps Git's automatic gc off in this repository while this step can be undone`
- Commit messages: `type(scope): lower-case sentence` (`feat(core):`, `feat(ui):`, `test(core):`, `docs(smoke):`), ending with the attribution line the controller gives.

## Review Focus

1. **`git status` (or any index refresh) runs between the step and Cmd+Z**: the index file is rewritten with new file times but the same entries. The undo must still go ahead; only entries (path, stage, mode, id) count. — Task 4, test `stage_undo_ignores_an_index_refresh_by_git_status`.
2. **The repository changes between the dialog opening and Enter** (the terminal commits, the watcher re-reads): `undo_run` must run every check again inside the turn and refuse with what moved, changing nothing. — Task 3, test `undo_run_checks_again_and_refuses_what_moved_after_the_plan`.
3. **Paths that look like options, pathspec magic or have a newline** (`-x`, `:(top)a`, `a\nb`, `a*`): content written back, removed and restored only at that literal path; titles shown with marks. — Task 4, test `discard_undo_of_paths_named_like_options_and_pathspec_magic`; Task 5, test `l6_apply_undo_restores_a_star_path_literally`.
4. **The tab closes or another tab becomes active while the undo dialog is open**: the dialog closes and never undoes in a repository other than the one it showed. — Task 7, test `the undo dialog closes when the active repository changes`.
5. **A symbolic link to a huge file, or a file that only lost its executable bit, under discard**: the copy counts the link's text, not its target, against 256 MB; undo restores the link as a link and the bit as it was. — Task 4, test `a_symlink_to_a_large_file_counts_as_its_link_text_and_modes_come_back`.

---

## Reference tables (all tasks)

### Step kinds, titles, records and undo

`b` = the branch HEAD is on when the step starts (`HEAD` when detached); `short(x)` = the first 7 characters of a commit id; `rev` shown short: `refs/heads/x`→`x`, `refs/remotes/o/x`→`o/x`, `refs/tags/v`→`v`, a 40-character id → 7 characters, else as given. One path → that path (a folder entry keeps its `/`); n > 1 paths → `n files`. Commit summary = the message's first line that is not blank, without `\r`.

Generic, every step (Task 1): before and after, `HeadRecord` (branch name and id, unborn name, or detached id) and the operation in progress (`Option<OpKind>`). Generic checks at undo, every kind, before any planner check: the step is still the target; HEAD is as the step left it (**except** `BranchCreate` without switching, `BranchRename`, `BranchDelete`, `StashDrop`, whose undo touches neither HEAD's branch nor the files); no operation in progress unless the step's `before.in_progress` is that same operation; no sparse checkout or split index.

| Kind | Title example | Owner | Recorded (before; after the same unless said) | Checks (beyond generic) | Undo, in order | Lines (dialog) |
|---|---|---|---|---|---|---|
| `Stage`, `Unstage` | `Stage src/a.ts`, `Stage 3 files`, `Unstage 3 files` | T4 | index copy | index entries = after copy; copy exists | put index | `Puts the staging area back as it was.` |
| `StageLines`, `UnstageLines` | `Stage lines in src/a.ts` | T4 | index copy | as Stage | put index | as Stage |
| `MarkResolved` | `Mark resolved: src/a.ts` | T4 | index copy | as Stage | put index | as Stage |
| `TakeOurs`, `TakeTheirs` | `Take ours: src/a.ts` | T4 | index copy; content of the path | files as left; index; data | write content; put index | `Puts back src/a.ts as it was, with its conflict.` · `Puts the staging area back as it was.` |
| `Discard` | `Discard src/a.ts`, `Discard 3 files` | T4 | index copy; content of every path the discard can destroy (named paths, untracked and ignored included; every file under a named folder); after: each path's state | files as left (incl. created ones); index; data | write content; remove created; put index | `Puts back the content of 3 files:` + paths · `Deletes again the 1 file the discard brought back:` + paths (only if any) · `Puts the staging area back as it was.` |
| `Commit` | `Commit: fix typo` | T3 | ref of `b` (or unborn / detached HEAD) | ref = after; published; data (before commit) | `update-ref` back (unborn before: `update-ref -d`) | `Moves main back to a1b2c3d; the changes stay staged.` (first commit: `Removes the first commit of main; the changes stay staged.`) · `The message goes back to the commit box if it is empty.` |
| `Amend` | `Amend: fix typo` | T3 | ref of `b` | ref; published; data | `update-ref` back | `Moves main back to a1b2c3d, the commit before the amend; the changes stay staged.` |
| `ResetSoft` | `Reset main to a1b2c3d (soft)` | T3 | ref of `b` | ref; data | `update-ref` back | `Moves main back to a1b2c3d.` |
| `ResetMixed` | `Reset main to a1b2c3d (mixed)` | T5 (records T3 + T4) | ref; index copy | ref; index; data | `update-ref` back; put index | moves line · staging line |
| `ResetHard` | `Reset main to a1b2c3d (hard)` | T5 (records T3 + T4) | ref; index copy; content of the hard-reset copy set (below) | ref; nothing in the way; index; files; data | `reset --keep <before>`; put index; write content | moves line · staging line · `Puts back the content of 3 files:` + paths (only if any) |
| `BranchCreate` | `Create branch feat` | T3 | `refs/heads/<name>`; HEAD | name at after value; (switched: nothing in the way) | (switched: switch back); `git branch -D` | (`Switches back to main.`) · `Deletes the branch feat.` |
| `Switch`, `CheckoutDetached` | `Switch to feat`, `Check out a1b2c3d` | T3 | HEAD; for a remote name, `refs/heads/<local>` | nothing in the way; a created branch still at its value | switch back (`--no-overwrite-ignore`); `git branch -D <local>` if the switch created it | `Switches back to main.` (or `Switches back to a1b2c3d (detached).`) · `Deletes the branch x, which the switch created.` (only if created) |
| `BranchRename` | `Rename feat to feature` | T3 | `refs/heads/<old>`, `refs/heads/<new>` | new at after value; old absent | `git branch --move <new> <old>` | `Renames feature back to feat.` |
| `BranchDelete` | `Delete branch feat` | T3 | `refs/heads/<name>`; the whole `branch.<name>.*` section of the repository's config file, in order | name absent; data | `git branch <name> <id>`; `git config --add` per setting | `Brings back the branch feat at a1b2c3d, with its settings.` · `Its reflog is not brought back.` |
| `Merge`, `Pull`, `Rebase`, `CherryPick`, `Revert` | `Merge feat into main`, `Pull main`, `Rebase feat onto main`, `Cherry-pick a1b2c3d`, `Revert a1b2c3d` | T3 | ref of `b`; rebase and pull: every `refs/heads/*` | ref; for rebase/pull every other branch that moved is at its after value; nothing in the way; published (commits made); data | `reset --keep <before>`; rebase/pull: `update-ref` back for each other moved branch | `Moves main back to a1b2c3d, where it was before the rebase.` · `Also moves back:` + branch names (only if any) · `What the pull fetched stays.` (pull only) |
| `StashSave` | `Stash changes` | T3 | `refs/stash` and the stash list | `refs/stash` = after; the stash's tracked paths unchanged; its untracked paths absent on disk; data | `git stash pop --index stash@{0}` | `Puts the stashed changes back and removes the stash entry.` |
| `StashApply`, `StashPop` | `Apply stash`, `Pop stash` | T5 (records T3 + T4) | stash list; index copy; refused as "there were uncommitted changes" unless no staged or unstaged change to a tracked file before; after: the paths the step changed (status after ∪ the stash's diff) with each path's state | index; files; pop: `refs/stash` = after | put index; `git restore --worktree` (literal, from stdin) for the changed tracked paths; remove created; pop: `git stash store` only if the entry is gone | `Puts back the 3 files the stash changed:` + paths · staging line · (pop, entry gone) `Brings back the stash “WIP on main: fix”.` |
| `StashDrop` | `Drop stash` | T3 | stash list | `refs/stash` = after; data (commit, its parents and trees) | `git stash store --message=<message> <commit>` | `Brings back the stash “WIP on main: fix” as the newest entry.` |
| `Continue`, `Skip`, `Abort` | `Continue the rebase`, `Skip this commit of the rebase`, `Abort the rebase` | T1 | join the open step (no step of their own); with no open step: own step | — | — | — |
| `Fetch` | `Fetch` | T1 | — | — | — | — |
| `Push` | `Push main` | T1 | — | — | — | — |
| `Undo` | `Undo: Discard 3 files` (finishing: `Finish undo: Discard 3 files`) | T1 | — | — | — | — |

Plan decision: a title's op name comes from the operation in progress when the step starts; with none, `operation` (`Continue the operation`) — such a call is refused by the method anyway.

**Hard-reset copy set** (Task 4, sized identically by `undo_cover`): every path the in-process status lists as staged or unstaged (tracked changes, staged new files, deletions), plus, for each blob path `P` of the target commit's tree that is **not** in the current index: `P` itself if a file or symbolic link is there (if a folder is there, every file under it), and each proper prefix of `P` that is a file or symbolic link not in the index. Paths in the current index and unmodified are not copied: their content is in the index copy's blobs.

**Undo commands** (Task 3 adds the keys; reused keys keep their template):

| Key | Template |
|---|---|
| `UndoMoveBranch` (new) | `git update-ref -m <reason> <ref> <new-commit> <old-commit>` |
| `UndoMoveDetached` (new) | `git update-ref --no-deref -m <reason> HEAD <new-commit> <old-commit>` |
| `UndoDeleteFirstCommit` (new) | `git update-ref -m <reason> -d <ref> <old-commit>` |
| `UndoResetKeep` (new) | `git reset --quiet --keep --end-of-options <commit> --` |
| `UndoSwitch` (new) | `git switch --no-overwrite-ignore --no-guess --end-of-options <branch>` |
| `UndoSwitchDetach` (new) | `git switch --no-overwrite-ignore --detach --end-of-options <commit>` |
| `UndoConfigAdd` (new) | `git config --add <key> <value>` |
| `UndoStashPop` (new) | `git stash pop --index <stash>` |
| `UndoStashStore` (new) | `git stash store --message=<message> <commit>` |
| `BranchDeleteForce` (reused) | `git branch -D --end-of-options <branch>` |
| `BranchRename` (reused) | `git branch --move --end-of-options <branch> <new-name>` |
| `BranchCreate` (reused) | `git branch --end-of-options <name> <start>` |
| `DiscardTracked` (reused, Task 5) | `git restore --worktree --pathspec-from-file=- --pathspec-file-nul --` |

Plan decision: the `update-ref` reason is `memegit: undo <step title>` with line breaks replaced by spaces (one argument; the placeholder matches it). A setting recorded without a value (`[branch "x"] rebase`) is restored as `true`.

### Step states

`UndoState` = `CanBeUndone` · `Undone` · `PartlyUndone` · `InProgress(OpKind)` (the open step) · `Cannot(CannotUndo)`. "Stage family" = `Stage`, `Unstage`, `StageLines`, `UnstageLines`, `TakeOurs`, `TakeTheirs`, `MarkResolved`.

| From | Event | To |
|---|---|---|
| — | filed: kind `Push`, succeeded | `Cannot(LeftThisMachine)` |
| — | filed: kind `Push`, failed; kind `Fetch` | `Cannot(NothingToUndo)` |
| — | filed: kind `Undo` | `Cannot(UndoOfUndo)` |
| — | filed: `Continue`/`Skip`/`Abort` with no open step | `Cannot(NotStartedHere(k))`, k = operation in progress before |
| — | sparse checkout or split index detected when recording | `Cannot(NotSupported)` |
| — | a recorder answered "cannot" (`TooLarge`, `UncommittedChanges`) or the after-record failed (`NotSupported`) | that `Cannot(…)` |
| — | the before-record failed and the kind is not `Discard`, `ResetHard`, `BranchDelete`, `StashDrop` (those refuse the write instead) | `Cannot(NoCopy)` |
| — | `before.in_progress = Some(k)` and kind not in the stage family | `Cannot(MadeDuringOperation(k))` |
| — | the method failed and the records show nothing changed | `Cannot(NothingToUndo)` |
| — | kind in {Merge, Pull, Rebase, CherryPick, Revert}, `before.in_progress = None`, `after.in_progress = Some(k)` | `InProgress(k)` (the open step) |
| — | otherwise | `CanBeUndone` |
| `InProgress(k)` | a step starts and operation k is no longer in progress (it ended outside the app) | `Cannot(EndedBy { title: "another program" })` |
| `InProgress(k)` | a joined `Continue`/`Skip` succeeds and leaves nothing in progress | `CanBeUndone` (after-record re-taken) |
| `InProgress(k)` | a joined `Continue`/`Skip` fails and leaves nothing in progress | `Cannot(EndedBy { title: "another program" })` |
| `InProgress(k)` | a joined `Abort` | `Cannot(Aborted(k))` |
| `InProgress(k)` | a `Commit` step leaves nothing in progress | `CanBeUndone` (the open step's after-record re-taken with the open step's spec) |
| `InProgress(k)` | any other step leaves nothing in progress | `Cannot(EndedBy { title })` (title of that step) |
| `CanBeUndone` with `before.in_progress = Some(k)` | operation k ends by abort | `Cannot(Aborted(k))` |
| `CanBeUndone` with `before.in_progress = Some(k)` | operation k ends any other way (open step or not) | `Cannot(PartOfFinished(k))` |
| `CanBeUndone` | `undo_run` succeeds | `Undone` |
| `CanBeUndone` / `PartlyUndone` | `undo_run` fails after at least one action ran | `PartlyUndone` (remaining actions kept, guards re-captured) |
| `CanBeUndone` / `PartlyUndone` | `undo_run` refuses or fails before any action | unchanged |
| `PartlyUndone` | finishing succeeds | `Undone` |
| `CanBeUndone` | a check finds a saved object gone | `Cannot(DataGone)` |
| any but `InProgress` / `PartlyUndone` | more than `MAX_STEPS` kept | dropped, oldest first; `Timeline.dropped = true` |

**Target (what Cmd+Z means)**, newest first: `InProgress(k)` → `UndoTarget::Blocked { block: Operation(k) }`; a succeeded `Push` → `Blocked { block: Push }`; `CanBeUndone` or `PartlyUndone` → `UndoTarget::Step` (`finish: true` for `PartlyUndone`); anything else is passed over. None → `Nothing { older: dropped }`. Each `CanBeUndone`/`PartlyUndone` step that is not the target gets `waiting`: the nearest blocking step above it (`Wait::Push` / `Wait::Operation(k)`), else `Wait::StepAbove`.

Plan decisions: an open step and a partly-undone step are never dropped by the limit (the open step must still be there when its operation ends). Only a method's failure with no change gives "nothing to undo" (a successful no-op is still undoable; computing "changed" on success would read the index twice on every stage). Calls refused before the wrapper (empty message, empty path list, an invalid path checked without the turn, `file_write`'s size) are not steps.

### Strings the core composes (refusals and Cmd+Z answers)

- No step: `Nothing to undo in this repository.`; with dropped steps: `Nothing to undo in this repository: older steps are not kept (only the newest 30).`
- Push: `Everything before the push is published; undo stops here.`
- Open operation (and the generic "operation in progress" check): `A rebase is in progress. Abort it to go back to where it started, or finish it.` (`merge`, `cherry-pick`, `revert` likewise)
- HEAD: `You are on feat now; this step was made on main.` — HEAD described as `on <branch>` or `at a1b2c3d (detached)`: `You are at d4e5f6a (detached) now; this step was made on main.`
- Reference moved: `main has moved since this step (it was a1b2c3d, it is now d4e5f6a).`; reference expected absent: `There is a branch named feat now; this step had removed it.`; stash: `The stash has changed since this step.`
- Index: `The staging area changed after this step.`
- Files: `These files changed after this step: a.txt, b.txt.` (more than five: the first five then `and 12 more`)
- In the way: `Files Git does not track are where the undo would write: .env. Move them away first.`
- Published: `This is already on origin/main.`
- Data gone: `Cannot be undone: the data is gone (Git removed it).`
- Not supported (no planner, sparse, split): `Cannot be undone: not supported here.`
- Not the target any more: `The newest step changed. Press ⌘Z again.`
- Stopped half-way (error message of `undo_run`): `The undo stopped half-way: <the failing action's words or command> failed. Press ⌘Z to finish it.` with the failure in `detail`.

### Losses and Testing items → tests

| Item | Test | Task |
|---|---|---|
| L1 / T16 HEAD moved to another branch after a commit | `l1_commit_undo_refuses_after_head_moved_to_another_branch` | 3 |
| T17 branch moved meanwhile (`update-ref` refuses) | `commit_undo_refuses_when_the_branch_moved` | 3 |
| L2 / T3b ignored file where `reset --keep` would write | `l2_merge_undo_refuses_when_an_ignored_file_is_in_the_way` | 3 |
| L2 / T13 ignored file where `switch` would write | `l2_switch_undo_refuses_when_an_ignored_file_is_in_the_way` | 3 |
| L3 / T1, T2 hard reset over untracked and ignored files and an untracked folder | `l3_hard_reset_over_untracked_ignored_files_and_a_folder_is_undone_whole` (undo) · `hard_reset_copy_set_holds_untracked_ignored_and_folder_files` (record, cover) | 5 · 4 |
| L4 / T8 LF content under `core.autocrlf=true` | `l4_discard_undo_gives_back_lf_bytes_under_autocrlf` | 4 |
| L4 / T8c lossy clean filter | `l4_discard_undo_gives_back_what_a_clean_filter_strips` | 4 |
| L4 / T9 symbolic link | `l4_discard_undo_gives_back_a_symbolic_link` | 4 |
| L5 / T11c old stash dropped then `git gc --prune=now` | `l5_old_stash_dropped_then_pruned_says_the_data_is_gone` | 3 |
| L5 automatic gc held off | `l5_automatic_gc_is_off_for_the_apps_commands_while_a_dropped_stash_can_be_undone` · `held_gc_reaches_git_through_the_environment` | 3 · 1 |
| L6 / T7 `a*` beside `a` and `ab` | `l6_discard_undo_of_a_star_file_touches_only_that_file` · `l6_apply_undo_restores_a_star_path_literally` | 4 · 5 |
| L7 / T5, T6 folder restore, absent path | `l7_discard_undo_of_a_folder_keeps_tracked_files_and_removes_only_what_it_created` | 4 |
| L8 undo stops half-way, then Finish undo | `l8_discard_undo_whose_index_put_fails_is_partly_undone_then_finished` · `l8_hard_reset_undo_whose_second_action_fails_then_finish_undo` | 4 · 5 |
| L9 / T10 pop that conflicts | `l9_undo_of_a_pop_that_conflicted_stores_no_second_entry` | 5 |
| L10 / T12 `rebase.updateRefs` | `l10_rebase_undo_moves_back_every_branch_it_moved` | 3 |
| L11 / T14 stash undo with a colliding untracked file | `l11_stash_undo_refuses_when_an_untracked_path_of_the_stash_exists` | 3 |
| L12 apply onto a renamed file | `l12_apply_undo_covers_a_change_applied_onto_a_renamed_file` | 5 |
| L13 branch settings | `l13_delete_undo_restores_every_branch_setting` | 3 |
| T4 first commit (`update-ref -d`) | `first_commit_undo_leaves_an_unborn_branch_and_the_index` | 3 |
| T15 stash undo with an edit to another file | `stash_undo_keeps_an_edit_to_another_file` | 3 |
| One test per kind (do, undo, compare `TestRepo::state()`) | `undo_of_<kind>_puts_back_the_state_before` for each kind in its owner task | 3, 4, 5 |
| One test per check where the state moved (refuse, state unchanged) | HEAD (L1), refs (T17), index `stage_undo_refuses_when_the_staging_area_changed`, files `discard_undo_refuses_when_a_file_changed_after`, in the way (L2), published `commit_undo_refuses_when_the_commit_is_on_the_upstream`, data (L5), operation `undo_refuses_while_an_operation_started_elsewhere_is_in_progress` | 3, 4, 1 |
| Discard specials: untracked file and folder, ignored, deleted, symlink, executable bit, CRLF, spaces and non-ASCII | `discard_undo_round_trips_every_kind_of_path` + the L4 tests | 4 |
| First commit, amend, detached HEAD, branch with upstream, merge ff and merge commit | `first_commit_…`, `undo_of_amend_…`, `undo_of_a_commit_on_a_detached_head_…`, `commit_undo_refuses_when_the_commit_is_on_the_upstream`, `undo_of_a_fast_forward_merge_…`, `undo_of_a_merge_commit_…` | 3 |
| Rebase stopped then continued; aborted | `an_operation_that_stops_is_one_open_step_until_continued`, `an_aborted_operation_leaves_nothing_to_undo` (states) · `undo_of_a_rebase_that_stopped_and_was_continued_…` (undo) | 1 · 3 |
| Stash with untracked files; pop that conflicts | `undo_of_stash_save_with_untracked_files_…` · L9 | 3 · 5 |
| 30-step limit; 256 MB limit (injected); split index; sparse; linked worktree | `the_timeline_keeps_the_newest_30_steps` · `a_discard_over_the_copy_limit_proceeds_and_cannot_be_undone` · `steps_in_a_sparse_checkout_or_split_index_cannot_be_undone` · `stage_undo_in_a_linked_worktree_uses_its_own_index_and_folder` | 1 · 4 · 1 · 4 |
| Writes while stopped; continue for a rebase not started here | `writes_while_stopped_cannot_be_undone_and_a_commit_ends_a_merge_as_finished`, `continue_for_a_rebase_not_started_here_is_its_own_step` | 1 |
| Every public write method wrapped or listed | `every_public_write_method_is_a_step_or_listed` | 1 |
| Undo command templates vs log | `undo_operations_run_their_templates` | 3 |
| Interface items | Task 6 and Task 7 tests | 6 · 7 |
| Bench gates | `crates/core/benches/undo.rs` | 4 |
| Carried fix C11 | `a_branch_whose_upstream_is_a_local_branch_counts_as_configured` | 1 |

---

## File Structure

```
crates/core/src/steps/mod.rs        Step types sent to the interface, Timeline, constants        (T1)
crates/core/src/steps/spec.rs       StepSpec, StepArgs, titles, STEPS/NOT_A_STEP lists            (T1)
crates/core/src/steps/scope.rs      task-local StepScope that tags log entries                   (T1)
crates/core/src/steps/record.rs     Record, HeadRecord, Recorded, UndoStore, record orchestration (T1)
crates/core/src/steps/wrap.rs       RepoWriter::step / step_cancellable, filing, state machine   (T1)
crates/core/src/steps/engine.rs     Action, Planned, Refusal, planner dispatch, executor,
                                    undo_plan / undo_cover                                         (T1)
crates/core/src/steps/refs.rs       reference records, checks, planners                          (stub T1, body T3)
crates/core/src/steps/files.rs      index copies, raw content, checks, planners, cover           (stub T1, body T4)
crates/core/src/steps/mixed.rs      reset mixed/hard, apply/pop planners                         (stub T1, body T5)
crates/core/src/write/undo_ops.rs   RepoWriter::undo_run (a step of kind Undo)                    (T1)
crates/core/tests/steps.rs, undo_refs.rs, undo_files.rs, undo_mixed.rs                            (T1, T3, T4, T5)
crates/core/benches/undo.rs         three gates                                                   (T4)
src-tauri/src/commands/steps.rs     steps_list, undo_plan, undo_run, undo_cover                   (T2)
src/features/steps/{store.ts,words.ts,steps.test.ts}                                              (T2)
src/features/oplog/{OpLogPanel.tsx,timeline.ts,StepRow.tsx}, status/{StatusBar.tsx,receipt.ts}    (T6)
src/features/undo/{shortcut.ts,UndoDialog.tsx,undo.test.tsx}, actions/undoAction.ts               (T7)
docs/smoke/milestone-8.md, README.md                                                              (T7)
```

---

### Task 1: Core steps and the undo engine

About 1,500 lines with tests. Every public write method becomes a step; nothing can be undone yet (every planner is a stub that answers "not supported here"), but every state, the target, the log tags and the gc hold-off work.

**Files:**
- Create: `crates/core/src/steps/{mod.rs,spec.rs,scope.rs,record.rs,wrap.rs,engine.rs,refs.rs,files.rs,mixed.rs}`, `crates/core/src/write/undo_ops.rs`, `crates/core/tests/steps.rs`
- Modify: `crates/core/src/lib.rs` (`pub mod steps;` after `pub mod repo;`), `crates/core/src/write/mod.rs` (`mod undo_ops;` after `pub mod stash_ops;`), `queue.rs`, `runner.rs`, every `*_ops.rs` with a public write method, `preview.rs` (one `OPERATIONS` entry), `crates/core/src/oplog.rs`, `crates/core/src/read/status.rs` (`in_progress` becomes `pub(crate)`), `crates/core/src/read/refs.rs` (C11), `crates/core/tests/common/mod.rs`, `crates/core/tests/read_refs.rs` (one test), `src/ipc/bindings.ts` (generated), `src/features/oplog/oplog.test.tsx` and `src/features/status/status.test.tsx` (add `repo: null, step: null, main: false` to each `OpLogEntry` literal, nothing else)

**Interfaces:**
- Consumes: nothing new.
- Produces (Rust; `pub` = reachable from `memegit_core::steps`):

```rust
// steps/mod.rs — sent to the interface (Serialize + specta::Type, Clone, Debug, PartialEq)
pub enum StepKind { Stage, Unstage, StageLines, UnstageLines, Commit, Amend, BranchCreate, Switch,
  CheckoutDetached, BranchRename, BranchDelete, Merge, Pull, Rebase, CherryPick, Revert, ResetSoft,
  ResetMixed, ResetHard, Discard, StashSave, StashApply, StashPop, StashDrop, TakeOurs, TakeTheirs,
  MarkResolved, Continue, Skip, Abort, Fetch, Push, Undo }
pub enum CannotUndo { LeftThisMachine, NothingToUndo, UndoOfUndo, PartOfFinished(OpKind), Aborted(OpKind),
  EndedBy { title: String }, MadeDuringOperation(OpKind), NotStartedHere(OpKind),
  TooLarge { megabytes: u32 }, UncommittedChanges, DataGone, NotSupported, NoCopy }
pub enum UndoState { CanBeUndone, Undone, PartlyUndone, InProgress(OpKind), Cannot(CannotUndo) }
pub enum Wait { StepAbove, Push, Operation(OpKind) }
pub enum Block { Push, Operation(OpKind) }
pub enum UndoTarget {
  Step { number: u32, title: String, finish: bool, first_command: Option<String> },
  Blocked { number: u32, block: Block },
  Nothing { older: bool },
}
pub struct StepInfo {
  pub number: u32, pub kind: StepKind, pub title: String,
  #[specta(type = i32)] pub started_ms: i64,
  pub duration_ms: u32,             // sum of the wall time of every call in the step
  pub ok: bool,                     // the last call in the step succeeded
  pub main_entry: Option<u32>,      // seq of the main command
  pub main_command: Option<String>, // its command text, as logged
  pub main_exit_code: Option<i32>,
  pub undo: UndoState,
  pub waiting: Option<Wait>,
}
pub struct StepList { pub steps: Vec<StepInfo> /* newest first */, pub target: UndoTarget }
pub struct UndoLine { pub text: String, pub paths: Vec<String> }
pub struct UndoPlan { pub step: Option<u32>, pub title: Option<String> /* "Undo: …" | "Finish undo: …" */,
  pub lines: Vec<UndoLine>, pub commands: Vec<String>, pub refusal: Option<String> }
pub struct UndoDone { pub title: String /* the undone step's title */, pub commit_message: Option<String> }
#[derive(Deserialize, specta::Type, Clone, PartialEq)] pub enum CoverRequest { Discard { paths: Vec<String> }, ResetHard { oid: String }, References }
pub struct Cover { pub undoable: bool, pub reason: Option<CannotUndo> }
pub const MAX_STEPS: usize = 30; pub const MAX_COPY_BYTES: u64 = 256 * 1024 * 1024; pub const UNDO_DIR: &str = "memegit/undo";

// RepoWriter (impl blocks in steps/wrap.rs, steps/engine.rs, write/undo_ops.rs)
pub fn steps(&self) -> StepList;
pub fn on_steps_changed(&self, listener: impl Fn() + Send + Sync + 'static);   // set once; later calls ignored
pub async fn undo_plan(&self) -> Result<UndoPlan>;                              // no write turn; changes nothing
pub async fn undo_run(&self, step: u32) -> Result<UndoDone>;                   // a step of kind Undo
pub async fn undo_cover(&self, request: CoverRequest) -> Result<Cover>;
#[doc(hidden)] pub fn set_copy_limit(&self, bytes: u64);                        // tests: inject a small limit
#[doc(hidden)] pub fn last_record_cost(&self) -> Option<std::time::Duration>;   // bench: before+after record time of the newest step
pub(crate) async fn step<T>(&self, spec: StepSpec, body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>) -> Result<T>;
pub(crate) async fn step_cancellable<T>(&self, spec: StepSpec, cancel: &CancelToken, body: impl AsyncFnOnce(&WriteTurn<'_>) -> Result<T>) -> Result<T>;
// WriteTurn
pub(crate) async fn log_line(&self, words: &str, exit_code: Option<i32>, output: &str, action: bool) -> u64;  // tagged with the current step; only a line with action == true may claim the main command under FirstAction

// steps/spec.rs
pub(crate) struct StepSpec { pub kind: StepKind, pub args: StepArgs }
pub(crate) enum StepArgs { None, Paths(Vec<String>), Path(String), Message(String),
  Create { name: String, start: String, checkout: bool }, Switch { name: String }, Commit(String),
  Rename { old: String, new: String }, Delete { name: String, force: bool }, Rev(String),
  Reset { oid: String }, Stash { index: u32, oid: String }, Undo { step: u32, finish: bool } }
pub(crate) fn title(spec: &StepSpec, head: &HeadRecord, op: Option<OpKind>, undone: Option<&str>) -> String;
pub(crate) const STEPS: &[(&str, &[StepKind])];          // method name → kinds it files
pub(crate) const NOT_A_STEP: &[&str] = &["push_target", "file_write"];
pub(crate) const FREE_FUNCTIONS: &[&str] = &["clone", "clone_with_start"];  // no repository: never steps

// steps/record.rs
pub(crate) enum HeadRecord { Branch { name: String, id: ObjectId }, Unborn(String), Detached(ObjectId) }
pub(crate) struct Record { pub head: HeadRecord, pub in_progress: Option<OpKind>,
  pub refs: refs::RefsRecord, pub files: files::FilesRecord }
pub(crate) struct Recorded<R> { pub record: R, pub cannot: Option<CannotUndo>, pub holds_gc: bool }
pub(crate) struct UndoStore { /* dir, copy limit */ }
impl UndoStore { pub fn dir(&self) -> &Path; pub fn limit(&self) -> u64;
  pub fn ensure(&self) -> Result<()>;                 /* creates <dir>; called by the wrapper before files::record_before */
  pub fn promised(&self) -> Option<CoverRequest>;     /* the request undo_cover last answered undoable for, until the next step or refusal */
  pub fn copy_path(&self, step: u32, phase: &str) -> PathBuf; /* <dir>/<step>-<phase>.index */ }

// steps/engine.rs
pub(crate) type Check = Box<dyn Fn(&Repo) -> std::result::Result<(), Refusal> + Send + Sync>;
pub(crate) type Guard = std::sync::Arc<dyn Fn(&Repo) -> Result<Check> + Send + Sync>;
pub(crate) enum ActionRun {
  Git { key: PreviewKey, args: Vec<String>, stdin: Option<Vec<u8>>, literal: bool },
  InProcess { words: String, work: std::sync::Arc<dyn Fn(&Repo) -> Result<String> + Send + Sync> },
}
pub(crate) struct Action { pub run: ActionRun, pub check: Check, pub guard: Guard }
impl Action { pub fn shown(&self) -> String; }   // Git: "git " + display_command(args); InProcess: words
pub(crate) enum Refusal { Moved(String), Cannot(CannotUndo), Failed(CoreError) }
pub(crate) struct Planned { pub lines: Vec<UndoLine>, pub actions: Vec<Action>,
  pub notes: Vec<String>, pub commit_message: Option<String> }
pub(crate) struct PlanCtx<'a> { pub repo: &'a Repo, pub number: u32, pub spec: &'a StepSpec,
  pub title: &'a str, pub before: &'a Record, pub after: &'a Record }
pub(crate) type Planner = fn(&PlanCtx<'_>) -> std::result::Result<Planned, Refusal>;
pub(crate) fn planner(kind: StepKind) -> Option<Planner>;
#[doc(hidden)] pub fn kinds_with_a_planner() -> Vec<StepKind>;   // memegit_core::steps::kinds_with_a_planner, for tests/steps.rs
pub(crate) fn cut_list(paths: &[String]) -> String;   // "a, b, c, d, e and 12 more"

// Stub signatures in refs.rs / files.rs / mixed.rs (bodies replaced by Tasks 3, 4, 5):
// refs.rs
#[derive(Default, Debug)] pub(crate) struct RefsRecord {}
pub(crate) fn record(spec: &StepSpec, head: &HeadRecord, repo: &Repo) -> Result<Recorded<RefsRecord>>;   // stub: Default, None, false
pub(crate) fn changed(before: &RefsRecord, after: &RefsRecord) -> bool;                                    // stub: false
pub(crate) fn plan(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal>;                           // stub: Err(Refusal::Cannot(CannotUndo::NotSupported))
// files.rs
#[derive(Default, Debug)] pub(crate) struct FilesRecord {}
pub(crate) fn record_before(spec: &StepSpec, number: u32, repo: &Repo, store: &UndoStore) -> Result<Recorded<FilesRecord>>;
pub(crate) fn record_after(spec: &StepSpec, number: u32, before: &FilesRecord, repo: &Repo, store: &UndoStore) -> Result<FilesRecord>;
pub(crate) fn changed(before: &FilesRecord, after: &FilesRecord) -> bool;
pub(crate) fn cover(request: &CoverRequest, repo: &Repo, limit: u64) -> Result<Cover>;   // stub: undoable true, reason None
pub(crate) fn plan(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal>;
// mixed.rs
pub(crate) fn plan(ctx: &PlanCtx<'_>) -> std::result::Result<Planned, Refusal>;

// oplog.rs
pub struct OpLogEntry { /* existing fields */ pub repo: Option<u32>, pub step: Option<u32>, pub main: bool }
#[derive(Default, Clone, Copy)] pub(crate) struct EntryTag { pub repo: Option<u32>, pub step: Option<u32>, pub main: bool }
pub(crate) fn record(&self, command: &str, started_ms: i64, duration_ms: u32, exit_code: Option<i32>, output: &str, tag: EntryTag) -> u64;
// runner.rs
pub struct GitCmd { /* existing */ pub hold_gc: bool }   // GitCmd::new sets false
pub(crate) fn display_command(args: &[String]) -> String;   // was private
```

  TypeScript, generated: `OpLogEntry` gains `repo: number | null; step: number | null; main: boolean`. (The step types reach the bindings in Task 2.)

**Decisions:**
- `planner(kind)`: `Commit | Amend | ResetSoft | BranchCreate | Switch | CheckoutDetached | BranchRename | BranchDelete | Merge | Pull | Rebase | CherryPick | Revert | StashSave | StashDrop` → `refs::plan`; `Stage | Unstage | StageLines | UnstageLines | Discard | TakeOurs | TakeTheirs | MarkResolved` → `files::plan`; `ResetMixed | ResetHard | StashApply | StashPop` → `mixed::plan`; `Fetch | Push | Undo | Continue | Skip | Abort` → `None`.
- Plan decision: steps live in the `RepoWriter` (a new field `steps: Steps` holding the `Timeline` behind a `std::sync::Mutex`, the `UndoStore`, the listener and the last record cost), because the writer already exists exactly once per open tab and is dropped when the tab closes (C3). `RepoWriter::new` empties `<git dir>/memegit/undo/` (creating nothing; the folder is created at the first step) and `Drop for RepoWriter` empties it again; errors there are ignored.
- The wrapper, in order: take the turn (`turn()` or `turn_cancellable(cancel)`); read `HeadRecord` and `in_progress(git_dir)`; if an open step exists and its operation `k` is no longer in progress (it ended outside the app), close it as `Cannot(EndedBy { title: "another program" })`; if the call is `Continue`/`Skip`/`Abort` and an open step still exists, it joins that step (its log tag is the open step's number; no new step); detect sparse checkout (`core.sparseCheckout` true) or split index (`core.splitIndex` true, or a `sharedindex.*` file in the git dir); on the blocking pool run `UndoStore::ensure()` (creates `<git dir>/memegit/undo/`; a failure is a failed before-record), `refs::record` and `files::record_before` (all three skipped for `Fetch`, `Push`, `Undo`, `Continue`, `Skip`, `Abort`); run the body inside `scope::with(StepScope{…}, …)`; then the after records the same way (a joined call re-takes the open step's after record with the open step's spec, adds its duration, and closes the step per the state table when nothing is in progress any more); file the step and apply the state table; drop steps over the limit; notify the listener outside every lock. A failing before-record (an I/O failure in `.git`, rare) is handled by kind. Controller's ruling: for the kinds whose confirmation consults `undo_cover` and may have promised undo (`Discard`, `ResetHard`, `BranchDelete`, `StashDrop`) the write is refused with `memegit could not keep what undo needs, so nothing was changed.` (`ErrorKind::Io`, the cause in `detail`) and no step is filed; for every other kind the write goes ahead and the step is filed as `Cannot(NoCopy)`: undo must never stand in the way of staging or committing. Tests (Task 1, with `<git dir>/memegit/undo` replaced by a file so that the store cannot write): `a_failed_before_record_refuses_a_discard_and_changes_nothing`, `a_failed_before_record_lets_a_stage_go_ahead_and_the_step_cannot_be_undone`.
- Main command: the `StepScope` carries a rule, `Keys(&'static [PreviewKey])` (the method's `preview::OPERATIONS` list) or `FirstAction` (kind `Undo`: the first entry recorded through an undo action, Git or in-process). `GitRunner::run` asks the scope for the tag: `repo` from `PromptContext.asker` (`Repository { id }` → `Some(id)`, `Clone` → `None`), `step` from the scope, `main` true for the first entry of the step that matches the rule (an `AtomicBool` claims it). The login-shell pseudo-entry gets `EntryTag::default()`.
- Gc hold-off: `Timeline::holds_gc()` is true while a kept step with `holds_gc` is `CanBeUndone` or `PartlyUndone`. `WriteTurn::run_as` sets `cmd.hold_gc` from it. `child_env` with `hold_gc`: reads `GIT_CONFIG_COUNT` from the base environment (`n`, 0 when unset or not a number), appends `GIT_CONFIG_KEY_n=gc.auto`, `GIT_CONFIG_VALUE_n=0`, `GIT_CONFIG_KEY_{n+1}=maintenance.auto`, `GIT_CONFIG_VALUE_{n+1}=false`, and sets `GIT_CONFIG_COUNT=n+2`; the displayed command does not change. When a step with `holds_gc` is filed, the wrapper logs the line `memegit keeps Git's automatic gc off in this repository while this step can be undone` in that step.
- Executor (`undo_run`, inside the `Undo` step's turn): (1) the target must be `Step { number: step }`, else refuse `The newest step changed. Press ⌘Z again.`; (2) generic checks (HEAD, operation, sparse/split); (3) actions = the step's kept remaining actions when `PartlyUndone`, else `planner(kind)(ctx)`; `None` planner → `Cannot be undone: not supported here.`; (4) run every action's `check` in order on the blocking pool; the first `Refusal::Moved(m)` refuses with `m` (`ErrorKind::GitFailed`), `Refusal::Cannot(DataGone)` sets the state and refuses with the data-gone sentence; (5) if `notes` is not empty, `log_line("memegit notes the saved data this undo uses", Some(0), notes.join("\n"), false)`; (6) run actions in order: `Git` through `turn.run` (`literal` adds `GIT_LITERAL_PATHSPECS=1`), `InProcess` on the blocking pool then `log_line(words, Some(0)|None, output, true)`; (7) on the first failure after at least one action ran: state `PartlyUndone`, keep the remaining actions (the failed one included) with each `check` replaced by `(guard)(repo)?` captured now, and return the half-way error; before any ran: state unchanged, return the error; (8) all done: `Undone`, `UndoDone { title, commit_message }`.
- `undo_plan` (no turn): same target, generic checks and planner, then each action's check; answers `UndoPlan` with `refusal: Some(..)` instead of an error for every refusal and for no target or a blocked target (strings in the reference section); `commands` = `actions.iter().map(Action::shown)`. `StepList.target`'s `first_command` = the target's first action shown, from the planner without running checks, `None` on any refusal.
- `undo_cover`: `References` and the others first answer `MadeDuringOperation(k)` when an operation is in progress, `NotSupported` for sparse/split; then `Discard` and `ResetHard` go to `files::cover`, `References` answers undoable.
- Pre-flight amendments (binding, 2026-12-22):
  - Dead code: items that only later planners construct or call (`ActionRun`'s variants, `Planned`, `Refusal::Moved`, `UndoStore::copy_path`, `UndoStore::promised`, `cut_list`) carry `#[allow(dead_code)] // used by Tasks 3–5`; `allow`, never `expect`; unused stub parameters get a leading `_`.
  - The three stub modules are declared `#[doc(hidden)] pub mod refs; #[doc(hidden)] pub mod files; #[doc(hidden)] pub mod mixed;` so that a later task can expose one `#[doc(hidden)] pub fn` to its integration tests without editing `mod.rs`.
  - `stash_ops::stash_ids`, `branch_ops::local_name_for_remote` and `conflict_ops::save_file` become `pub(crate)` with no change of behaviour (Tasks 3 and 4 reuse them).
  - Redaction: every `Action::shown()` text that leaves the core (`UndoPlan.commands`, `UndoTarget::Step.first_command`) passes through the writer's `redact` first, as the log does.
  - An operation that ended outside the app: see the state table's three `another program` rows. A joined call is one whose open step's operation is in progress at the call's start. Test `a_stopped_rebase_finished_outside_the_app_cannot_be_undone` (rebase stopped through the writer, finished with `TestRepo::git` plus one more commit there; `op_continue()` fails; step 1 `Cannot(EndedBy { title: "another program" })`; the `Continue` call is a step of its own; `undo_plan()` does not name step 1).
  - Promise: `undo_cover` remembers its request in the `UndoStore` when it answers `undoable: true` (forgets it when it answers `false`); the wrapper forgets it when a step is filed or a write is refused, and only after `files::record_before` has run. Task 4's recorder reads it through `UndoStore::promised()`.
  - `every_kind_has_a_planner_or_a_reason` (moved here from Task 5): for every `StepKind`, `planner(kind)` is `Some` exactly for the kinds the kinds table gives an undo; through `kinds_with_a_planner()`.
- Carried fix C11 (`read/refs.rs`): `upstream_configured` = the repository's configuration has both `branch.<name>.remote` and `branch.<name>.merge` (so `remote = .` counts); `upstream`, `ahead`, `behind` unchanged.

- [ ] **Step 1: Add the test helpers** to `crates/core/tests/common/mod.rs`:

```rust
/// Everything an undo must put back, for "compare everything again".
#[derive(Debug, PartialEq, Eq)]
pub struct RepoState {
    pub head: String,                       // `git symbolic-ref -q HEAD`, else `git rev-parse HEAD`, else "unborn"
    pub refs: Vec<String>,                  // `git for-each-ref --format=%(refname) %(objectname)`
    pub stash: Vec<String>,                 // `git reflog show --format=%H refs/stash` when refs/stash exists
    pub branch_config: Vec<String>,         // `git config --local --get-regexp ^branch\.` lines, or empty
    pub index: Vec<String>,                 // `git ls-files -s -z` entries
    pub files: std::collections::BTreeMap<String, (char, bool, Vec<u8>)>, // every path under the working tree except `.git`, ignored included: ('f' file | 'l' link text), executable bit, bytes
}
impl TestRepo { pub fn state(&self) -> RepoState; }
/// The target's number from `writer.steps()`, then `writer.undo_run(number)`; panics when there is no `UndoTarget::Step`.
pub async fn undo_newest(writer: &RepoWriter) -> memegit_core::Result<memegit_core::steps::UndoDone>;
/// `writer.steps().steps[0]` (the newest step).
pub fn newest(writer: &RepoWriter) -> memegit_core::steps::StepInfo;
```

- [ ] **Step 2: Write the failing tests** in `crates/core/tests/steps.rs` (real repositories through `TestRepo`; writers through `TestRepo::writer()`):
  - `every_public_write_method_is_a_step_or_listed`: as `every_public_write_method_is_listed` in `tests/preview.rs`, collects every `pub async fn` name in `src/write/*.rs` (skipping `queue.rs`, `runner.rs`, `env.rs`); asserts the set equals `STEPS` names ∪ `NOT_A_STEP` ∪ `FREE_FUNCTIONS` (expose them through `#[doc(hidden)] pub fn step_lists() -> (Vec<&'static str>, …)` in `steps/spec.rs`); for every `STEPS` name, the method's text from `pub async fn <name>` to the first line that is exactly `    }` contains `self.step(` or `self.step_cancellable(`. Failure message: `"<name> is a public write method but not a step: wrap it in self.step or list it in NOT_A_STEP"`.
  - `titles_follow_the_design_table` (unit test in `spec.rs`): one `assert_eq!` per row of the kinds table, e.g. `Stage src/a.ts`, `Stage 3 files`, `Discard dir/`, `Stage lines in src/a.ts`, `Commit: fix typo` (message `"\n\nfix typo\r\nbody"`), `Amend: fix typo`, `Create branch feat`, `Switch to origin/x`, `Check out a1b2c3d`, `Rename feat to feature`, `Delete branch feat`, `Merge feat into main` (rev `refs/heads/feat`), `Merge origin/x into HEAD` (detached), `Pull main`, `Rebase main onto feat`, `Cherry-pick a1b2c3d`, `Revert a1b2c3d`, `Reset main to a1b2c3d (soft)` / `(mixed)` / `(hard)`, `Stash changes`, `Apply stash`, `Pop stash`, `Drop stash`, `Take ours: src/a.ts`, `Take theirs: src/a.ts`, `Mark resolved: src/a.ts`, `Continue the rebase`, `Skip this commit of the cherry-pick`, `Abort the merge`, `Fetch`, `Push main`, `Undo: Discard 3 files`, `Finish undo: Discard 3 files`.
  - `log_entries_carry_their_repository_step_and_main_command`: `branch_create("feat","main",false)` then `stage(["a.txt"])`; the `check-ref-format` entry has `repo == Some(1)`, `step == Some(1)`, `main == false`; the `git branch --end-of-options feat main` entry `main == true`; the `git add …` entry `step == Some(2)`, `main == true`; `newest(&writer).main_command` equals that entry's command; `push_target` entries have `repo == Some(1)`, `step == None`.
  - `the_timeline_keeps_the_newest_30_steps`: 31 stage steps (alternating content) → `steps().steps.len() == 30`, numbers 31 down to 2, target `Step { number: 31, .. }`; on another writer, 31 `fetch` steps in a repository without remotes → every kept step `Cannot(NothingToUndo)`, target `Nothing { older: true }`, and `undo_plan().refusal == Some("Nothing to undo in this repository: older steps are not kept (only the newest 30).")`.
  - `an_operation_that_stops_is_one_open_step_until_continued`: rebase that conflicts (`writer.rebase`) → step 1 `InProgress(Rebase)`, target `Blocked { number: 1, block: Operation(Rebase) }`; `conflict_take` → step 2 `CanBeUndone`, target `Step { number: 2 }`; `conflict_mark_resolved` → step 3; `op_continue` → no new step; the continue entries have `step == Some(1)`; step 1 `CanBeUndone`, steps 2 and 3 `Cannot(PartOfFinished(Rebase))`; step 1's `duration_ms` ≥ the continue entry's duration.
  - `an_aborted_operation_leaves_nothing_to_undo`: merge that conflicts, `conflict_take`, `op_abort` → step 1 `Cannot(Aborted(Merge))`, step 2 `Cannot(Aborted(Merge))`.
  - `writes_while_stopped_cannot_be_undone_and_a_commit_ends_a_merge_as_finished`: merge conflict, `conflict_mark_resolved` (step 2 `CanBeUndone`), `stage` (step 3 `CanBeUndone`), `commit("merge")` → step 4 `Cannot(MadeDuringOperation(Merge))`, step 1 `CanBeUndone`, steps 2 and 3 `Cannot(PartOfFinished(Merge))`; `branch_create("x","main",false)` while a second merge is stopped → `Cannot(MadeDuringOperation(Merge))`.
  - `a_reset_during_a_merge_ends_it_as_cannot_be_undone`: merge conflict, `reset(head, Hard)` → step 2 `Cannot(MadeDuringOperation(Merge))`, step 1 `Cannot(EndedBy { title: "Reset main to <short> (hard)" })`.
  - `continue_for_a_rebase_not_started_here_is_its_own_step`: rebase stopped by `TestRepo::try_git`, resolved by `TestRepo::git(["add", …])`, `writer.op_continue()` → step 1 kind `Continue`, title `Continue the rebase`, `Cannot(NotStartedHere(Rebase))`.
  - `undo_refuses_while_an_operation_started_elsewhere_is_in_progress`: `stage` (step 1), then a merge stopped by `try_git`; `undo_plan().refusal == Some("A merge is in progress. Abort it to go back to where it started, or finish it.")`.
  - `cmd_z_target_stops_at_a_push`: `TestRepo::new_bare` + `clone_from`; commit through `TestRepo::commit`, `stage`, `push`, `stage` → target `Step { number: 3 }`; after a fresh writer does `stage`, `push` → target `Blocked { block: Push }`, the earlier stage has `waiting == Some(Wait::Push)`; `undo_plan().refusal == Some("Everything before the push is published; undo stops here.")`.
  - `fetch_and_failed_steps_have_nothing_to_undo`: `fetch` → `Cannot(NothingToUndo)`; `merge("nope")` (refused in the turn) → `ok == false`, `Cannot(NothingToUndo)`.
  - `steps_in_a_sparse_checkout_or_split_index_cannot_be_undone`: one repo with `git sparse-checkout set dir`, one with `git config core.splitIndex true` + `git update-index --split-index`; a `stage` step in each is `Cannot(NotSupported)`; `undo_cover(Discard{["a.txt"]})` answers `Cover { undoable: false, reason: Some(NotSupported) }`.
  - `held_gc_reaches_git_through_the_environment` (unit test in `runner.rs`): `child_env` with `hold_gc` and a base holding `GIT_CONFIG_COUNT=1`, `GIT_CONFIG_KEY_0=user.name`, `GIT_CONFIG_VALUE_0=x` → keeps key 0, adds keys 1 and 2 (`gc.auto`=`0`, `maintenance.auto`=`false`), count `3`; a `GitCmd` with `hold_gc` running `git config --get gc.auto` through `GitRunner::run` prints `0`, and its logged command is `git config --get gc.auto`.
  - `the_undo_folder_is_emptied_when_a_writer_starts_and_ends`: put a file in `<git dir>/memegit/undo/`; `TestRepo::writer()` → the folder is empty; write a file again; drop the writer → empty.
  - `undo_plan_with_no_step_says_nothing_to_undo`: fresh writer → `UndoPlan { step: None, title: None, lines: [], commands: [], refusal: Some("Nothing to undo in this repository.") }`.
  - `undo_run_refuses_a_step_that_is_not_the_target`: `stage` (step 1) → `undo_run(2)` fails with `The newest step changed. Press ⌘Z again.`; step 1 stays `CanBeUndone`; the `Undo` step filed for the refused call is `Cannot(UndoOfUndo)` and is not the target. (No Task 1 test may depend on a stub planner's answer: Tasks 3–5 replace them.)
  - `the_listener_hears_every_change`: count calls of `on_steps_changed` across `stage` (1), a merge conflict + `op_continue` (≥2).
  And in `crates/core/tests/read_refs.rs`: `a_branch_whose_upstream_is_a_local_branch_counts_as_configured`: `git branch feat` then `git branch --set-upstream-to=main feat` → `feat.upstream_configured == true`; a branch with only `branch.x.remote` set → `false`.
- [ ] **Step 3: Run** `source "$HOME/.cargo/env" && cargo test -p memegit-core --test steps --test read_refs` — expected FAIL (module `steps` missing).
- [ ] **Step 4: Implement** the files above. Each public write method keeps its argument checks that need no turn, then becomes `self.step(StepSpec { kind, args }, async |turn| { …today's body using turn… }).await` (`fetch`, `pull`, `push` use `step_cancellable`); `stage` uses `turn.run` instead of `self.run`; `undo_run` lives in `write/undo_ops.rs` as `self.step(StepSpec { kind: StepKind::Undo, args: StepArgs::Undo { step, finish } }, async |turn| engine::run(self, turn, step).await)`. Add `("undo_run", &[])` to `preview::OPERATIONS` after `stash_drop`. If the async-closure form fights the borrow checker, keep the wrapper and pass a private `async fn <name>_in(turn: &WriteTurn<'_>, …)` instead; the test only needs `self.step(` in the body. Run `npm run bindings`; add `repo: null, step: null, main: false` to every `OpLogEntry` literal in `oplog.test.tsx` and `status.test.tsx`.
- [ ] **Step 5: Run** `source "$HOME/.cargo/env" && cargo test -p memegit-core` — PASS (every existing test included: no write's behaviour changed).
- [ ] **Step 6: Run** `npm run check` — exit 0.
- [ ] **Step 7: Commit** `feat(core): every write is a step in a per-repository timeline, with log entries tagged by repository and step`.

---

### Task 2: Bridge and steps store

About 500 lines. Built with Tasks 3 and 4.

**Files:**
- Create: `src-tauri/src/commands/steps.rs`, `src/features/steps/store.ts`, `src/features/steps/words.ts`, `src/features/steps/steps.test.ts`
- Modify: `src-tauri/src/commands/mod.rs` (`pub mod steps;`), `src-tauri/src/lib.rs` (register the four commands directly after `commands::misc::preview_templates`; register `events::StepsChanged` in `events::all` in alphabetical order; wire the listener next to `state.on_graph_progress(…)`), `src-tauri/src/events.rs`, `src-tauri/src/state.rs`, `src/test/bindings.ts`, `src/ipc/bindings.ts` (generated), and every test file that builds its own stand-in for the bindings instead of using `src/test/bindings.ts` (at least `src/App.test.tsx`, `src/features/tabs/tabs.test.tsx`, `src/features/terminal/terminal.test.tsx`, `src/features/terminal/join.test.tsx`, `src/features/remotes/remotes.test.tsx`, `src/features/commit/CommitDetails.test.tsx`, `src/features/changes/changes.test.tsx`, `src/features/refs/menus.test.tsx`; check every file that mocks `ipc/bindings`): data only, each gains `commands.stepsList` (answers `{ steps: [], target: { Nothing: { older: false } } }`), `commands.undoPlan`, `commands.undoRun`, `commands.undoCover` (answers `{ undoable: true, reason: null }`) and `events.stepsChanged` (a `listen` that never fires and answers an unlisten function), so that Tasks 6 and 7, built at the same time, do not both have to touch them

**Interfaces:**
- Consumes (Task 1): `RepoWriter::{steps, on_steps_changed, undo_plan, undo_run, undo_cover}`, the types in `memegit_core::steps`.
- Produces:

```rust
// src-tauri/src/events.rs
/// Repository `id`'s timeline changed: re-read it with `steps_list`.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)] pub struct StepsChanged { pub id: RepoId }
// src-tauri/src/state.rs
pub fn on_steps_changed(&self, listener: impl Fn(RepoId) + Send + Sync + 'static);  // first call only; every writer made by `writer()` gets `move || listener(id)`
// src-tauri/src/commands/steps.rs (each `#[tauri::command]`, as the existing commands)
pub async fn steps_list(state: State<'_, AppState>, id: RepoId) -> Result<StepList, CoreError>;
pub async fn undo_plan(state: State<'_, AppState>, id: RepoId) -> Result<UndoPlan, CoreError>;
pub async fn undo_run(app: AppHandle, state: State<'_, AppState>, id: RepoId, step: u32, op_id: Option<String>) -> Result<UndoDone, CoreError>;  // run_as_op, then repo_changed(ALL) success or not
pub async fn undo_cover(state: State<'_, AppState>, id: RepoId, request: CoverRequest) -> Result<Cover, CoreError>;
```

```ts
// src/features/steps/store.ts — one store; listens to events.stepsChanged on first use
export function useSteps(repoId: RepoId | null): StepList | null;   // reads stepsList(repoId) when not held; re-reads on StepsChanged for that id; keeps only the newest answer
export function stepsOf(repoId: RepoId): StepList | null;           // what is held now, no request (palette)
export function subscribeSteps(cb: () => void): () => void;
export function requestUndo(repoId: RepoId): void;                  // Cmd+Z, the panel's Undo button, the palette: ask the undo dialog to open
export function onUndoRequest(cb: (repoId: RepoId) => void): () => void;
// src/features/steps/words.ts
export function cannotText(reason: CannotUndo): string;
export function waitText(wait: Wait): string;
export function stateText(step: StepInfo): string;                  // what a timeline row says; "" for the target
export function targetLabel(target: UndoTarget): string | null;     // "Undo: <title>" | "Finish undo: <title>" | null
export function blockedText(target: UndoTarget): string | null;     // why Cmd+Z cannot act; null when target is a Step
export function coverText(reason: CannotUndo): string;              // the confirmation's reason
```

**Words** (`OP_NAME` from `src/features/conflicts/labels.ts`; titles through `oneLine`):
- `cannotText`: `left this machine` · `nothing to undo` · `an undo cannot be undone` · `part of the finished ${op}` · `aborted: nothing to undo` · `ended by ${title}` · `made while a ${op} was in progress` · `the ${op} was not started here` · `too large to keep a copy (${mb} MB)` · `there were uncommitted changes` · `the data is gone (Git removed it)` · `not supported here` · `memegit could not keep a copy` (`NoCopy`).
- `stateText`: `Undone` → `undone`; `PartlyUndone` → `partly undone`; `InProgress` → `in progress`; `Cannot(NothingToUndo)` → `nothing to undo`; `Cannot(Aborted)` → `aborted: nothing to undo`; `Cannot(EndedBy{title})` → `ended by ${title}: cannot be undone`; other `Cannot(r)` → `cannot be undone: ${cannotText(r)}`; `CanBeUndone` with `waiting` → `waitText`; the target → `""`.
- `waitText`: `undo the step above first` · `everything before the push is published; undo stops here` · `finish or abort the ${op} first`.
- Pre-flight amendments (binding, 2026-12-22): `stateText` for `CanBeUndone` is `waitText(step.waiting)` when the step waits and `""` when it does not (that step is the target); `PartlyUndone` is `partly undone` always. If the generated bindings name a step type `X_Serialize` (as `Refs_Serialize` today), `src/features/steps/store.ts` exports it under the plain name (`StepList`, `StepInfo`, `UndoTarget`, `UndoPlan`, `UndoDone`, `Cover`, `CoverRequest`) and Tasks 6 and 7 import from there.
- From Task 1 as built: `steps_list` calls `RepoWriter::steps()` through `tauri::async_runtime::spawn_blocking` (it runs the target's planner synchronously). The refusal sentences of `undo_plan` and `undo_run` come from the core (`engine::cannot_sentence`); the interface shows them as given and composes no second wording for a refusal.
- `blockedText`: the core's strings for no step (both forms), push and open operation (reference section), verbatim.
- `coverText`: `TooLarge` → `the changes are too large to keep a copy (${mb} MB)`; `MadeDuringOperation(k)` → `a ${op} is in progress`; `NotSupported` → `undo is not supported in a repository with a sparse checkout or a split index`; any other → `cannotText`.

- [ ] **Step 1: Write the failing Rust test** in `src-tauri/src/state.rs` tests: `a_writer_tells_the_steps_listener_its_tab`: `on_steps_changed` collecting ids; open a `TestRepo`-like temp repository as the existing state tests do; `writer(id).stage(["a.txt"])` → collected `[id]`.
- [ ] **Step 2: Write the failing interface tests** in `src/features/steps/steps.test.ts` (mock bindings with `src/test/bindings.ts`):

```ts
test("useSteps reads once, re-reads on StepsChanged for its repository, and keeps the newest answer")
  // stepsList resolves A then B for id 1; emit("stepsChanged", { id: 2 }) → no re-read; { id: 1 } → re-read; an older answer arriving last is dropped
test("stepsOf answers what is held without asking the core")
test("requestUndo reaches every subscriber with the repository")
test("state words for every state")
  // { undo: { Cannot: { EndedBy: { title: "Reset main to a1b2c3d (hard)" } } } } → "ended by Reset main to a1b2c3d (hard): cannot be undone"
  // { undo: "CanBeUndone", waiting: "Push" } → "everything before the push is published; undo stops here"
  // { undo: { Cannot: { TooLarge: { megabytes: 312 } } } } → "cannot be undone: too large to keep a copy (312 MB)"
test("cover words")  // coverText({ MadeDuringOperation: "Rebase" }) === "a rebase is in progress"
test("target labels and blocked texts")
  // { Step: { number: 3, title: "Discard 3 files", finish: false, first_command: null } } → "Undo: Discard 3 files"; finish → "Finish undo: Discard 3 files"
  // { Nothing: { older: false } } → blockedText "Nothing to undo in this repository."
```
- [ ] **Step 3: Run** `npx vitest run src/features/steps` and `source "$HOME/.cargo/env" && cargo test -p memegit --lib a_writer_tells` — FAIL.
- [ ] **Step 4: Implement** the files; `src/test/bindings.ts` `resetBindings` gains `commands.stepsList.mockResolvedValue({ steps: [], target: { Nothing: { older: false } } })`, `commands.undoPlan.mockResolvedValue({ step: null, title: null, lines: [], commands: [], refusal: "Nothing to undo in this repository." })`, `commands.undoCover.mockResolvedValue({ undoable: true, reason: null })` (match the generated shapes; check them in `bindings.ts`). Run `npm run bindings`.
- [ ] **Step 5: Run** the two test commands — PASS; then `npm run check` — exit 0.
- [ ] **Step 6: Commit** `feat(ui): the bridge lists each repository's steps and answers undo plans; one steps store`.

---

### Task 3: Undo of reference steps

About 1,400 lines with tests. Built with Tasks 2 and 4; touches only `steps/refs.rs`, `write/preview.rs`, `tests/preview.rs`, `tests/undo_refs.rs`, `src/ipc/bindings.ts`.

**Files:**
- Modify: `crates/core/src/steps/refs.rs` (body), `crates/core/src/write/preview.rs`, `crates/core/tests/preview.rs`, `src/ipc/bindings.ts` (generated: `PreviewKey` gains nine names)
- Create: `crates/core/tests/undo_refs.rs`

**Interfaces:**
- Consumes (Task 1): `StepSpec`, `StepArgs`, `HeadRecord`, `Record`, `Recorded`, `PlanCtx`, `Planned`, `Action`, `ActionRun`, `Check`, `Guard`, `Refusal`, `UndoLine`, `CannotUndo`, `cut_list`; test helpers `TestRepo::state`, `undo_newest`, `newest`.
- Produces (keep the Task 1 stub signatures; add):

```rust
// steps/refs.rs
#[derive(Default, Debug)]
pub(crate) struct RefsRecord {
    pub refs: Vec<(String, Option<ObjectId>)>,        // full name → value (None: absent), the kind's references
    pub branch_config: Vec<(String, Option<String>)>, // BranchDelete: `branch.<name>.<var>` entries of the repository's config file, in file order
    pub stash: Vec<(ObjectId, String)>,               // stash kinds: entries newest first (commit, message)
}
impl RefsRecord { pub fn value(&self, full_name: &str) -> Option<ObjectId>; }
/// HEAD's branch (or detached HEAD) back from `after` to `before` with `update-ref` (`-d` when `before` is unborn); its check: the reference is at after. Reason `memegit: undo <title>`.
pub(crate) fn move_head_back(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal>;
/// `git reset --quiet --keep --end-of-options <before> --`; checks: HEAD's branch at after, nothing in the way (paths the move would create, untracked or ignored on disk).
pub(crate) fn reset_keep_back(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal>;
/// `git stash store --message=<message> <commit>`; check: `refs/stash` is at `expected` (None: absent); data exists.
pub(crate) fn stash_store(commit: ObjectId, message: &str, expected: Option<ObjectId>) -> Action;
/// "Moves main back to a1b2c3d." (or the first-commit / detached wording)
pub(crate) fn moved_line(ctx: &PlanCtx<'_>) -> UndoLine;
/// Refuses with the data-gone refusal unless every object is in the repository (commits with their trees; stash commits with their parents).
pub(crate) fn data_exists(repo: &Repo, ids: &[ObjectId]) -> std::result::Result<(), Refusal>;
```
  `PreviewKey` gains, after `MarkResolved` in declaration and `ALL` order: `UndoMoveBranch, UndoMoveDetached, UndoDeleteFirstCommit, UndoResetKeep, UndoSwitch, UndoSwitchDetach, UndoConfigAdd, UndoStashPop, UndoStashStore` (templates in the reference table; `ALL` becomes `[PreviewKey; 61]`, `templates_hold_every_key_once` asserts 61). `OPERATIONS`' `undo_run` entry lists those nine plus `BranchDeleteForce`, `BranchRename`, `BranchCreate`.

**Decisions:**
- Records per kind exactly as the kinds table: the current branch's full name from `HeadRecord`; `Switch` with a remote name records `refs/heads/<local>` (local name from `branch_ops::local_name_for_remote`, `pub(crate)` since Task 1; do not copy it); `Rebase` and `Pull` record every `refs/heads/*`; stash kinds record `refs/stash` and the list (ids from `stash_ops::stash_ids`, `pub(crate)` since Task 1, with each entry's message read beside it). The recorder also records for the kinds Task 5 undoes, whose rows say "records T3 + T4": `refs/heads/<b>` for `ResetMixed` and `ResetHard`, `refs/stash` and the list for `StashApply` and `StashPop`. For the kinds the published check covers it also records the upstream tip (below). In-process reads through `gix` only; no Git command.
- `holds_gc`: true for `StashDrop`, `StashPop`, `BranchDelete`, `ResetSoft`, `ResetMixed`, `ResetHard`, `Amend`, `Rebase`, `Pull`. Plan decision: those are the kinds whose undo needs a commit the step can leave reachable from no reference; the hold costs nothing but deferring Git's own housekeeping.
- Published (commit, amend, cherry-pick, revert, rebase, pull, a merge whose after-commit has two parents): the upstream is `branch.<b>.remote` + `.merge` (`.` → `refs/heads/<merge's branch>`, else `refs/remotes/<remote>/<branch>`); refuse `This is already on <short upstream name>.` when the upstream tip now reaches the after value and the upstream tip recorded when the step ended did not: then the step made a commit that has been published since. A step that only brought the branch up to its upstream (a fast-forward pull or merge, a rebase that rewrote nothing) ends with its after value already reachable from the upstream, so this check never refuses it (pre-flight amendment: the earlier merge-base wording refused every pull). No upstream or no tracking reference: no refusal.
- Nothing in the way: diff the current HEAD tree against the target tree (the before value, or the switch's before HEAD); for every path added or changed in the target, refuse if the path, or a proper prefix of it, exists on disk (no symlink followed) and is not in the index. Message per the reference section, paths through `cut_list`.
- Undo of a rebase/pull moves HEAD's branch with `reset --keep` and every other recorded branch whose before ≠ after with `move` actions (`update-ref -m <reason> refs/heads/<b> <before> <after>`), each checked at its after value; a branch the operation created (absent before) is left alone.
- Commit's `commit_message`: the full message of the after commit, read with `gix`.
- Stash save's paths check: tracked paths = the stash commit's diff against its first parent; each must have no staged or unstaged change now (in-process status); untracked paths = the third parent's tree (when present); each must be absent on disk. Changed → files refusal; present → in-the-way refusal.

- [ ] **Step 1: Write the failing preview test** in `crates/core/tests/preview.rs`: `undo_operations_run_their_templates` — does and undoes: a commit on a branch (UndoMoveBranch), a commit on a detached HEAD (UndoMoveDetached), the first commit (UndoDeleteFirstCommit), a merge (UndoResetKeep), a switch (UndoSwitch), a check out made while HEAD was already detached (UndoSwitchDetach), a delete of a branch with `description` set (BranchCreate, UndoConfigAdd), a stash save (UndoStashPop), a stash drop (UndoStashStore), a create (BranchDeleteForce), a rename (BranchRename); `assert_logged` each key; add the nine keys to `TESTED`.
- [ ] **Step 2: Write the failing tests** in `crates/core/tests/undo_refs.rs`. Pattern for every "undo_of" test: `let before = repo.state();` do the step through the writer; `undo_newest(&writer).await.unwrap();` `assert_eq!(repo.state(), before);` and `newest`'s state `Undone` is on that step number (the undo step is newest, `Cannot(UndoOfUndo)`). Pattern for every refusal test: `let moved = repo.state();` `assert_eq!(writer.undo_plan().await?.refusal.as_deref(), Some(<exact sentence>));` `undo_newest` errs with the same message; `assert_eq!(repo.state(), moved)`.
  - `undo_of_commit_puts_the_state_before_back_and_returns_its_message` (`UndoDone.commit_message == Some("fix typo\n\nbody\n")`; the index still holds the change)
  - `first_commit_undo_leaves_an_unborn_branch_and_the_index` (T4: HEAD `refs/heads/main` unborn, `git ls-files -s` unchanged)
  - `undo_of_amend_puts_the_amended_commit_back`
  - `undo_of_a_commit_on_a_detached_head_puts_head_back`
  - `undo_of_reset_soft_puts_the_branch_back`
  - `undo_of_create_branch_deletes_it` and `undo_of_create_and_switch_switches_back_then_deletes_it`
  - `undo_of_switch_switches_back_and_carries_local_changes` (a modified tracked file not touched by the switch stays modified)
  - `undo_of_a_switch_to_a_remote_branch_deletes_the_branch_it_created` (bare remote + clone; `branch_switch("origin/x")`; `branch.x.*` gone after)
  - `undo_of_check_out_returns_to_the_branch`
  - `undo_of_rename_renames_back` (with `branch.feat.description` set: the setting follows back)
  - `l13_delete_undo_restores_every_branch_setting` (`remote`, `merge`, `description` = `-starts with a dash`, `pushRemote`, `rebase` without value; after undo `git config --local --get-regexp ^branch\.feat\.` lists them as before the delete, except that the value-less `rebase` comes back as `branch.feat.rebase true`: compare the two listings with that one line normalised, not with `state()`; plan lines include `Its reflog is not brought back.`)
  - `undo_plan_hides_credentials_of_a_restored_branch_setting` (pre-flight amendment: `branch.feat.remote` = `https://user:secret@example.com/r.git`; delete `feat`; no entry of `undo_plan().commands` contains `secret`)
  - `undo_of_a_fast_forward_pull_is_not_refused_as_published` (pre-flight amendment: the branch is behind its upstream; `pull` fast-forwards; `undo_plan().refusal` is `None` and the undo puts the branch back)
  - `a_partly_undone_create_and_switch_can_be_finished` (review of Task 1: `branch_create("feat", "main", true)`; a `reference-transaction` hook that exits 1 when its input names `refs/heads/feat` makes `git branch -D` fail after the switch back; state `PartlyUndone`, HEAD on `main`; remove the hook; `undo_newest` finishes and `feat` is gone: finishing does not compare HEAD with the step's after-HEAD)
  - `a_rebase_that_stopped_and_was_continued_holds_gc_off` (review of Task 1: a rebase that stops on a conflict is filed `InProgress` with `holds_gc`; after take, mark resolved and `op_continue` the step is `CanBeUndone`, its log has the gc line, written by the continue and not when it stopped, and a commit through the writer runs with `gc.auto=0`, observed as in the `l5` test)
- Planners stay cheap (from Task 1 as built): `RepoWriter::steps()` runs the target's planner synchronously to fill `first_command` (Task 1 as built), so a planner body only reads what the two records already hold plus single reference or object lookups; anything that walks history, reads the whole index or touches many files belongs in the action's `check`.
  - `undo_of_a_fast_forward_merge_puts_the_branch_back` and `undo_of_a_merge_commit_puts_the_branch_back`
  - `undo_of_cherry_pick_and_of_revert_put_the_branch_back`
  - `undo_of_a_rebase_that_stopped_and_was_continued_puts_the_branch_back` (rebase conflict, take, mark resolved, continue → undo target is the rebase step; after undo the branch is at its before value)
  - `undo_of_pull_moves_the_branch_back_and_keeps_what_it_fetched` (`refs/remotes/origin/main` stays at the fetched value; lines include `What the pull fetched stays.`)
  - `l10_rebase_undo_moves_back_every_branch_it_moved` (`rebase.updateRefs=true`, stacked `part`; both back; `part` absent from `Also moves back:` paths only when unmoved)
  - `undo_of_stash_save_with_untracked_files_puts_them_back` (staged, unstaged and untracked changes back exactly; entry gone)
  - `stash_undo_keeps_an_edit_to_another_file` (T15)
  - `l11_stash_undo_refuses_when_an_untracked_path_of_the_stash_exists` (`Files Git does not track are where the undo would write: u. Move them away first.`)
  - `undo_of_drop_stash_brings_the_entry_back_as_the_newest`
  - `l1_commit_undo_refuses_after_head_moved_to_another_branch` (`git switch feat` in the terminal → `You are on feat now; this step was made on main.`; `feat` unchanged)
  - `commit_undo_refuses_when_the_branch_moved` (T17: `git update-ref refs/heads/main <other>` → `main has moved since this step (it was <short>, it is now <short>).`)
  - `undo_run_checks_again_and_refuses_what_moved_after_the_plan` (Review Focus 2: `undo_plan` has no refusal; then the terminal commits; `undo_run` refuses with the moved sentence and the state is the moved one)
  - `l2_merge_undo_refuses_when_an_ignored_file_is_in_the_way` (T3b: merge stops tracking `.env` and ignores it; person writes `.env`; refusal names `.env`; `.env` bytes unchanged)
  - `l2_switch_undo_refuses_when_an_ignored_file_is_in_the_way` (T13)
  - `commit_undo_refuses_when_the_commit_is_on_the_upstream` (`This is already on origin/main.`; also with a local upstream `remote = .`: `This is already on main.`)
  - `l5_old_stash_dropped_then_pruned_says_the_data_is_gone` (T11c: stash, drop through the writer, `git reflog expire --expire-unreachable=now --all` and `git gc --prune=now` in the terminal → refusal `Cannot be undone: the data is gone (Git removed it).`; the step's state becomes `Cannot(DataGone)`; the target moves to an older step)
  - `l5_automatic_gc_is_off_for_the_apps_commands_while_a_dropped_stash_can_be_undone` (a `pre-commit` hook writes `git config --get gc.auto; git config --get maintenance.auto` to `../gc.txt`; after a drop step a commit through the writer writes `0\nfalse`; the drop step's log has the gc line; then two undos, newest first (the commit step, then the drop step); a further commit writes empty lines)
- [ ] **Step 3: Run** `source "$HOME/.cargo/env" && cargo test -p memegit-core --test undo_refs --test preview` — FAIL.
- [ ] **Step 4: Implement** `refs.rs` and the preview additions; `npm run bindings`.
- [ ] **Step 5: Run** the same command — PASS; `npm run check` — exit 0.
- [ ] **Step 6: Commit** `feat(core): undo of commits, branches, merges, rebases, picks and stashes, guarded by reference checks`.

---

### Task 4: Undo of index and content steps, and the bench gates

About 1,500 lines with tests and bench. Built with Tasks 2 and 3; touches only `steps/files.rs`, `platform/`, `Cargo.toml`, `benches/undo.rs`, `tests/undo_files.rs`.

**Files:**
- Modify: `crates/core/src/steps/files.rs` (body), `crates/core/src/platform/mod.rs` and `unix.rs` (two functions), `crates/core/Cargo.toml` (`[[bench]] name = "undo"`, `harness = false`, after the `diff` bench)
- Create: `crates/core/tests/undo_files.rs`, `crates/core/benches/undo.rs`

**Interfaces:**
- Consumes (Task 1): as Task 3, plus `UndoStore`, `RepoWriter::{set_copy_limit, last_record_cost}`, `MAX_COPY_BYTES`.
- Produces (keep the stub signatures; add):

```rust
// steps/files.rs
#[derive(Default, Debug)]
pub(crate) struct FilesRecord {
    pub index: Option<IndexCopy>,          // the kinds that put the staging area back
    pub content: Vec<Saved>,               // before: the copy set; empty after
    pub paths: Vec<(String, PathState)>,   // after: every path the step wrote, deleted or created, as it is now
    #[allow(dead_code)] /* read by Task 5; allow, never expect */ pub tracked_before: Vec<String>,       // apply/pop: the changed paths that the before index holds
}
pub(crate) enum IndexCopy { File(PathBuf) /* dropping the record deletes the file */, Absent }
pub(crate) struct Saved { pub path: String, pub was: PathState }
pub(crate) enum PathState { Absent, Present { kind: SavedKind, id: ObjectId } }
pub(crate) enum SavedKind { File, Executable, Link }
/// Checks the index entries (path, stage, mode, id) equal `after`'s copy, then puts `before`'s copy in place through `index.lock` and a rename; words `memegit puts the saved staging area in place`.
pub(crate) fn put_index_back(ctx: &PlanCtx<'_>) -> std::result::Result<Action, Refusal>;
/// Writes the saved bytes of every `Present` path back, raw, kind and executable bit restored; checks each path is as `after.paths` says. `None` when nothing was saved.
pub(crate) fn write_content_back(ctx: &PlanCtx<'_>) -> std::result::Result<Option<Action>, Refusal>;
/// Removes the paths absent before and present after (and folders the step created that are now empty); same check.
pub(crate) fn remove_created(ctx: &PlanCtx<'_>) -> std::result::Result<Option<Action>, Refusal>;
pub(crate) fn staging_line() -> UndoLine;                         // "Puts the staging area back as it was."
pub(crate) fn content_line(ctx: &PlanCtx<'_>) -> Option<UndoLine>; // "Puts back the content of 3 files:" + paths
pub(crate) fn notes(ctx: &PlanCtx<'_>) -> Vec<String>;             // "index copy: <path>", "content: <path> <file|executable|link> <id>"
#[doc(hidden)] pub fn hard_reset_copy_set(repo: &Repo, target: ObjectId) -> Result<Vec<String>>;   // pub only for tests/undo_files.rs, as memegit_core::steps::files::hard_reset_copy_set (the module is #[doc(hidden)] pub since Task 1)
pub(crate) fn paths_as_left(ctx: &PlanCtx<'_>, paths: &[String]) -> (Check, Guard);   // each path is as after.paths says; used by write_content_back and by Task 5's restore
// platform (`pub(super)` in unix.rs, wrapped by a `pub fn` in mod.rs, as the functions at mod.rs:100-102)
pub fn set_executable(path: &Path, on: bool) -> std::io::Result<()>;
pub fn make_symlink(target: &[u8], at: &Path) -> std::io::Result<()>;
```

**Decisions:**
- Index copies: `std::fs::copy(index_path, store.copy_path(n, "before"|"after"))` (on macOS `std::fs::copy` clones on APFS), the index found with `gix`'s `index_path()` (linked worktrees have their own). No missing index → `IndexCopy::Absent` (putting it back removes the index file under the lock). Plan decision: consecutive steps do not share copies; APFS clones already share unchanged blocks.
- Entry comparison reads both files with `gix` and compares (path, stage, mode, id) in order; times and extensions ignored.
- Content: raw bytes read without following links (a link's target text), written into the object store as blobs with `gix` (`write_blob`), unreachable, no Git command; `PathState` from `gix::objs::compute_hash` of the same bytes after the write. Size counted as bytes read (a link: its text). Over `store.limit()` → `Recorded.cannot = Some(TooLarge { megabytes: ceil(bytes / 1_048_576) })`, nothing copied, index still copied. Submodule paths are skipped.
- Writing back: create missing parent folders; a file goes to a temporary file in the same folder then renamed over the path (through `conflict_ops::save_file`, `pub(crate)` since Task 1; do not copy its body), then `set_executable`; a link: remove what is there, `make_symlink`. Every path is joined to the working tree only after `Repo::check_relative` and a walk of its parent folders that follows no link (`check_relative` alone looks at the text only): when a parent that exists on disk is a symbolic link or a file, the action's check and guard refuse as "in the way" and nothing is written or removed, as `conflict_ops::tree_entry`'s `Blocked` does. Test `undo_never_writes_through_a_folder_that_became_a_link` (discard `dir/a.txt`; replace `dir` by a symbolic link to a folder outside the repository; `undo_plan().refusal` is set; the outside folder is unchanged).
- Records per kind: stage family and mark resolved: index copies before and after. Take: index copies + the one path. Discard: index copies + copy set (named paths; a tracked path absent on disk is saved as `Absent`; every file under a named folder, ignored included). Reset mixed: index copies. Reset hard: index copies + `hard_reset_copy_set`. Apply/pop: before, refuse (`cannot = UncommittedChanges`) when the in-process status has any staged or unstaged change; index copy before; after: index copy, `paths` = status after (staged, unstaged, untracked) ∪ the stash commit's diff against its first parent ∪ its untracked tree, `tracked_before` = those in the before index.
- `plan` (this file's kinds): stage family/mark resolved → `[put_index_back]`; take and discard → `[write_content_back?, remove_created?, put_index_back]`, lines per the kinds table, `notes(ctx)`. A missing blob or copy file → `Refusal::Cannot(DataGone)`.
- Pre-flight amendments (binding, 2026-12-22):
  - Where the comparison lives: the comparison with the after-record is only in each action's `check` and `guard`. The in-process work of `put_index_back` and `write_content_back` does not compare with `after`: in a hard-reset undo (Task 5) `reset --keep` has changed the index and the files before they run.
  - Data check of an index put: `put_index_back`'s check also looks up in the object store the blob id of every entry of the before copy that differs from the after copy; a missing one is `Refusal::Cannot(DataGone)`. (Stage-family steps do not hold gc off; this check is what keeps their undo from putting back an index that names a pruned blob.) Test `stage_undo_refuses_when_a_blob_of_the_saved_staging_area_is_gone` (stage a file, stage a different content over it, delete the first blob's loose object, undo refuses with the data-gone sentence and the index is unchanged).
  - A promise kept: when the copy set of a `Discard` or `ResetHard` is over the limit and `store.promised()` covers this write (a `Discard` request whose paths include every path of this discard, or a `ResetHard` request with this oid), `record_before` returns an error (`ErrorKind::Io`, detail `the changes grew past what undo keeps after the confirmation promised undo`); Task 1's wrapper turns that into the refusal `memegit could not keep what undo needs, so nothing was changed.` Without a promise: `cannot = TooLarge` as written. Test `a_discard_that_outgrew_its_promise_is_refused_and_changes_nothing` (`undo_cover(Discard { paths })` answers undoable; `set_copy_limit(1024)`; the discard of a 2 KiB file is refused and the file is unchanged; `undo_cover` then answers `TooLarge`, and the discard goes ahead as `Cannot(TooLarge { megabytes: 1 })`).
  - Planners stay cheap (from Task 1 as built): `RepoWriter::steps()` runs the target's planner synchronously to fill `first_command` (Task 1 as built), so a planner body only reads what the two records already hold plus single reference or object lookups; anything that walks history, reads the whole index or touches many files belongs in the action's `check`.
- `cover`: `Discard { paths }` sizes the discard copy set; `ResetHard { oid }` sizes `hard_reset_copy_set`; over the limit → `Cover { undoable: false, reason: Some(TooLarge { megabytes }) }`.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/undo_files.rs` (same two patterns as Task 3):
  - `undo_of_stage_unstage_and_lines_puts_the_staging_area_back` (each of `stage`, `unstage`, `stage_lines`, `unstage_lines`, `conflict_mark_resolved`)
  - `stage_undo_ignores_an_index_refresh_by_git_status` (Review Focus 1: `touch` the file, `git status` in the terminal, undo succeeds)
  - `stage_undo_refuses_when_the_staging_area_changed` (`git add other.txt` in the terminal → `The staging area changed after this step.`)
  - `undo_of_take_puts_back_the_conflict_and_the_file` (`git ls-files -u` lists the path's stages again; file bytes are the conflicted version)
  - `discard_undo_round_trips_every_kind_of_path` (untracked file, untracked folder with nested files, an ignored file named explicitly, a deleted tracked file, a symlink, a file that lost `+x`, a CRLF file under `core.autocrlf=true`, `dir with space/été.txt`; one `discard` of all; undo; `state()` equal)
  - `l4_discard_undo_gives_back_lf_bytes_under_autocrlf` (T8: LF and mixed-ending bytes identical after undo)
  - `l4_discard_undo_gives_back_what_a_clean_filter_strips` (T8c: `filter.strip.clean = sed '/^OUTPUT/d'`, `.gitattributes`; the `OUTPUT …` line is back)
  - `l4_discard_undo_gives_back_a_symbolic_link` (T9: `symlink_metadata().file_type().is_symlink()`, same target text)
  - `l6_discard_undo_of_a_star_file_touches_only_that_file` (T7: `a*`, `a`, `ab` with an edit in `ab`; only `a*` written)
  - `l7_discard_undo_of_a_folder_keeps_tracked_files_and_removes_only_what_it_created` (T5, T6: tracked `dir/keep` modified and not discarded stays; a deleted tracked file restored by the discard is removed again by the undo)
  - `discard_undo_of_paths_named_like_options_and_pathspec_magic` (Review Focus 3: `-x`, `:(top)a`, `a\nb`)
  - `discard_undo_refuses_when_a_file_changed_after` (`These files changed after this step: a.txt.`)
  - `a_symlink_to_a_large_file_counts_as_its_link_text_and_modes_come_back` (Review Focus 5: limit injected at 1,024 bytes; a link to a 4 KiB file is copied; a 2 KiB file is `TooLarge { megabytes: 1 }`)
  - `a_discard_over_the_copy_limit_proceeds_and_cannot_be_undone` (`set_copy_limit(1024)`; discard of a 2 KiB file succeeds; step `Cannot(TooLarge { megabytes: 1 })`; `undo_cover(Discard { paths })` answers the same before the write)
  - `hard_reset_copy_set_holds_untracked_ignored_and_folder_files` (T1, T2: untracked `u.txt` and ignored `build.log` at target paths, untracked folder `d/` where the target has file `d`, an untracked file `p` where the target has `p/q`, a modified tracked file, a staged new file; `hard_reset_copy_set` returns exactly those six; `undo_cover(ResetHard)` sizes their bytes)
  - `stage_undo_in_a_linked_worktree_uses_its_own_index_and_folder` (`git worktree add ../wt`; stage in `wt` through its writer; copies under `<main .git>/worktrees/wt/memegit/undo/`; undo leaves the main worktree's index unchanged)
  - `l8_discard_undo_whose_index_put_fails_is_partly_undone_then_finished` (hold `index.lock` before `undo_run`: content written, then the index action fails; error message starts `The undo stopped half-way`; state `PartlyUndone`; target `Step { finish: true }`; the log has the notes line before the first action line, naming the index copy path and every blob id; remove the lock; `undo_newest` finishes; `state()` equals the state before the discard)
  - `copies_are_deleted_when_their_step_falls_off` (31 stage steps → 60 copy files, never more)
- [ ] **Step 2: Run** `source "$HOME/.cargo/env" && cargo test -p memegit-core --test undo_files` — FAIL.
- [ ] **Step 3: Implement** `files.rs` and the two platform functions.
- [ ] **Step 4: Run** the test command — PASS.
- [ ] **Step 5: Write the bench** `crates/core/benches/undo.rs` (style of `benches/status.rs`; header comment states the command `cargo bench -p memegit-core --bench undo -- --gate`): copy `target/fixtures/tree` to `target/bench-undo-<pid>` with `cp -cR` (fallback `cp -R`) as `scripts/measure-stage.sh` does, remove it at the end; a writer on the copy. Three measurements, each 2 warm-ups then 15 runs, median, printed with every run:
  - `stage step record`: write new bytes to one tracked file, `stage([it])`, take `last_record_cost()`; gate `STAGE_RECORD_GATE = 10 ms`.
  - `discard copy (one modified file)`: modify one tracked file, `discard([it])`, `last_record_cost()`; gate `DISCARD_COPY_GATE = 150 ms`.
  - `undo of a stage step (core)`: after a `stage`, time `undo_run(target)`; gate `UNDO_STAGE_GATE = 150 ms`.
  With `--gate`, exit 1 if any median is not under its gate. Run it once without `--gate` to see it work (numbers are provisional while other builds run; the controller gates).
- [ ] **Step 6: Run** `npm run check` — exit 0.
- [ ] **Step 7: Commit** `feat(core): undo of staging, discard and take with index copies and raw content, and their bench gates`.

---

### Task 5: Undo of reset mixed and hard, apply and pop

About 600 lines with tests. Built after Tasks 3 and 4 are merged, with Tasks 6 and 7.

**Files:**
- Modify: `crates/core/src/steps/mixed.rs` (body), `crates/core/src/write/preview.rs` (append `PreviewKey::DiscardTracked` to `undo_run`'s list)
- Create: `crates/core/tests/undo_mixed.rs`

**Interfaces:**
- Consumes: Task 3's `move_head_back`, `reset_keep_back`, `stash_store`, `moved_line`, `data_exists`, `RefsRecord::value`, `RefsRecord.stash`; Task 4's `put_index_back`, `write_content_back`, `remove_created`, `staging_line`, `content_line`, `notes`, `FilesRecord.{paths,tracked_before}`; Task 1's engine types.
- Produces: `mixed::plan` (stub signature), nothing else.

**Decisions** (actions in the kinds table's order):
- `ResetMixed`: `[move_head_back, put_index_back]`. `ResetHard`: `[reset_keep_back, put_index_back, write_content_back?]`.
- `StashApply`/`StashPop`: `[put_index_back, restore, remove_created?]` + for pop `stash_store(dropped commit, its message, refs/stash after)` only when the before list's entry at `index` is missing from the after list. `restore` = `ActionRun::Git { key: DiscardTracked, args: ["restore","--worktree","--pathspec-from-file=-","--pathspec-file-nul","--"], stdin: NUL-separated tracked_before paths whose after state differs from the index entry, literal: true }`, checked with `files::paths_as_left(ctx, &paths)` (Task 4; each path as `after.paths` says; do not copy the check); omitted when no path.
- Planners stay cheap (from Task 1 as built): `RepoWriter::steps()` runs the target's planner synchronously to fill `first_command` (Task 1 as built), so a planner body only reads what the two records already hold plus single reference or object lookups; anything that walks history, reads the whole index or touches many files belongs in the action's `check`.
- Lines per the kinds table; `notes` from Task 4.

- [ ] **Step 1: Write the failing tests** in `crates/core/tests/undo_mixed.rs` (patterns as Task 3):
  - `undo_of_reset_mixed_puts_the_branch_and_the_staging_area_back`
  - `undo_of_reset_hard_puts_back_branch_staging_area_and_uncommitted_changes`
  - `l3_hard_reset_over_untracked_ignored_files_and_a_folder_is_undone_whole` (the six-path setup of Task 4's copy-set test; after undo `state()` equals before)
  - `l8_hard_reset_undo_whose_second_action_fails_then_finish_undo` (a `reference-transaction` hook that creates `index.lock` when its first argument is `committed`; holding the lock by hand cannot work, because `git reset --keep` takes it itself: `reset --keep` succeeds, the index put fails → `PartlyUndone`, branch already back; `undo_plan().title == Some("Finish undo: Reset main to <short> (hard)")`, `commands` lists only the remaining two actions; remove the lock and the hook; `undo_newest` finishes; `state()` equals before)
  - `undo_of_apply_from_a_clean_tree_puts_the_files_back_and_keeps_the_entry`
  - `undo_of_pop_from_a_clean_tree_brings_the_entry_back`
  - `apply_on_uncommitted_changes_cannot_be_undone` (`Cannot(UncommittedChanges)`; Cmd+Z target passes over it)
  - `l9_undo_of_a_pop_that_conflicted_stores_no_second_entry` (T10: `git stash list` count unchanged by the undo; files and index back)
  - `l12_apply_undo_covers_a_change_applied_onto_a_renamed_file` (HEAD renamed `A` to `B` after the stash; apply changes `B`; undo puts `B` back)
  - `l6_apply_undo_restores_a_star_path_literally` (stash changes `a*`; `a` and `ab` have no change; after undo `ab`'s bytes unchanged)
- [ ] **Step 2: Run** `source "$HOME/.cargo/env" && cargo test -p memegit-core --test undo_mixed` — FAIL.
- [ ] **Step 3: Implement** `mixed.rs` and the `OPERATIONS` addition.
- [ ] **Step 4: Run** `source "$HOME/.cargo/env" && cargo test -p memegit-core` — PASS; `npm run check` — exit 0.
- [ ] **Step 5: Commit** `feat(core): undo of mixed and hard resets and of applying or popping a stash`.

---

### Task 6: Timeline panel and per-repository receipt

About 600 lines with tests. Built with Tasks 5 and 7.

**Files:**
- Create: `src/features/oplog/timeline.ts`, `src/features/oplog/StepRow.tsx`
- Modify: `src/features/oplog/OpLogPanel.tsx`, `src/features/oplog/oplog.test.tsx`, `src/features/layout/panelState.ts`, `src/features/layout/BottomPanel.tsx` (pass `repoId ?? null` to `<OpLogPanel repoId={…} />`), `src/features/status/StatusBar.tsx`, `src/features/status/receipt.ts`, `src/features/status/status.test.tsx`, `src/App.tsx` (Task 6's line), `src/app.whole.test.tsx` (one test)

**Interfaces:**
- Consumes (Task 2): `useSteps`, `requestUndo`, `stateText`, `targetLabel`; generated `StepList`, `StepInfo`, `UndoTarget`, `OpLogEntry` (with `repo`, `step`, `main`).
- Produces:

```ts
// src/features/oplog/timeline.ts
export type TimelineRow = { kind: "step"; step: StepInfo; entries: OpLogEntry[] } | { kind: "entry"; entry: OpLogEntry };
export function timelineRows(entries: OpLogEntry[], list: StepList | null, repoId: RepoId | null): TimelineRow[];
// src/features/oplog/OpLogPanel.tsx
export function OpLogPanel(props: { repoId: RepoId | null }): JSX.Element;
// src/features/layout/panelState.ts
export function showStep(repoId: RepoId, step: number): void;   // opens the log on that step's row, expanded and focused
// src/features/status/receipt.ts
export type StepReceipt = { step: number; title: string; command: string | null; status: string; failed: boolean };
export function stepReceipt(list: StepList | null): StepReceipt | null;   // newest step; null before the first
// src/features/status/StatusBar.tsx
export function StatusBar(props: { repoId: RepoId | null; head: HeadState | null | undefined; refs: Refs_Serialize | null }): JSX.Element;
```

**Decisions:**
- `timelineRows`: with `repoId === null`, only entries with `step === null`, newest first. Otherwise: entries with `repo === repoId` and a `step` listed in `list` go into that step's row (in `seq` order); entries with `step === null` and `repo === repoId` or `repo === null`, and entries whose step is no longer listed, are plain rows. Rows are ordered newest first by `started_ms` (a step by its own), ties by the larger `seq` (a step's: its newest entry's). Plan decision: entries of steps that fell off stay visible as plain rows, so no command ever leaves the log before the core drops it.
- Step row: one `<li>`; a toggle `<button aria-expanded>` with the time, `<bdi>{oneLine(title)}</bdi>` (`line-through` when `Undone`), `${duration_ms} ms`, and `stateText(step)` as text (`text-fg-muted`; `text-danger` only for `Cannot`); when `list.target` is this step, a separate button with visible text `Undo` (or `Finish undo`) and `aria-label` = `targetLabel(list.target)` that calls `requestUndo(repoId)`. Expanded: the step's entries drawn exactly as today's rows (time, command, `entryStatus`, output toggle).
- Notices' `showLogEntry(seq)`: the row holding that entry (a step row or a plain row) opens, and the entry is marked as today. `showStep` marks the step row.
- Receipt: newest step of the active repository; text `middleCut(shortCommand(command ?? title), RECEIPT_MAX_CHARS)` · `status` where `status` = `${duration_ms} ms` when `ok`, else `exit ${main_exit_code}` or `did not finish`; `failed` → `text-danger`; `title` attribute `${visibleText(command ?? title)} · ${status}`; `aria-label` `Last step: ${oneLine(title)}, ${status}. Show in the operation log.`; click → `showStep(repoId, step)`. Before the first step, or with no repository: no button. `useLastReceipt` and `isReceipt` are deleted with their tests.

- [ ] **Step 1: Write the failing tests** (`oplog.test.tsx`, `status.test.tsx`, mocking bindings with `src/test/bindings.ts`):

```ts
test("timelineRows groups a repository's entries under its steps and keeps the rest as plain rows")
  // entries: repo 1 step 1 (2 entries), repo 1 step null (rev-parse), repo 2 step 1, repo null (clone); list for repo 1 with step 1
  // → [step 1 with 2 entries, plain rev-parse, plain clone] by time; repo 2's entry absent
test("with no repository only entries of no step are listed")
test("rows show title, time, duration and state as text; the target has an Undo button that asks for the dialog")
  // button name "Undo: Discard 3 files"; click → requestUndo(1); a waiting row says "undo the step above first"
test("an undone step is struck through and says undone")
test("a step row opens to show its commands as before")
test("a notice's link opens the step holding the entry")
test("the receipt shows the newest step's main command and the step's duration, per repository")
  // repo 1 list newest "Stage src/a.ts", main_command "git add --all --pathspec-from-file=- --pathspec-file-nul --", duration 31
  // → button name "Last step: Stage src/a.ts, 31 ms. Show in the operation log."; click → showStep(1, 4)
  // render with repoId 2 (empty list) → no button
test("a failed step's receipt says its exit in the danger colour; one with no command shows its title")
```
  And in `src/app.whole.test.tsx`: `test("the receipt follows the active tab and a fetch in another tab does not replace it")` — two tabs; `emit("stepsChanged", { id: beta.id })` with beta's list holding a Fetch; the status bar still shows alpha's newest step; switching to beta shows `git -c … fetch --all --prune --progress`.
- [ ] **Step 2: Run** `npx vitest run src/features/oplog src/features/status src/app.whole.test.tsx` — FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** the same — PASS; `npm run check` — exit 0.
- [ ] **Step 5: Commit** `feat(ui): the operation log shows the active repository's steps, and the receipt follows its newest step`.

---

### Task 7: Cmd+Z, the undo dialog, the palette action and the confirmations

About 900 lines with tests and docs. Built with Tasks 5 and 6.

**Files:**
- Create: `src/features/undo/shortcut.ts`, `src/features/undo/UndoDialog.tsx`, `src/features/undo/undo.test.tsx`, `src/features/actions/undoAction.ts`, `docs/smoke/milestone-8.md`
- Modify: `src/features/actions/types.ts` (`Action` gains `command?: string | null`), `src/features/actions/paletteActions.ts`, `src/features/palette/Palette.tsx` (row text: `action.command ?? previewText(action.preview)`), `src/features/confirm/confirm.ts`, `src/features/confirm/ConfirmDialog.tsx`, `src/features/confirm/confirm.test.tsx`, `src/features/changes/ChangesPanel.tsx`, `src/features/changes/changes.test.tsx`, `src/features/changes/requests.ts`, `src/features/changes/CommitBox.tsx`, `src/features/refs/actions.ts`, `src/features/refs/menus.test.tsx` (its hard reset, drop and force delete flows now ask `undoCover` first), `src/features/actions/actions.test.tsx` (the full list of palette keys gains `undo.newest`), `src/App.tsx` (Task 7's lines), `src/app.whole.test.tsx` (one test), `README.md`

**Interfaces:**
- Consumes (Task 2): `requestUndo`, `onUndoRequest`, `stepsOf`, `subscribeSteps`, `targetLabel`, `blockedText`, `coverText`; generated `commands.undoPlan`, `undoRun`, `undoCover`, types `UndoPlan`, `UndoDone`, `CoverRequest`, `Cover`; existing `gatedWrite`, `topLayer`, `editable` (`layout/layers.ts`), `isComposing` (`palette/shortcut.ts`), `notifyInfo`, `askChanges`, `busyTitle`, `Modal`.
- Produces:

```ts
// src/features/undo/shortcut.ts
export function isUndoShortcut(e: { key: string; metaKey?: boolean; shiftKey?: boolean; ctrlKey?: boolean; altKey?: boolean }): boolean;
  // metaKey && !shiftKey && !ctrlKey && !altKey && key.toLowerCase() === "z"
export function installUndoShortcut(active: () => RepoId | null): () => void;
// src/features/undo/UndoDialog.tsx
export function UndoDialog(props: { activeId: RepoId | null }): JSX.Element | null;
// src/features/actions/undoAction.ts
export function undoAction(repoId: RepoId, list: StepList | null, busy: string | null): Action;
// src/features/confirm/confirm.ts
export type UndoNote = { kind: "undoable" } | { kind: "final"; reason: string | null };
// ConfirmOptions gains: undo?: UndoNote   (absent = { kind: "final", reason: null })
// src/features/changes/requests.ts — ChangesRequest gains { kind: "undoneMessage"; message: string }
```

**Decisions:**
- Cmd+Z (window `keydown`, bubble phase): acts only when `isUndoShortcut(e)`, `!e.repeat`, `!isComposing(e)`, `topLayer() === null`, `active() !== null`, and `document.activeElement` is not `editable`, not inside `.cm-editor`, `.xterm` or `[role="menu"]`; then `preventDefault()` and `requestUndo(active)`. Otherwise it does nothing and does not prevent the default (text fields, the editor and the terminal keep their own undo). Cmd+Shift+Z does nothing.
- Dialog: on `onUndoRequest(id)` with `id === activeId`, calls `undoPlan(id)` and opens `<Modal rank="dialog">` with `role="dialog"`, `aria-labelledby` the heading. Heading `plan.title ?? "Undo"` (through `oneLine`). Each line: its text, then its paths through `oneLine`, joined `, ` and cut after five with ` and ${n} more`. Commands: `<ul aria-label="Commands">`, one `<li className="font-mono">` each. With no refusal: buttons `Cancel` and `Undo`, focus on `Undo`. With a refusal: the refusal text, one button `Close` with focus. Undo: `gatedWrite(id, \`Undoing ${title}\`, (opId) => commands.undoRun(id, plan.step!, opId))`; on success `notifyInfo(\`Undone: ${done.title}\`)` and, when `done.commit_message`, `askChanges(id, { kind: "undoneMessage", message })`; the dialog closes either way (errors go through `gatedWrite`'s notice). The dialog closes when `activeId` changes (Review Focus 4).
- Enter in the dialog (pre-flight amendment): one `onKeyDown` on the dialog element runs the undo on Enter and calls `preventDefault()`, so the focused button's own click does not run it a second time (ruling after Task 7's review: when Cancel has focus, Enter cancels instead, still with `preventDefault()`, so one Enter is never two actions); ignored while `isComposing(e)` or `e.repeat`. The run is guarded: while one `undoRun` is pending, a second request does nothing. Test `enter_runs_the_undo_once` (Enter, then a click on Undo while the first run is pending: `undoRun` called once).
- Palette: `undoAction` with `id: "undo.newest"`; label `${targetLabel(target)}…` when the target is a step, else `Undo…`; `disabled` = `busy ?? blockedText(target)`; `preview: null`; `command` = the target's `first_command`; `run: () => requestUndo(repoId)`. Placed in `paletteActions` directly after `...cancel` (before the reference pickers), from `stepsOf(repoId)`; the palette re-renders on `subscribeSteps`. No core request when the palette opens.
- Confirmations: `ConfirmDialog` draws, in the place of today's fixed line (keeping its id for `aria-describedby`): undoable → `You can undo this with ⌘Z.` in `text-fg-muted`, no ⚠; final without reason → `⚠ This cannot be undone.` as today; final with reason → `⚠ This cannot be undone: ${reason}.` The action button stays in the danger style.
  - Discard (every variant): before `confirm`, `commands.undoCover(repoId, { Discard: { paths: [f.path] } })`; undoable → `{ kind: "undoable" }`, else `{ kind: "final", reason: coverText(reason) }`; on rejection report it and use `{ kind: "final", reason: null }`. The bodies lose their trailing `This cannot be undone.` (the `never` constant goes).
  - Reset hard: the same with `{ ResetHard: { oid: c.oid } }`. Force delete and drop stash: the same with `"References"`. Bodies unchanged. Plan decision: bodies keep saying what the step loses ("The changes saved in it are lost."): that is what the write does; the line above says it can be put back.
  - Abort, skip, force push, closing a tab: unchanged.
- Commit box: on `undoneMessage`, if `messageNow.current.trim() === ""`, `setMessage(message)`; otherwise nothing.
- Plan decision: Cmd+Z is handled in the page; if the smoke check finds the native Edit menu swallowing it outside text fields, Task 8 routes the menu's Undo item.

- [ ] **Step 1: Write the failing tests** in `src/features/undo/undo.test.tsx` (bindings mocked; `undoPlan` answers `{ step: 7, title: "Undo: Discard 3 files", lines: [{ text: "Puts back the content of 8 files:", paths: ["a","b","c","d","e","f","g","h"] }, { text: "Puts the staging area back as it was.", paths: [] }], commands: ["memegit writes the saved content of 8 files back", "memegit puts the saved staging area in place"], refusal: null }`):

```ts
test("Cmd+Z opens the dialog for the active repository with focus on Undo; Enter undoes")
  // keyDown(document.body, { key: "z", metaKey: true }) → dialog "Undo: Discard 3 files"; activeElement is "Undo"; paths read "a, b, c, d, e and 3 more"
  // Enter → undoRun(1, 7, opId); notice "Undone: Discard 3 files"
test("a refusal shows its reason and only Close")
  // refusal "main has moved since this step (it was a1b2c3d, it is now d4e5f6a)." → no "Undo" button; "Close" focused
test("with no step: Nothing to undo in this repository.")
test("Cmd+Z is ignored in a text field, the editor, the terminal, a menu, under a layer, during composition, on repeat, and with Shift")
  // for each: undoPlan not called and defaultPrevented false (except under a layer, where layers.ts already swallows it)
test("a second Cmd+Z while the dialog is open does nothing")
test("the undo dialog closes when the active repository changes")    // Review Focus 4
test("undoing a commit puts its message in an empty commit box and leaves a written one")
test("the palette lists Undo with the plan's first command, or disabled with the reason")
  // stepsOf → target Step "Commit: fix" first_command "git update-ref -m 'memegit: undo Commit: fix' refs/heads/main a… b…" → row "Undo: Commit: fix…", its mono text that command; Nothing → "Undo…" disabled, title "Nothing to undo in this repository."
test("confirmations say they can be undone, or why not")
  // undoCover → undoable: "You can undo this with ⌘Z." and no "This cannot be undone"; TooLarge 312 → "This cannot be undone: the changes are too large to keep a copy (312 MB)."; undoCover rejects → "This cannot be undone." and the error is reported
  // force delete and drop stash ask undoCover with "References"; abort's confirmation still says "This cannot be undone."
```
  Update `changes.test.tsx` and `confirm.test.tsx` expectations that quoted the old sentence. In `src/app.whole.test.tsx`: `test("Cmd+Z, Enter undoes the newest step of the active repository")` — after render and settle, `stepsList` for alpha holds a target; `keyDown(document.body, { key: "z", metaKey: true })`, `keyDown(Undo button, { key: "Enter" })`, settle; `commands.undoRun` called with `alpha.id`, the step number and an op id; no dialog left.
- [ ] **Step 2: Run** `npx vitest run src/features/undo src/features/confirm src/features/changes src/features/palette src/app.whole.test.tsx` — FAIL.
- [ ] **Step 3: Implement** the files and modifications above.
- [ ] **Step 4: Run** `npx vitest run` — PASS.
- [ ] **Step 5: Write** `docs/smoke/milestone-8.md` in the style of `milestone-7.md` (what you need, then boxes): Cmd+Z with focus on the graph opens the dialog, Enter undoes (a discard of a modified file, an untracked file and a folder; a commit, with the message back in an empty box); Cmd+Z in the commit message box, the search box, the conflict editor and the terminal does their own undo and opens nothing; **the system's Edit menu does not swallow Cmd+Z outside text fields** (if it does, stop and report: Task 8); Cmd+Shift+Z does nothing; the panel shows step rows, an undone row struck through, the Undo button names its step; a refusal after `git switch` in the terminal; a hard reset confirmation says "You can undo this with ⌘Z."; a rebase stopped by a conflict shows "in progress" and Cmd+Z says "A rebase is in progress…"; VoiceOver reads the dialog's heading, lines and the Commands list, the row states as text, and "Undone: …".
- [ ] **Step 6: Add** to `README.md`, in "Keyboard" after the Cmd+K paragraph: "Cmd+Z undoes the newest step in the active repository, outside text fields: a dialog shows what it puts back and the Git commands it runs; Enter does it. Discard, reset, commit, staging, branch changes, merge, rebase, pull, cherry-pick, revert, the stash actions and conflict resolutions can be undone; push cannot. The operation log shows the active repository's steps; the status bar shows the newest one."
- [ ] **Step 7: Run** `npm run check` — exit 0.
- [ ] **Step 8: Commit** `feat(ui): Cmd+Z undoes the newest step, with a dialog that shows what comes back`.

---

### Task 8 (conditional): route the Edit menu's Undo

Built only if the controller's smoke check of milestone 8 finds Cmd+Z swallowed by the native Edit menu outside text fields. Scope: `src-tauri/src/lib.rs` builds the macOS menu with the default items except that the Edit menu's Undo item is a custom item (accelerator `CmdOrCtrl+Z`) emitting a new event `MenuUndo {}`; in `src/features/undo/shortcut.ts`, `installUndoShortcut` also listens to `events.menuUndo` and, when focus is in a text field, the editor or the terminal, calls `document.execCommand("undo")`, otherwise applies the same conditions as the key handler. Tests: the event path opens the dialog for the active repository; with focus in the commit box it calls `execCommand("undo")` and opens nothing. Commit `fix(ui): the Edit menu's Undo reaches the undo dialog outside text fields`.

---

## Self-review notes

- Spec coverage: steps, kinds, titles, the 30 limit, open/closed operations, states and the target → Task 1; records, checks and undo per kind → Tasks 3, 4, 5 (kinds table); copies in `<git dir>/memegit/undo/`, raw content, 256 MB, gc hold-off, data checks, sparse/split → Tasks 1, 3, 4; partly undone → Task 1 (engine), Tasks 4, 5 (tests); preview templates → Task 3; bridge and event → Task 2; panel and receipt → Task 6; Cmd+Z, dialog, palette, confirmations, commit message, accessibility, README, smoke → Task 7; bench gates → Task 4 (controller runs); C11 → Task 1.
- Left to the controller after merging: `cargo bench -p memegit-core -- --gate` (status, graph, diff, undo), every `scripts/measure-*.sh`, the milestone-8 smoke, and deciding Task 8.

# Active Remote Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One remote per repository is the active remote; Fetch, Pull and Push work with it; the left panel shows and changes it.

**Architecture:** The choice is one key in the repository's configuration (`memegit.activeRemote`), resolved in the core (`active_remote`), carried by the references read, and passed to Git explicitly by `fetch`, `pull` and `push`. Choosing it is a step with a guarded undo. The interface adds a line per remote with a chip, a menu entry, a double-click, two palette entries and three tips.

**Tech Stack:** Rust (`crates/core`, gix reads, spawned `git` writes), Tauri 2 commands with specta bindings, React 19 + TypeScript + Tailwind 4, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-23-active-remote-design.md`

## Global Constraints

- The active remote: the value of `memegit.activeRemote` in the repository's own configuration when it names a configured remote; else `origin` when configured; else the first configured remote by name (byte order); else none.
- Fetch with an active remote: `git fetch --prune --progress <active>`; with none: nothing runs, as today. Fetch all: `git fetch --all --prune --progress`, as Fetch was.
- Push with an active remote: upstream on the active remote → to that upstream branch, as today; otherwise → `refs/heads/<branch>` on the active remote, with `--set-upstream` exactly when the branch has no upstream configured. `remote.pushDefault` and `branch.<name>.pushRemote` are not read.
- Pull with an active remote: upstream on the active remote → `git pull`, as today; otherwise → `git pull --progress <active> <branch>`, upstream setting untouched. A local upstream (`branch.<b>.remote = .`) counts as "otherwise".
- A remote's name reaches Git only when it is, byte for byte, one of the names `git remote` lists, and never when it starts with `-`. Refusal: `There is no remote named "NAME".` (NAME escaped and cut as the remote-name refusals are; not quoted at all when it could hold a secret, by the rule `remote_add` uses).
- A password or token never reaches the operation log, a step's record, a title, a label or an error shown.
- Words: chip `active`; menu entry and double-click `Make NAME the active remote`; disabled reason `NAME is the active remote`; palette `Set the active remote…` (id `remote.setActive`), picker title `Set the active remote: choose a remote`; palette `Fetch all remotes` (id `remote.fetchAll`); write label `Making NAME the active remote`; step title `Make NAME the active remote`; tips: Fetch `Fetch NAME and remove remote branches that are gone from it`, Pull `Pull BRANCH from NAME into the current branch, as your Git settings say (merge or rebase)`.
- Existing words do not change except those tips and the Fetch entry's behaviour. Colours only from the theme's tokens; both themes.
- No new work on the graph's frame or on pointer moves; `refs::list` gains one configuration read.
- Checks: `source "$HOME/.cargo/env"`; `npm run bindings`; `npm run check` exit 0; `cargo bench -p memegit-core -- --gate` after Task 1.

## Review Focus

1. A branch tracking `origin/main` with `fork` active: Push goes to `fork` `refs/heads/main` without `--set-upstream`; the upstream stays `origin/main`; the preview and the tip name `fork`.
2. The configured key names a remote that was removed (or holds `-x`, an empty value, a name with a newline): falls back to `origin` or the first; nothing is passed to Git from the bad value.
3. Undo of the choice after the remote it names was removed, or after the key was changed by hand: refused with a sentence, nothing changed.
4. Two remotes `a` and `b`, none `origin`, nothing chosen: `a` is active; Push with no upstream publishes to `a` (before this change Push refused here).
5. The left panel with a remote whose name is a prefix of another's (`up`, `upstream`) and a filter typed: each branch under its own remote's line, the hit test and the drag still finding the right line.

---

### Task 1: Core, commands and bindings

**Files:**
- Modify: `crates/core/src/write/remote_ops.rs` (`fetch`, new `fetch_all`, `pull`, `push_plan`, new `remote_set_active`, the resolver), `crates/core/src/read/refs.rs` (`Refs.active_remote`), `crates/core/src/write/preview.rs` (templates for the changed Fetch and Pull, `FetchAll`, `RemoteSetActive`, the undo's), `crates/core/src/steps/{mod.rs,spec.rs,engine.rs,refs.rs,record.rs,wrap.rs}` as the registries require (the add-remote change is the pattern: `git log --oneline --all -- crates/core/src/steps | head` and commits `0eb6d14`, `a7bcab7`, `8597f6e`), `src-tauri/src/commands/remote.rs`, `src-tauri/src/lib.rs`, `src/ipc/bindings.ts` (generated), `src/features/steps/words.ts` if kinds are mapped there, every TypeScript fixture that builds a `Refs` (add `active_remote`).
- Create: `crates/core/tests/active_remote.rs`
- Test: that file, plus `crates/core/tests/{remote_ops,undo_refs,steps,preview,read_refs}.rs` where registries and existing expectations change.

**Interfaces:**
- Produces: `Refs.active_remote: Option<String>`; `RepoWriter::remote_set_active(&self, name: &str) -> Result<()>` (step `StepKind::RemoteSetActive`); `RepoWriter::fetch_all(...)` with `fetch`'s signature; commands `remote_set_active(id, name, op_id)` and `fetch_all(id, op_id)` as `remoteSetActive` and `fetchAll` in the bindings; `PushTarget.remote` is the active remote.

- [ ] **Step 1: failing tests in `crates/core/tests/active_remote.rs`** — the resolver (chosen; chosen but removed → `origin`; no `origin` → first by name; none; bad values of Review Focus 2); `refs::list` carries it; `remote_set_active` writes the key, is refused for an unknown name with the sentence, for `-x`, for an empty name; a token-shaped name reaches no step, title or error (the test `remote_add` has is the pattern); undo restores the earlier value and restores "unset"; undo is refused when the key no longer holds what the step wrote; Fetch fetches only the active remote (two bare remotes, a new commit on each: only the active one's remote branch moves) and `fetch_all` both; Push per Review Focus 1 and 4 (assert the remote's refs and `branch.<b>.remote/merge` after); `remote.pushDefault` set to the other remote is ignored; Pull per the Global Constraints (upstream on active; upstream elsewhere; none; local upstream).
- [ ] **Step 2: run them; expected: fail to compile or fail.**
- [ ] **Step 3: implement.** The resolver reads the configuration and the remote names once per call inside the write turn; `refs::list` uses gix. Pass the remote to Git only after the membership check.
- [ ] **Step 4: update the existing tests whose expectations the design changes on purpose** (Fetch fetching every remote; Push's choice order; `There is no remote to push to` with several remotes), each with the design's sentence as the reason in a comment. Change no other expectation.
- [ ] **Step 5: commands, registration, `npm run bindings`, TypeScript fixtures (`active_remote`), `npm run check` exit 0, bench gates.**
- [ ] **Step 6: commit** (by path).

### Task 2: Interface

**Files:**
- Modify: `src/features/refs/RefsPanel.tsx` (a line per remote in the one `layout()`; the chip; menu and double-click), `src/features/refs/RefMenu.tsx` or where a line's menu is built, `src/features/actions/refActions.ts` / `repoActions.ts` / `paletteActions.ts` (the entries, the picker, the tips), `src/features/refs/actions.ts` (the write), `src/features/layout/Workspace.tsx` (wiring), `docs/smoke/milestone-11.md` (a new numbered section before the light theme and the gates, which are renumbered).
- Test: `src/features/refs/RefsPanel.test.tsx`, `src/features/refs/menus.test.tsx`, `src/features/actions/{actions,golden}.test.tsx`, `src/features/palette/palette.test.tsx`, `src/features/remotes/remotes.test.tsx`, `src/features/layout/Workspace.test.tsx`.

**Interfaces:**
- Consumes: `Refs.active_remote`, `Refs.remote_names`, `commands.remoteSetActive(id, name, opId)`, `commands.fetchAll(id, opId)`, `PushTarget.remote`.

- [ ] **Step 1: failing tests** — every configured remote has a line (name; `active` chip on the active one only; `no branches yet` only when empty), branches under their own remote (Review Focus 5), the heading's count still the branches'; the layout's hit test answers null on a remote's line and still finds `Local` lines; the remote line's menu has `Make NAME the active remote` (disabled with the reason on the active one) and running it calls `commands.remoteSetActive` through the write helper with the label; a double-click on a remote's line does the same and nothing on the active one; the palette has `Set the active remote…` (picker lists the remotes; disabled with `Add a remote first: the plus beside REMOTE` when there is none) and `Fetch all remotes` (calls `commands.fetchAll`); the toolbar's tips name the remote and the branch; Push's tip names `PushTarget.remote`.
- [ ] **Step 2: run them; expected: fail.**
- [ ] **Step 3: implement.** One `layout()` still serves the render and the hit test. The remote's line is not a drag source and not a drop target. The chip uses the `HEAD` chip's shape with tokens only.
- [ ] **Step 4: the smoke section** (two bare remotes made in Terminal; make each active in turn; Fetch, Push and Pull observed with `git` in Terminal; undo; both themes).
- [ ] **Step 5: `npm run check` exit 0.**
- [ ] **Step 6: commit** (by path).

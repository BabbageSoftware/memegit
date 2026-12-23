# Add Remote Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A plus button on the left panel's `REMOTE` heading adds a GitHub remote through a small dialog, as an undoable step.

**Architecture:** The address rule and the write live in the core (`GithubRemote::parse`, `RepoWriter::remote_add` as a step with a guarded planner); the references read carries the configured remotes' names; the interface adds a heading button, a dialog, a palette action and three disabled reasons.

**Tech Stack:** Rust (`crates/core`, gix reads, spawned `git` writes), Tauri 2 commands with specta bindings, React 19 + TypeScript + Tailwind 4, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-23-add-remote-design.md`

## Global Constraints

- Accepted addresses, exactly: `https://github.com/OWNER/REPO`, `git@github.com:OWNER/REPO`, `ssh://git@github.com/OWNER/REPO`, each with an optional `.git` and an optional trailing `/`; host in any letter case; `OWNER` and `REPO` of `[A-Za-z0-9._-]`, non-empty.
- Every address refusal starts `This address cannot be added: ` and is a whole sentence ending in a period.
- A password or token never reaches `git remote add`, the operation log or a step's record.
- The remote's name and address are passed to git after `--`.
- Words: plus button `Add remote` (accessible name and title); dialog title `Add a remote`; labels `Name`, `GitHub address`; placeholder `https://github.com/owner/repository.git`; hint while empty `Only GitHub addresses for now: https://github.com/… or git@github.com:…`; hint when accepted `OWNER/REPO on GitHub`; buttons `Add remote`, `Cancel`; write label `Adding remote NAME`; step title `Add remote NAME`; empty remote's line `NAME` then `no branches yet`; disabled reason `Add a remote first: the plus beside REMOTE`; palette entry `Add a remote…` with id `remote.add`.
- Colours only from the theme's tokens; region dividers use `line`; icons from `src/features/icons/icons.tsx` (`PlusIcon` exists).
- No new work on the graph's frame; `refs::list` gains one configuration read and nothing else joins the launch path.
- Checks: `source "$HOME/.cargo/env"`; `npm run bindings`; `npm run check` exit 0.

## Review Focus

1. An address with a token (`https://ghp_x@github.com/o/r`, `https://u:p@github.com/o/r`): refused, and the token is in no log line, no step record, no error detail shown.
2. A name that is an option or a path (`-f`, `--mirror=push`, `a/b`, `..`, empty, 300 characters): refused before git runs, or by git after `--`, never interpreted.
3. Undo after a fetch or after a push set an upstream: refused with a sentence, the remote and its branches intact.
4. Two remotes, the second not named `origin`: added and listed; nothing in Push's choice of remote changes.
5. The heading's fold button after the plus is added: same accessible name (`Remote N`), same `aria-expanded`, same keyboard behaviour; the plus does not fold.

---

### Task 1: Core, commands and bindings

**Files:**
- Create: `crates/core/src/write/github_remote.rs`, `crates/core/tests/remote_add.rs`
- Modify: `crates/core/src/write/remote_ops.rs` (the write; re-export), `crates/core/src/write/mod.rs`, `crates/core/src/write/preview.rs` (`PreviewKey::RemoteAdd`, `PreviewKey::UndoRemoteRemove`, `ALL`, templates, `OPERATIONS`), `crates/core/src/steps/{mod.rs,spec.rs,engine.rs,refs.rs,record.rs,wrap.rs}` as the registries require, `crates/core/src/read/refs.rs` (`Refs.remote_names`), `src-tauri/src/commands/remote.rs`, `src-tauri/src/lib.rs`, `src/ipc/bindings.ts` (generated), `src/features/steps/words.ts` (the step's title/words if the interface maps kinds), every TypeScript fixture that builds a `Refs` value (add `remote_names: []`)
- Test: `crates/core/tests/remote_add.rs`, `crates/core/tests/undo_refs.rs`, `crates/core/tests/steps.rs`, `crates/core/tests/preview.rs`, `crates/core/tests/read_refs.rs`, unit tests in `github_remote.rs`

**Interfaces:**
- Produces (Rust): `pub struct GithubRemote { pub owner: String, pub repo: String, pub url: String }`; `impl GithubRemote { pub fn parse(input: &str) -> Result<GithubRemote> }` (`url` is the address as it will be stored: the input with what `CloneUrl` normalises, never a password); `impl RepoWriter { pub async fn remote_add(&self, name: &str, url: &str) -> Result<()> }`; `Refs { …, pub remote_names: Vec<String> }` (sorted).
- Produces (commands, in `bindings.ts`): `commands.remoteAdd(id: RepoId, name: string, url: string, opId: string | null)`; `commands.githubRemoteCheck(url: string)` answering `{ owner: string; repo: string }` or the refusal as the usual error; type `GithubRepo = { owner: string; repo: string }`.
- Consumes: `CloneUrl::parse` (`clone_url.rs:85`), `refused(msg)` (`write/history_ops.rs`), `self.step(spec, …)` (`steps/wrap.rs:99`), the `branch_config` record and `PreviewKey::UndoConfigAdd` planner as the pattern (`steps/refs.rs:141,247,1219`).

- [ ] **Step 1: Failing unit tests for `GithubRemote::parse`** in `github_remote.rs`: accepted (each gives owner `o`, repo `r`): `https://github.com/o/r`, `https://github.com/o/r.git`, `https://GitHub.com/o/r/`, `git@github.com:o/r.git`, `git@github.com:o/r`, `ssh://git@github.com/o/r.git`; names with `.`, `_`, `-` (`my.org/my_repo-2`). Refused, each error message starting `This address cannot be added: `: `""`, `https://gitlab.com/o/r`, `github-work:o/r.git`, `http://github.com/o/r`, `git://github.com/o/r`, `https://u@github.com/o/r`, `https://u:p@github.com/o/r`, `https://ghp_abc@github.com/o/r`, `root@github.com:o/r`, `ssh://git@github.com:2222/o/r`, `https://github.com/o`, `https://github.com/o/r/tree/main`, `https://github.com//r`, `https://github.com/o/.git`, `https://github.com/o/r?x=1`, `-ohttps://github.com/o/r`, `https://github.com.evil.example/o/r`, `https://evilgithub.com/o/r`. For the three with a user or token: the error's message and detail do not contain `ghp_abc`, `u:p` or `p@`.
- [ ] **Step 2: Run** `cargo test -p memegit-core github_remote` → FAIL (module missing).
- [ ] **Step 3: Implement `GithubRemote::parse`** on `CloneUrl::parse`, then the host, scheme, user and path rules of the Global Constraints. Re-export beside `CloneUrl`.
- [ ] **Step 4: Failing integration tests** in `crates/core/tests/remote_add.rs` (`TestRepo`): `remote_add("origin", "https://github.com/o/r.git")` then `git remote get-url origin` is that address and `refs::list(..).remote_names == ["origin"]`; a second remote `upstream` gives `["origin", "upstream"]`; the same name again is refused with `A remote named "origin" already exists.` and nothing changes; names `-f`, `--mirror=push`, `a/b`, `..`, `""`, a 300-character name: each refused, no remote exists after, and the step list has no changed-nothing step filed as a change; a non-GitHub address is refused with the parse's sentence; the step's title is `Add remote origin`; the operation log's line for the add holds no password for any input the parser accepts.
- [ ] **Step 5: Implement `remote_add`** as a step: `StepKind::RemoteAdd`, `StepArgs` carrying name and address, `title()` arm, `STEPS` entry, `PreviewKey::RemoteAdd` (`git remote add -- <name> <url>`) in `ALL`, templates and `OPERATIONS`; name check before git (`git check-ref-format refs/remotes/<name>/HEAD`, no `/`, not already a remote). Record `remote.<name>.*` before and after for this kind so a refused add is seen as changing nothing.
- [ ] **Step 6: Failing undo tests** in `crates/core/tests/undo_refs.rs`: add then undo → no remote `origin`, step state `Undone`; add, `git remote set-url origin https://github.com/o/other.git`, undo → refused, remote intact; add, create `refs/remotes/origin/main` (as a fetch would), undo → refused, the ref intact; add, `git config branch.main.remote origin`, undo → refused, the setting intact. Each refusal is a whole sentence naming the remote.
- [ ] **Step 7: Implement the planner** (`git remote remove -- <name>` as `PreviewKey::UndoRemoteRemove`) with the three checks; register it in `planner()`, `ALL_KINDS` and `tests/steps.rs` `undone_by_a_planner`.
- [ ] **Step 8: `Refs.remote_names`**: failing test in `crates/core/tests/read_refs.rs` (none → `[]`; two remotes sorted; a remote with no fetched branch is listed), then implement in `read/refs.rs` from gix's remote names (unreadable configuration → `[]`, as `local_name_for_remote` treats it).
- [ ] **Step 9: Commands** `remote_add` (in `commands/remote.rs`, the `branch_rename` shape: `state.writer(id)?`, `run_as_op`, `repo_changed(&app, id, REFS.to_vec())`) and `github_remote_check` (pure: `GithubRemote::parse`, answering owner and repo only); register both in `lib.rs`.
- [ ] **Step 10: Bindings and fixtures.** `npm run bindings`; add `remote_names: []` to every TypeScript value of type `Refs` (search `stashes:` in `src/**/*.test.tsx`, `src/test/`, `src/measure/`); if the interface maps step kinds to words (`src/features/steps/words.ts`), add the new kind. `npx tsc --noEmit` exit 0.
- [ ] **Step 11: Run** `npm run check` → exit 0. Commit by path.

### Task 2: The heading's plus, the dialog, the empty remote, the palette, the toolbar

**Files:**
- Create: `src/features/remotes/AddRemoteDialog.tsx`, `src/features/remotes/AddRemoteDialog.test.tsx`
- Modify: `src/features/refs/RefsPanel.tsx` (heading row; the empty remote's line), `src/features/refs/actions.ts` (`DialogRequest` kind `AddRemote`), `src/features/layout/Workspace.tsx` (mount the dialog; pass the opener to the panel), `src/features/actions/repoActions.ts` (disabled reasons), `src/features/actions/paletteActions.ts` (`remote.add`), `docs/smoke/milestone-11.md` (a section for this), `docs/smoke/milestone-7.md:94-98` only if its terminal step no longer holds
- Test: `src/features/refs/RefsPanel.test.tsx`, `src/features/remotes/AddRemoteDialog.test.tsx`, `src/features/actions/golden.test.tsx`, `src/features/palette/palette.test.tsx`, `src/features/remotes/remotes.test.tsx` (toolbar), `src/features/layout/Workspace.test.tsx`

**Interfaces:**
- Consumes: `commands.remoteAdd`, `commands.githubRemoteCheck`, `Refs.remote_names`, `GithubRepo` (Task 1); `write(bench, label, call, handled?)` (`refs/actions.ts:69`); `Modal` (`layout/Modal.tsx:33`); `PlusIcon`.
- Produces: `DialogRequest` gains `{ kind: "AddRemote" }`; `AddRemoteDialog({ bench, taken: string[], onClose })`; `RefsPanel` prop `onAddRemote: () => void`.

- [ ] **Step 1: Failing panel tests** (`RefsPanel.test.tsx`): the `Remote` heading's fold button keeps its accessible name (`Remote 0`), `aria-expanded` and folding; a sibling button named `Add remote` (one `svg`, title `Add remote`) calls `onAddRemote` and does not fold; Tab reaches fold then plus; with `remote_names: ["origin"]` and no remote branch, a line shows `origin` and `no branches yet`; with `origin/main` present, no such line; the filter keeps or drops that line by the remote's name; folding `Remote` hides it; with 2,000 tags the panel still draws fewer than 100 children.
- [ ] **Step 2: Implement** the heading as a wrapper `div` holding the fold button and, for `Remote` only, the plus button (the structure `Item` uses for `⋯`: `RefsPanel.tsx:361-381`), the count staying at the right; the empty remote's line as an ordinary virtualised line, not draggable, with no `⋯`.
- [ ] **Step 3: Failing dialog tests** (`AddRemoteDialog.test.tsx`, fake timers): title `Add a remote`; `Name` prefilled `origin` when `taken` lacks it, empty otherwise; the hint's three states (empty; accepted `o/r on GitHub` after `githubRemoteCheck` resolves; refused: the error's message, `text-danger`, tied by `aria-describedby`); the check is asked 150 ms after the last change and a late answer for an older value is ignored; `Add remote` disabled while the name is empty, the address is not accepted, or a write runs (with the `Wait for “…” to finish.` line); sending calls `commands.remoteAdd(repoId, "origin", "https://github.com/o/r.git", opId)` through `write` with the label `Adding remote origin`; success closes; a refusal stays open and shows the sentence under `Name` when it is about the name (it contains `remote named` or `not a valid remote name`), else under the address, and is not also raised as a notice (`handled`); Escape and `Cancel` close; focus starts in `GitHub address` when the name is prefilled, in `Name` otherwise.
- [ ] **Step 4: Implement `AddRemoteDialog`** on `Modal` with the existing dialogs' field and button classes (`BranchDialog.tsx:35-113`; the primary button as `NameDialog`'s).
- [ ] **Step 5: Wire it**: `DialogRequest` kind; `Workspace` mounts the dialog with `taken = refsShown?.remote_names ?? []` and passes `onAddRemote`; palette action `remote.add` labelled `Add a remote…`; failing tests first in `Workspace.test.tsx` (plus opens the dialog; a successful add closes it) and `palette.test.tsx`; update `golden.test.tsx` snapshots that list palette actions and say which.
- [ ] **Step 6: Toolbar**: failing tests in `remotes.test.tsx`: with references read and `remote_names` empty, `Fetch`, `Pull`, `Push` are disabled with the title `Add a remote first: the plus beside REMOTE`; with a remote, as today; before the first references read, as today. Implement in `repoActions.ts` (busy still wins).
- [ ] **Step 7: Smoke**: a section in `docs/smoke/milestone-11.md`: a repository with no remote; the three disabled buttons; plus; the hint's states with a GitLab address, a token address, a GitHub address; add; the `no branches yet` line; the receipt; Undo; add again; Push; the line becomes branches; Undo of the add is now refused.
- [ ] **Step 8: Run** `npm run check` → exit 0. Commit by path.

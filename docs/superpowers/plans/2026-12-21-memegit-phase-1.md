# memegit Phase 1 (Local Git Client) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A fast desktop Git client for macOS (Apple Silicon) that opens, browses, and edits local repositories and talks to their remotes, with every speed gate in the spec measured and passing.

**Architecture:** Tauri 2 shell. A Rust crate (`memegit-core`, no Tauri dependency) is the single source of truth: it reads repositories in-process with `gix`, lays out the commit graph, and performs every change by running the real `git` through one write queue per repository. The React interface holds only view state, asks for what is on screen by typed command, and refreshes on change events.

**Tech Stack:** Rust stable, Tauri 2, `gix`, `tokio`, `notify`, `portable-pty`, `tauri-specta`; React, TypeScript, Vite, Tailwind CSS, CodeMirror 6, xterm.js, Vitest.

**Spec:** `docs/superpowers/specs/2026-12-21-memegit-design.md` — read it before any task. Section numbers below (§) refer to it.

## Global Constraints

- Minimum Git 2.35, checked at launch (§5).
- `git` children: explicit argument vector and working directory, never a shell (§7.2).
- Every `git` child gets `GIT_TERMINAL_PROMPT=0`, `GIT_ASKPASS` and `SSH_ASKPASS` = askpass helper path, `SSH_ASKPASS_REQUIRE=force`, `GIT_EDITOR=true`, `GIT_SEQUENCE_EDITOR=true`, `GIT_MERGE_AUTOEDIT=no`, `LC_MESSAGES=C` (§7.2; last three are plan decisions so no editor opens and progress text parses).
- Platform conditionals (`cfg(unix)`, `cfg(target_os)`) appear only under `crates/core/src/platform/` (§5).
- The interface never sends a filesystem path for an operation; it sends a `RepoId` and repo-relative paths. The only path the interface handles is the clone destination returned by `pick_directory` (§8).
- Repo-relative paths are validated with `Repo::resolve_inside` before use (§8).
- No predicted state. After every write command the Tauri layer immediately emits `RepoChanged` with the scopes that command affects, and the interface refetches real data; the file watcher's later event for the same change may cause one redundant refetch (§7.4, and needed for the 100 ms staging gate).
- Destructive actions require confirmation in the interface: discard, hard reset, force delete of an unmerged branch, stash drop, force push. Force push always uses `--force-with-lease` (§7.6).
- Git output and repository content render as text, never as HTML (§8).
- No custom link scheme, no telemetry, no remote scripts; strict CSP (§8).
- Initial interface bundle < 1.5 MB uncompressed; CodeMirror and xterm.js load lazily (§2, §9).
- App identifier `com.memegit.app`. English only. Original visual identity (§4, §9).
- Speed gates (§2), on the fixtures from Task 2: launch < 1.0 s; open repo → first graph rows < 1.0 s; scroll ≥ 95% frames ≤ 16.7 ms and zero blank rows; status < 200 ms; stage/unstage visible < 100 ms; commit diff ≤ 2,000 changed lines < 150 ms; idle memory all processes < 250 MB.
- A gate named in a task must pass before that task's commit. If two focused attempts fail, stop and report to the orchestrator; do not relax the number (§11).
- Tests create real temporary repositories with `git`; no mocked Git in core tests (§11).
- If a named library cannot do what a task needs at its current version, stop and report; do not substitute silently.

## Review Focus

Conditions the spec implies but does not spell out, most likely first. Each is pinned by a named test in the task shown.

1. **Empty repository (no commits, unborn HEAD):** opens, shows an empty graph, status works, first commit succeeds. — Tasks 5, 6, 12.
2. **Awkward paths and text:** file names with spaces, quotes, non-ASCII, and a leading dash; commit messages that are not valid UTF-8. Staging, status, and diff handle them; nothing is misread as an option. — Tasks 7, 10, 12.
3. **Huge and binary files:** a 50 MB file, a binary file, a 5 MB single-line file. Diff returns promptly with a truncated or binary marker; the window never freezes. — Task 7.
4. **Repository changed underneath the app:** a stale `index.lock`, the folder deleted while its tab is open, 10,000 file events from a package install. Clear error, no crash, no refresh storm. — Tasks 10, 11.
5. **Prompt abandoned:** the user cancels a password dialog or closes the app mid-prompt. The Git operation ends with a clear failure and the write queue is released. — Task 17.

---

## File Structure

```
Cargo.toml                      workspace: src-tauri, crates/*
rust-toolchain.toml
package.json  vite.config.ts  tsconfig.json  index.html
crates/core/                    memegit-core — all Git logic, no Tauri
  src/lib.rs  error.rs  repo.rs  oplog.rs  watch.rs  terminal.rs
  src/platform/{mod,unix}.rs    git location, shell env, process kill,
                                prompt transport, default shell, start time
  src/read/{mod,refs,commits,status,diff}.rs
  src/graph/{mod,layout,store,search}.rs
  src/write/{mod,runner,queue,env,progress,patch,index_ops,commit_ops,
             branch_ops,history_ops,stash_ops,conflict_ops,remote_ops}.rs
  src/prompt/{mod,hub}.rs
  tests/common/mod.rs           TestRepo helper
  tests/*.rs  benches/*.rs
crates/askpass/src/main.rs      memegit-askpass helper binary
crates/fixtures/src/main.rs     memegit-fixtures generator binary
src-tauri/
  tauri.conf.json  capabilities/default.json  build.rs
  src/main.rs  lib.rs  state.rs  settings.rs  measure.rs  events.rs
  src/commands/{repo,read,index,history,remote,terminal,misc}.rs
src/                            interface
  main.tsx  App.tsx  styles/theme.css
  ipc/bindings.ts               generated — never edited by hand
  measure/measure.ts
  features/{tabs,refs,graph,commit,diff,changes,conflicts,remotes,
            terminal,oplog,settings,confirm}/
scripts/{measure-launch,measure-memory,measure-scroll,check-bundle}.sh
docs/smoke/milestone-{1..6}.md
```

---

## Milestone 1 — Skeleton

### Task 1: Toolchain, workspace, empty window

**Files:** Create everything in the tree above that is a manifest or entry point: `Cargo.toml`, `rust-toolchain.toml`, `package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`, `crates/core/{Cargo.toml,src/lib.rs,src/error.rs}`, `src-tauri/{Cargo.toml,build.rs,tauri.conf.json,capabilities/default.json,src/main.rs,src/lib.rs}`, `src/{main.tsx,App.tsx,styles/theme.css}`, `scripts/check-bundle.sh`, `.gitignore`.

**Interfaces — Produces:**
```rust
// crates/core/src/error.rs
#[derive(Debug, Clone, serde::Serialize, specta::Type, thiserror::Error)]
#[error("{message}")]
pub struct CoreError { pub kind: ErrorKind, pub message: String, pub detail: Option<String> }
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, specta::Type)]
pub enum ErrorKind { NotARepo, BareRepo, GitMissing, GitTooOld, PathOutsideRepo,
    GitFailed, NotMerged, Cancelled, PromptRefused, Busy, Io, Internal }
pub type Result<T> = std::result::Result<T, CoreError>;
impl CoreError { pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self; }
```
- `npm run check` = `cargo fmt --check && cargo clippy --workspace -- -D warnings && cargo test --workspace && tsc --noEmit && vitest run && scripts/check-bundle.sh`. Every later task ends by running it.
- `npm run bindings` regenerates `src/ipc/bindings.ts` with `tauri-specta`; a Rust test `bindings_are_current` fails when the file is stale.
- Tauri command `app_version() -> String` (proves the typed bridge end to end).

- [ ] **Step 1:** Install Rust (owner approved): `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal && rustup component add clippy rustfmt`. Pin the installed version in `rust-toolchain.toml`.
- [ ] **Step 2:** Write failing checks: Rust test `bindings_are_current`; Vitest `App renders the app name and version from app_version()` with the binding mocked; `scripts/check-bundle.sh` exits non-zero when the entry JS+CSS and their static imports in `dist/` total ≥ 1,500,000 bytes.
- [ ] **Step 3:** Run `npm run check`. Expected: fails (nothing exists).
- [ ] **Step 4:** Scaffold the workspace and app, including Tailwind CSS with every colour defined as a CSS variable in `src/styles/theme.css` under `:root[data-theme="light"]` and `:root[data-theme="dark"]`. `tauri.conf.json`: identifier `com.memegit.app`, product name `memegit`, one window 1280×800 min 950×600, CSP `default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src ipc: http://ipc.localhost`. `capabilities/default.json`: `core:default` and event listen only; no shell, fs, http, or dialog permission for the interface.
- [ ] **Step 5:** Run `npm run check` → PASS. Run `npm run tauri dev`; confirm from its log that the window was created.
- [ ] **Step 6:** Commit: `chore: scaffold tauri workspace`.

### Task 2: Fixture generators

**Files:** Create `crates/fixtures/{Cargo.toml,src/main.rs}`; Test `crates/fixtures/tests/generate.rs`.

**Interfaces — Produces:** binary `memegit-fixtures`:
- `memegit-fixtures history <dir> [--commits 100000] [--merge-ratio 0.2] [--max-live 30] [--refs 2000] [--seed 1]`
- `memegit-fixtures tree <dir> [--files 50000] [--depth 6] [--modified 200] [--seed 1]`
- Conventional location used by every later gate: `target/fixtures/history` and `target/fixtures/tree`. `npm run fixtures` creates both if absent.

- [ ] **Step 1:** Failing tests (small sizes so they run in seconds):
```rust
#[test] fn history_matches_requested_shape() {
    // history <tmp> --commits 2000 --refs 100
    assert_eq!(git(&["rev-list","--all","--count"]), "2000");
    let merges: f64 = git(&["rev-list","--all","--merges","--count"]).parse().unwrap();
    assert!((merges / 2000.0 - 0.2).abs() < 0.03);
    assert_eq!(count_lines(git(&["for-each-ref"])), 100);
}
#[test] fn history_is_deterministic_for_a_seed() { /* two runs → identical `rev-parse HEAD` */ }
#[test] fn tree_has_requested_files_and_modifications() {
    // tree <tmp> --files 3000 --depth 6 --modified 40
    assert_eq!(count_lines(git(&["ls-files"])), 3000);
    assert_eq!(count_lines(git(&["status","--porcelain"])), 40);
}
```
- [ ] **Step 2:** Run `cargo test -p memegit-fixtures` → FAIL.
- [ ] **Step 3:** Implement. Write history through `git fast-import` (one process, streamed) with fixed author dates one minute apart; a seeded generator decides per commit whether to branch, continue, or merge while keeping live branches ≤ `--max-live`. The full 100,000-commit fixture must generate in under 60 s.
- [ ] **Step 4:** Run tests → PASS. Run `npm run fixtures`; confirm both full fixtures exist.
- [ ] **Step 5:** Commit: `feat: add benchmark fixture generators`.

### Task 3: Open a repository, tabs, session

**Files:** Create `crates/core/src/{repo.rs,platform/mod.rs,platform/unix.rs}`, `crates/core/tests/{common/mod.rs,repo.rs}`, `src-tauri/src/{state.rs,settings.rs,events.rs,commands/repo.rs}`, `src/features/tabs/{TabBar.tsx,tabs.test.tsx}`. Modify `src-tauri/src/lib.rs`, `src/App.tsx`.

**Interfaces — Produces:**
```rust
// core
pub struct Repo;                              // Send + Sync, cheap to clone
impl Repo {
    pub fn open(path: &Path) -> Result<Repo>;         // NotARepo, BareRepo
    pub fn init(path: &Path, git: &GitLocation) -> Result<Repo>;
    pub fn workdir(&self) -> &Path;
    pub fn git_dir(&self) -> &Path;
    pub fn name(&self) -> String;                     // workdir folder name
    pub fn head(&self) -> Result<HeadState>;
    pub fn resolve_inside(&self, rel: &str) -> Result<PathBuf>; // PathOutsideRepo
    pub fn gix(&self) -> gix::Repository;             // thread-local handle
}
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub enum HeadState { Branch(String), Detached(String), Unborn(String) }
// core::platform
pub struct GitLocation { pub path: PathBuf, pub version: (u32, u32, u32) }
pub const MIN_GIT: (u32, u32, u32) = (2, 35, 0);
pub fn locate_git() -> Result<GitLocation>;           // GitMissing, GitTooOld
pub fn parse_git_version(s: &str) -> Option<(u32, u32, u32)>;
// tests/common
pub struct TestRepo; impl TestRepo {
    pub fn new() -> Self;  pub fn path(&self) -> &Path;  pub fn repo(&self) -> Repo;
    pub fn write(&self, rel: &str, contents: &[u8]);
    pub fn git(&self, args: &[&str]) -> String;        // panics on failure
    pub fn commit(&self, msg: &str) -> String;         // add -A, commit, returns oid
}
// src-tauri
#[derive(Serialize, specta::Type, Clone, Copy, PartialEq, Eq, Hash)] pub struct RepoId(pub u32);
#[derive(Serialize, specta::Type, Clone)]
pub struct RepoInfo { pub id: RepoId, pub name: String, pub path: String, pub head: HeadState }
pub struct AppState { /* repos, settings, git */ }
impl AppState { pub fn repo(&self, id: RepoId) -> Result<Repo>; }   // NotARepo if closed
// Settings file: <app_config_dir>/settings.json
pub struct Settings { pub theme: Theme, pub recent: Vec<String>, pub open_tabs: Vec<String>, pub active_tab: usize }
pub enum Theme { System, Light, Dark }
```
Commands: `startup_check() -> Result<(), CoreError>` (Git present and new enough), `repo_open_dialog() -> Option<RepoInfo>` (native folder dialog opened from Rust), `repo_open_recent(index: usize) -> RepoInfo`, `repo_init_dialog() -> Option<RepoInfo>`, `repo_close(id)`, `session_restore() -> SessionState { tabs: Vec<RepoInfo>, active: usize, recent: Vec<String> }`, `tab_activate(id)`.

- [ ] **Step 1:** Failing tests:
```rust
#[test] fn open_rejects_a_plain_folder()  { assert_eq!(Repo::open(tmp.path()).unwrap_err().kind, ErrorKind::NotARepo); }
#[test] fn open_rejects_a_bare_repository() { /* git init --bare → ErrorKind::BareRepo */ }
#[test] fn open_from_a_subfolder_finds_the_root() { /* workdir() == repo root */ }
#[test] fn resolve_inside_rejects_escapes() {
    for p in ["../x", "/etc/passwd", "a/../../x", "a/\0b"] {
        assert_eq!(r.resolve_inside(p).unwrap_err().kind, ErrorKind::PathOutsideRepo);
    }
    assert!(r.resolve_inside("dir/file name.txt").is_ok());
}
#[test] fn resolve_inside_rejects_a_symlink_that_leaves_the_repo() { /* link → /tmp */ }
#[test] fn head_reports_branch_detached_and_unborn() { /* three repos, three variants */ }
#[test] fn parses_git_versions() {
    assert_eq!(parse_git_version("git version 2.54.0 (Apple Git-157)"), Some((2,54,0)));
    assert_eq!(parse_git_version("git version 2.35.1.windows.2"), Some((2,35,1)));
    assert_eq!(parse_git_version("nonsense"), None);
}
#[test] fn settings_survive_a_corrupt_file() { /* garbage file → defaults loaded, original kept as settings.json.bad */ }
#[test] fn settings_write_is_atomic() { /* temp file + rename; no partial file observable */ }
```
Vitest: `TabBar shows restored tabs and marks the active one`; `closing the active tab activates its neighbour`; `a deleted repository in session_restore is dropped with a notice, not an error`.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. `session_restore` skips paths that no longer open and removes them from settings. Opening an already-open path activates its tab instead of duplicating it. `startup_check` failure renders a full-window message naming the minimum version `2.35`.
- [ ] **Step 4:** Run `npm run check` → PASS.
- [ ] **Step 5:** Commit: `feat: open repositories in tabs with session restore`.

### Task 4: Measurement harness

**Files:** Create `src-tauri/src/measure.rs`, `src/measure/measure.ts`, `scripts/{measure-launch,measure-memory,measure-scroll}.sh`, `docs/smoke/milestone-1.md`. Modify `crates/core/src/platform/{mod,unix}.rs`, `src-tauri/src/lib.rs`, `src/main.tsx`.

**Interfaces — Produces:**
- CLI: `memegit --measure <out.json> [--repo <path>] [--scroll]`. With `--measure` the app records, writes the file, and exits by itself.
- `platform::process_start_time() -> std::time::SystemTime` (the OS's record of when this process was created, so launch time includes everything before `main`).
- Command `measure_mark(name: MeasureMark, extra: Option<ScrollStats>)`; `enum MeasureMark { FirstFrame, FirstGraphRows, ScrollDone }`; `struct ScrollStats { frames: u32, over_budget: u32, blank_rows: u32, p95_ms: f32 }`.
- TS: `markFirstFrame()`, `markFirstGraphRows()`, `runScrollScript(el): Promise<ScrollStats>` (used by Task 8).
- Output JSON keys: `launch_ms`, `first_graph_ms`, `scroll` (object or null).
- `scripts/measure-launch.sh` → runs the release build 5 times, prints first and median `launch_ms`, exits non-zero if median ≥ 1000.
- `scripts/measure-memory.sh <repo>` → launches, waits 30 s, prints total MB, exits non-zero if ≥ 250.
- `scripts/measure-scroll.sh` → runs with `--repo target/fixtures/history --scroll`, exits non-zero on any blank row, < 95% frames within 16.7 ms, or `first_graph_ms` ≥ 1000. (Meaningful from Task 8.)

- [ ] **Step 1:** Failing tests: Rust `process_start_time_is_before_now_and_within_a_minute`; Rust `measure_file_has_launch_ms_after_first_frame_mark`; a shell self-test `scripts/measure-memory.sh --self-test` that sums a known set of PIDs.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. Memory: on macOS the web view's helper processes (`com.apple.WebKit.WebContent`, `.GPU`, `.Networking`) are **not** children of the app. Attribute them by snapshotting those process IDs before launch and summing resident memory of the app plus every such process that appeared after. The script must refuse to run while Safari or another WebKit app is starting processes (compare two snapshots one second apart before launch).
- [ ] **Step 4:** `npm run tauri build`, then `scripts/measure-launch.sh` → median < 1000 ms. `scripts/measure-memory.sh target/fixtures/history` → < 250 MB. Record both numbers in the commit message.
- [ ] **Step 5:** Write `docs/smoke/milestone-1.md` (owner checklist: launch, open a repo by dialog, second tab, close, relaunch restores tabs, open a non-repo folder shows a clear message).
- [ ] **Step 6:** `npm run check` → PASS. Commit: `feat: add launch, memory and scroll measurement`.

---

## Milestone 2 — History

### Task 5: References and commit details

**Files:** Create `crates/core/src/read/{mod,refs,commits}.rs`, `crates/core/tests/read_refs.rs`, `src-tauri/src/commands/read.rs`.

**Interfaces — Produces:**
```rust
#[derive(Serialize, specta::Type, Clone, PartialEq, Debug)]
pub enum RefKind { Head, Local, Remote, Tag }
pub struct RefLabel { pub name: String, pub kind: RefKind }       // short name, e.g. "main", "origin/main", "v1.0"
pub struct BranchInfo { pub name: String, pub oid: String, pub upstream: Option<String>, pub ahead: u32, pub behind: u32, pub is_head: bool }
pub struct Refs { pub head: HeadState, pub locals: Vec<BranchInfo>, pub remotes: Vec<RefLabel>, pub tags: Vec<RefLabel>, pub stashes: Vec<StashInfo> }
pub struct StashInfo { pub index: u32, pub message: String, pub oid: String }
pub struct Person { pub name: String, pub email: String }
pub struct FileChange { pub path: String, pub old_path: Option<String>, pub kind: ChangeKind }
pub enum ChangeKind { Added, Modified, Deleted, Renamed, TypeChanged, Untracked, Conflicted }
pub struct CommitDetails { pub oid: String, pub message: String, pub author: Person, pub committer: Person,
    pub time: i64, pub parents: Vec<String>, pub files: Vec<FileChange> }   // files vs first parent
pub fn read::refs::list(repo: &Repo) -> Result<Refs>;
pub fn read::commits::details(repo: &Repo, oid: &str) -> Result<CommitDetails>;
```
Commands: `refs_list(id) -> Refs`, `commit_details(id, oid) -> CommitDetails`.

- [ ] **Step 1:** Failing tests: `lists_locals_remotes_tags_and_stashes`; `ahead_behind_counts_against_upstream` (2 ahead, 1 behind); `details_of_a_root_commit_lists_all_files_as_added`; `details_of_a_merge_diffs_against_first_parent`; `details_detects_a_rename`; **Review Focus 1** `empty_repository_lists_no_refs_and_unborn_head` (`head == Unborn("main")`, all lists empty, no error); **Review Focus 2** `non_utf8_commit_message_is_decoded_lossily_not_rejected`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement with `gix`. **Step 4:** `npm run check` → PASS.
- [ ] **Step 5:** Commit: `feat: read references and commit details`.

### Task 6: Commit graph layout and store

**Files:** Create `crates/core/src/graph/{mod,layout,store,search}.rs`, `crates/core/tests/graph.rs`, `crates/core/benches/graph.rs`. Modify `src-tauri/src/commands/read.rs`, `src-tauri/src/events.rs`.

**Interfaces — Produces:**
```rust
pub struct Edge { pub from: u16, pub to: u16, pub color: u16 }   // lane at this row's bottom → lane at next row's top
pub struct GraphRow { pub oid: String, pub lane: u16, pub color: u16, pub edges: Vec<Edge>,
    pub is_merge: bool, pub summary: String, pub author: String, pub time: i64, pub refs: Vec<RefLabel> }
#[derive(Clone, Copy)] pub struct GraphLen { pub known: u32, pub complete: bool }
pub struct GraphStore;
impl GraphStore {
    pub fn start(repo: &Repo, on_progress: impl Fn(GraphLen) + Send + 'static) -> GraphStore; // returns at once; walks in a thread
    pub fn len(&self) -> GraphLen;
    pub fn rows(&self, start: u32, end: u32) -> Vec<GraphRow>;   // clamped to known
    pub fn index_of(&self, oid: &str) -> Option<u32>;
    pub fn search(&self, query: &str) -> Vec<u32>;               // ascending row indexes
}
```
Walk starts from HEAD, all local and remote branches, and all tags. Commands: `graph_rows(id, start, end) -> Vec<GraphRow>`, `graph_len(id) -> GraphLen`, `graph_search(id, query) -> Vec<u32>`. Event `GraphProgress { id: RepoId, known: u32, complete: bool }`, throttled to at most 10 per second. The Tauri layer creates the store on `repo_open` and replaces it when references change (Task 10 wires the trigger).

- [ ] **Step 1:** Failing tests:
```rust
#[test] fn linear_history_uses_one_lane() { /* 5 commits → every row.lane == 0, edges == [Edge{from:0,to:0,..}] except last */ }
#[test] fn children_always_precede_parents() { /* on history fixture --commits 3000: index_of(c) < index_of(p) for every parent p */ }
#[test] fn merge_row_has_an_edge_to_each_parent_lane() { /* branch + merge: is_merge, two edges leaving row.lane */ }
#[test] fn lanes_are_reused_after_a_branch_ends() { /* max lane over 3000-commit fixture ≤ 31 (max-live 30) */ }
#[test] fn rows_carry_ref_labels() { /* tip of main: refs contains Head and Local("main") */ }
#[test] fn rows_are_clamped_to_known_length() { /* rows(known, known+50) == [] */ }
#[test] fn empty_repository_yields_a_complete_empty_graph() { /* Review Focus 1: len == {0, true} */ }
#[test] fn search_matches_message_author_and_hash_prefix() {
    /* case-insensitive substring on full message and author name/email; ≥ 4-char hex prefix on oid */ }
```
Benchmark gates in `benches/graph.rs` against `target/fixtures/history`, asserted by `cargo bench -p memegit-core --bench graph -- --gate`: first 2,000 rows available < 150 ms after `start`; full layout complete < 1,500 ms; `rows(50_000, 50_200)` < 2 ms; `search("needle")` < 300 ms.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. The lane algorithm is yours (§12); the tests above are the contract. Keep per-commit memory small: this store is the main contributor to the 250 MB gate.
- [ ] **Step 4:** Tests PASS, bench gate PASS, `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: incremental commit graph layout`.

### Task 7: Diffs

**Files:** Create `crates/core/src/read/diff.rs`, `crates/core/tests/diff.rs`, `crates/core/benches/diff.rs`. Modify `src-tauri/src/commands/read.rs`.

**Interfaces — Produces:**
```rust
pub enum LineKind { Context, Add, Del }
pub struct DiffLine { pub kind: LineKind, pub old_no: Option<u32>, pub new_no: Option<u32>, pub text: String, pub no_newline: bool }
pub struct Hunk { pub old_start: u32, pub old_lines: u32, pub new_start: u32, pub new_lines: u32, pub lines: Vec<DiffLine> }
pub enum DiffBody { Text(Vec<Hunk>), Binary, TooLarge { bytes: u64 } }
pub struct FileDiff { pub path: String, pub old_path: Option<String>, pub kind: ChangeKind,
    pub body: DiffBody, pub truncated: bool, pub crlf: bool }
pub const MAX_DIFF_BYTES: u64 = 8 * 1024 * 1024;    // either side larger → TooLarge
pub const MAX_DIFF_LINES: usize = 20_000;            // beyond → truncated = true
pub const MAX_LINE_CHARS: usize = 5_000;             // longer lines cut, with an ellipsis
pub fn read::diff::commit_file(repo: &Repo, oid: &str, path: &str) -> Result<FileDiff>;   // vs first parent
pub enum WorktreeSide { Unstaged, Staged }           // index↔worktree, HEAD↔index
pub fn read::diff::worktree_file(repo: &Repo, path: &str, side: WorktreeSide) -> Result<FileDiff>;
```
Three lines of context. Commands: `diff_commit_file(id, oid, path)`, `diff_worktree_file(id, path, side)`.

- [ ] **Step 1:** Failing tests: `modified_file_yields_expected_hunk_numbers`; `added_and_deleted_files`; `renamed_file_reports_old_path`; `untracked_file_diffs_as_all_added`; `missing_trailing_newline_is_flagged`; `crlf_file_sets_crlf_and_strips_cr_from_text`; **Review Focus 3** `binary_file_is_binary_not_text`, `fifty_megabyte_file_is_too_large_and_returns_under_50ms`, `five_megabyte_single_line_is_cut_to_max_line_chars`, `thirty_thousand_changed_lines_are_truncated`; **Review Focus 2** `path_with_spaces_quotes_and_unicode_round_trips`.
  Bench gate: commit diff with 2,000 changed lines < 80 ms.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement with `gix`. **Step 4:** Tests, bench gate, `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: read file diffs with size guards`.

### Task 8: Graph and references interface

**Files:** Create `src/features/graph/{GraphCanvas.tsx,rowCache.ts,draw.ts,rowCache.test.ts,GraphCanvas.test.tsx}`, `src/features/refs/{RefsPanel.tsx,RefsPanel.test.tsx}`, `src/ipc/events.ts`. Modify `src/App.tsx`, `src/measure/measure.ts`.

**Interfaces — Consumes:** `graph_rows`, `graph_len`, `GraphProgress`, `refs_list`, `markFirstGraphRows`, `runScrollScript`.
**Produces:** `rowCache` — `createRowCache(id, fetch): { get(index): GraphRow | undefined; ensure(start, end): void; invalidate(): void }`, fetching in pages of 500 with one page of look-ahead each side. `<GraphCanvas repoId selectedOid onSelect(oid) />`. `<RefsPanel repoId onJump(oid) />`. App layout per §7.8 with resizable panes. Row height 24 px.

- [ ] **Step 1:** Failing tests: `rowCache requests each page once and serves from memory after`; `rowCache.ensure prefetches one page either side`; `invalidate drops pages and refetches the visible range`; `GraphCanvas asks only for rows in the viewport plus look-ahead`; `clicking a row calls onSelect with its oid`; `RefsPanel groups Local, Remote, Tags, Stashes and marks HEAD`; `ref names render as text` (a branch named `<img src=x>` appears literally).
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. One `<canvas>` for lanes and text of visible rows, redrawn in `requestAnimationFrame`; a row whose data has not arrived counts as blank for the scroll script, so prefetch must stay ahead of the script's speed (the script scrolls the whole fixture in 20 s). Call `markFirstGraphRows()` after the first frame that draws real rows.
- [ ] **Step 4:** `npm run check` PASS. `npm run tauri build && scripts/measure-scroll.sh` → PASS (zero blank rows, ≥ 95% frames ≤ 16.7 ms, `first_graph_ms` < 1000).
- [ ] **Step 5:** Commit: `feat: virtualised commit graph and references panel`.

### Task 9: Commit details and diff view

**Files:** Create `src/features/commit/{CommitDetails.tsx,CommitDetails.test.tsx}`, `src/features/diff/{DiffView.tsx,DiffEditor.tsx,toDocument.ts,toDocument.test.ts}`, `docs/smoke/milestone-2.md`. Modify `src/App.tsx`, `scripts/measure-scroll.sh` (add a diff timing).

**Interfaces — Produces:** `<DiffView diff: FileDiff />` (read-only here; Task 13 adds staging modes). `MeasureMark::DiffShown` and output key `diff_ms`. `toDocument(diff): { text: string; lineMeta: LineMeta[] }` mapping a `FileDiff` to one CodeMirror document with per-line decoration data. `DiffEditor.tsx` is the only file importing CodeMirror and is loaded with `React.lazy`.

- [ ] **Step 1:** Failing tests: `toDocument emits one line per DiffLine with matching meta`; `Binary and TooLarge bodies render a notice, not an editor`; `truncated diffs show a truncation notice`; `CommitDetails lists files and requests a diff on click`; `commit message renders as text`. Extend the measure run: selecting the fixture's 2,000-line commit records `diff_ms` (click → editor painted) and fails at ≥ 150.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement.
- [ ] **Step 4:** `npm run check` PASS (bundle gate proves CodeMirror is not in the entry chunk). Measure run PASS. `scripts/measure-memory.sh target/fixtures/history` PASS.
- [ ] **Step 5:** Write `docs/smoke/milestone-2.md`. Commit: `feat: commit details and diff view`.

---

## Milestone 3 — Working changes

### Task 10: Status and change detection

**Files:** Create `crates/core/src/read/status.rs`, `crates/core/src/watch.rs`, `crates/core/tests/{status.rs,watch.rs}`, `crates/core/benches/status.rs`. Modify `src-tauri/src/{state.rs,events.rs,commands/read.rs}`.

**Interfaces — Produces:**
```rust
pub enum OpKind { Merge, Rebase, CherryPick, Revert }
pub struct Status { pub staged: Vec<FileChange>, pub unstaged: Vec<FileChange>,   // unstaged includes Untracked
    pub conflicted: Vec<String>, pub in_progress: Option<OpKind> }
pub fn read::status::status(repo: &Repo) -> Result<Status>;
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, specta::Type)]
pub enum ChangeScope { Worktree, Index, Refs }
pub struct Watcher;   // dropping it stops watching
pub fn watch::watch(repo: &Repo, on_change: impl Fn(Vec<ChangeScope>) + Send + 'static) -> Result<Watcher>;
pub fn watch::classify(git_dir: &Path, workdir: &Path, changed: &Path) -> Option<ChangeScope>; // pure; None = ignore
```
Command `status(id) -> Status`. Event `RepoChanged { id: RepoId, scopes: Vec<ChangeScope> }`. On `Refs` the Tauri layer replaces that repository's `GraphStore`. If the workdir disappears the watcher emits `RepoGone { id }` and the tab shows a "folder is missing" state with a Close button.

- [ ] **Step 1:** Failing tests: `staged_unstaged_and_untracked_are_separated`; `a_file_can_be_both_staged_and_unstaged`; `renames_are_detected_in_the_index`; `conflicted_paths_are_listed_once`; `in_progress_reports_each_operation` (merge, rebase, cherry-pick, revert); `ignored_files_are_absent`; **Review Focus 2** `paths_with_spaces_quotes_newline_and_leading_dash_are_exact`; `classify_sorts_paths` (`.git/index`→Index; `.git/HEAD`, `.git/refs/heads/x`, `.git/packed-refs`, `.git/MERGE_HEAD`→Refs; `.git/objects/ab/cd`, `.git/index.lock`→None; `src/a.rs`→Worktree); `ignored_directory_changes_do_not_fire`; **Review Focus 4** `ten_thousand_events_produce_at_most_three_callbacks`, `deleting_the_workdir_reports_gone_without_panicking`.
  Bench gate on `target/fixtures/tree`: `status` < 150 ms. Benchmark both `gix` status and `git status --porcelain=v2 -z`; ship whichever is faster and say which in the commit message (§12).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Tests, bench gate, `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: working tree status and change detection`.

### Task 11: Git runner, write queue, shell environment, operation log

**Files:** Create `crates/core/src/write/{mod,runner,queue,env}.rs`, `crates/core/src/oplog.rs`, `crates/core/tests/runner.rs`. Modify `crates/core/src/platform/{mod,unix}.rs`, `src-tauri/src/{state.rs,events.rs,commands/misc.rs}`.

**Interfaces — Produces:**
```rust
// platform
pub fn login_shell_env(timeout: Duration) -> Result<HashMap<String, String>>;   // `$SHELL -ilc`, output between markers
pub fn kill_tree(child: &mut tokio::process::Child);                            // whole process group
// write::env
pub struct EnvSource;  impl EnvSource {
    pub fn start() -> EnvSource;                     // begins lookup in background; 5 s timeout (§7.2)
    pub async fn get(&self) -> Arc<HashMap<String, String>>;   // waits; falls back to inherited env
    pub fn fell_back(&self) -> bool; }
// oplog
pub struct OpLogEntry { pub seq: u64, pub command: String, pub started_ms: i64, pub duration_ms: u32,
    pub exit_code: Option<i32>, pub output: String }
pub struct OpLog;  impl OpLog { pub fn new(on_add: impl Fn(&OpLogEntry) + Send + Sync + 'static) -> OpLog;
    pub fn list(&self) -> Vec<OpLogEntry>;  pub fn add_redaction(&self, secret: String); }   // keeps last 500
// write::runner
pub struct GitCmd { pub args: Vec<String>, pub stdin: Option<Vec<u8>>, pub ok_codes: Vec<i32>,
    pub on_stderr_line: Option<Box<dyn Fn(&str) + Send>>, pub extra_env: Vec<(String, String)> }
impl GitCmd { pub fn new<I, S>(args: I) -> GitCmd where I: IntoIterator<Item = S>, S: Into<String>; }
pub struct GitOutput { pub code: i32, pub stdout: Vec<u8>, pub stderr: String }
pub struct CancelToken;  impl CancelToken { pub fn new() -> Self; pub fn cancel(&self); }
pub struct GitRunner;  impl GitRunner {
    pub fn new(git: GitLocation, env: EnvSource, oplog: Arc<OpLog>, askpass: Option<PathBuf>) -> GitRunner;
    pub async fn run(&self, cwd: &Path, cmd: GitCmd, cancel: &CancelToken) -> Result<GitOutput>; }  // GitFailed, Cancelled
// write::queue
pub struct RepoWriter;  impl RepoWriter {             // one per open repository
    pub fn new(repo: Repo, runner: Arc<GitRunner>) -> RepoWriter;
    pub async fn run(&self, cmd: GitCmd) -> Result<GitOutput>;                    // serialised
    pub async fn run_cancellable(&self, cmd: GitCmd, cancel: &CancelToken) -> Result<GitOutput>;
    pub fn repo(&self) -> &Repo; }
```
`AppState::writer(id) -> Result<Arc<RepoWriter>>`. Commands `oplog_list() -> Vec<OpLogEntry>`; event `OpLogAdded(OpLogEntry)`. `GitFailed` errors carry Git's stderr in `detail`.

- [ ] **Step 1:** Failing tests: `runs_git_and_captures_stdout_stderr_and_code`; `sets_every_required_environment_variable` (run `git -c alias.e='!env' e`, assert each variable from Global Constraints); `non_zero_exit_is_git_failed_with_stderr_in_detail`; `ok_codes_allow_expected_non_zero`; `writes_on_one_repo_never_overlap` (two hooks that record start/end timestamps); `cancel_kills_the_child_and_its_children_within_one_second` (hook sleeps 60 s, spawns a grandchild); `a_hook_sees_the_login_shell_path` (stub shell prints a PATH containing a temp dir holding a marker tool; pre-commit hook calls the tool); `env_lookup_timeout_falls_back_and_logs` ; `oplog_records_each_command_and_redacts_registered_secrets`; `arguments_are_never_interpreted_by_a_shell` (argument `$(touch pwned); x` creates no file); **Review Focus 4** `stale_index_lock_fails_with_a_clear_message_and_frees_the_queue` (message names `index.lock`; a following command still runs).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: git runner with per-repository write queue`.

### Task 12: Staging, discarding, committing

**Files:** Create `crates/core/src/write/{patch,index_ops,commit_ops}.rs`, `crates/core/tests/{patch.rs,index_ops.rs}`, `src-tauri/src/commands/index.rs`.

**Interfaces — Produces:**
```rust
pub struct LineSelection { pub hunk: u32, pub lines: Vec<u32> }   // indexes into Hunk.lines; only Add/Del indexes are meaningful
pub fn write::patch::build(diff: &FileDiff, selection: &[LineSelection], reverse: bool) -> Result<String>;
impl RepoWriter {
    pub async fn stage(&self, paths: &[String]) -> Result<()>;
    pub async fn unstage(&self, paths: &[String]) -> Result<()>;
    pub async fn stage_lines(&self, path: &str, selection: &[LineSelection]) -> Result<()>;    // git apply --cached
    pub async fn unstage_lines(&self, path: &str, selection: &[LineSelection]) -> Result<()>;  // git apply --cached --reverse
    pub async fn discard(&self, paths: &[String]) -> Result<()>;      // tracked: restore; untracked: delete
    pub async fn commit(&self, message: &str, amend: bool) -> Result<String>;   // new oid
}
```
Commands mirror these: `stage`, `unstage`, `stage_lines`, `unstage_lines`, `discard`, `commit`, each taking `id: RepoId` first. Paths always follow a `--` separator.

- [ ] **Step 1:** Failing tests: `stage_then_unstage_round_trips_status`; `stage_one_hunk_of_two_leaves_the_other_unstaged`; `stage_single_added_line_among_several`; `stage_single_deleted_line_keeps_others_as_context`; `unstage_lines_reverses_stage_lines`; `partial_stage_of_a_new_untracked_file`; `partial_stage_preserves_crlf`; `partial_stage_handles_missing_trailing_newline`; `line_staging_a_binary_file_is_refused`; `discard_restores_tracked_and_deletes_untracked`; `commit_returns_oid_and_runs_hooks`; `amend_keeps_parent_and_changes_oid`; `failing_pre_commit_hook_surfaces_its_output`; `commit_with_empty_message_is_refused`; `gpg_signing_failure_adds_the_pinentry_hint` (fake `gpg.program` that prints `gpg: signing failed: Inappropriate ioctl for device` and exits 1 → error `message` ends with `Install a graphical pinentry (for example pinentry-mac) to sign commits from memegit.`); **Review Focus 1** `first_commit_in_an_empty_repository`; **Review Focus 2** `staging_a_file_named_dash_dash_force_and_one_with_quotes` (file literally named `--force`).
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. `patch::build` rule: within a selected hunk, unselected `Add` lines are dropped and unselected `Del` lines become context (swapped when `reverse`); hunk header counts are recomputed.
- [ ] **Step 4:** `npm run check` PASS. **Step 5:** Commit: `feat: stage, discard and commit`.

### Task 13: Working changes interface

**Files:** Create `src/features/changes/{ChangesPanel.tsx,CommitBox.tsx,changes.test.tsx}`, `src/features/oplog/Notice.tsx`, `src/features/confirm/{ConfirmDialog.tsx,confirm.ts}`, `src/features/diff/{selection.ts,selection.test.ts}`, `docs/smoke/milestone-3.md`. Modify `src/features/diff/{DiffView.tsx,DiffEditor.tsx}`, `src/App.tsx`, `src/measure/measure.ts`.

**Interfaces — Consumes:** `status`, `RepoChanged`, `diff_worktree_file`, Task 12 commands.
**Produces:** `confirm(opts: { title: string; body: string; action: string; danger: true }): Promise<boolean>` — used by every destructive action in later tasks. `notifyError(err: CoreError): void` in `src/features/oplog/Notice.tsx` — shows `message` and, when present, `detail`, as text; every later interface task reports failures through it. `<DiffView>` gains `mode: 'view' | 'stage' | 'unstage'` and `onApply(selection: LineSelection[])`. `MeasureMark::StageShown` and output key `stage_ms`. `selectionFromRange(meta: LineMeta[], fromLine, toLine): LineSelection[]`.

- [ ] **Step 1:** Failing tests: `ChangesPanel lists unstaged and staged separately with counts`; `refetches status only when RepoChanged includes Worktree or Index`; `clicking Stage on a file calls stage with its path`; `selecting lines in the diff and pressing Stage calls stage_lines with the matching LineSelection`; `selectionFromRange ignores context lines`; `Discard asks for confirmation and does nothing on cancel`; `Commit is disabled with nothing staged or an empty message`; `Amend prefills the last message`; `a failed commit shows Git's output`. Measure run addition: `stage_ms` (click → staged list repainted) fails at ≥ 100.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` and measure run PASS.
- [ ] **Step 5:** Write `docs/smoke/milestone-3.md`. Commit: `feat: working changes panel with line staging`.

---

## Milestone 4 — Branches and history edits

### Task 14: Branch, history, and stash operations

**Files:** Create `crates/core/src/write/{branch_ops,history_ops,stash_ops}.rs`, `crates/core/tests/{branch_ops.rs,history_ops.rs,stash_ops.rs}`, `src-tauri/src/commands/history.rs`.

**Interfaces — Produces:**
```rust
pub enum ResetMode { Soft, Mixed, Hard }
pub enum OpOutcome { Done, Conflicts }             // Conflicts = stopped; see Task 15
impl RepoWriter {
    pub async fn branch_create(&self, name: &str, start: &str, checkout: bool) -> Result<()>;
    pub async fn branch_switch(&self, name: &str) -> Result<()>;      // also accepts a remote branch → creates tracking local
    pub async fn checkout_detached(&self, oid: &str) -> Result<()>;
    pub async fn branch_rename(&self, old: &str, new: &str) -> Result<()>;
    pub async fn branch_delete(&self, name: &str, force: bool) -> Result<()>;   // NotMerged when !force and unmerged
    pub async fn merge(&self, rev: &str) -> Result<OpOutcome>;
    pub async fn rebase(&self, onto: &str) -> Result<OpOutcome>;
    pub async fn cherry_pick(&self, oid: &str) -> Result<OpOutcome>;
    pub async fn revert(&self, oid: &str) -> Result<OpOutcome>;
    pub async fn reset(&self, oid: &str, mode: ResetMode) -> Result<()>;
    pub async fn stash_save(&self, message: Option<&str>) -> Result<()>;        // includes untracked
    pub async fn stash_apply(&self, index: u32) -> Result<OpOutcome>;
    pub async fn stash_pop(&self, index: u32) -> Result<OpOutcome>;
    pub async fn stash_drop(&self, index: u32) -> Result<()>;
}
```
Commands of the same names with `id` first. Branch names are validated with `git check-ref-format --branch` before use.

- [ ] **Step 1:** Failing tests: one success test per method, plus `delete_unmerged_without_force_is_not_merged`; `switch_with_conflicting_local_changes_fails_and_changes_nothing`; `switching_to_a_remote_branch_creates_a_tracking_branch`; `merge_fast_forwards_when_possible`; `merge_with_conflict_returns_conflicts`; `rebase_with_conflict_returns_conflicts`; `cherry_pick_and_revert_with_conflict_return_conflicts`; `reset_hard_discards_and_soft_keeps_index`; `stash_save_includes_untracked_files`; `stash_pop_with_conflict_keeps_the_stash`; `invalid_branch_name_is_refused_before_git_runs` (`"a..b"`, `"-x"`, `"a b"`); `branch_named_like_an_option_is_never_parsed_as_one`; `operations_on_detached_head_work` (create branch from detached, merge into detached).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: branch, merge, rebase, reset and stash operations`.

### Task 15: Stopped operations and conflicts

**Files:** Create `crates/core/src/write/conflict_ops.rs`, `crates/core/tests/conflict_ops.rs`. Modify `src-tauri/src/commands/history.rs`.

**Interfaces — Produces:**
```rust
pub enum ConflictSide { Ours, Theirs }             // Git's own meaning; the interface relabels (Task 16)
impl RepoWriter {
    pub async fn op_continue(&self) -> Result<OpOutcome>;   // per Status.in_progress
    pub async fn op_skip(&self) -> Result<OpOutcome>;       // Rebase, CherryPick, Revert only; else GitFailed
    pub async fn op_abort(&self) -> Result<()>;
    pub async fn conflict_take(&self, path: &str, side: ConflictSide) -> Result<()>;   // checkout side + add
    pub async fn conflict_mark_resolved(&self, path: &str) -> Result<()>;              // add
    pub async fn file_write(&self, path: &str, contents: &str) -> Result<()>;          // via resolve_inside
}
pub fn read::file_text(repo: &Repo, path: &str) -> Result<String>;   // worktree file; TooLarge/Binary → CoreError Io with message
```
Commands: `op_continue`, `op_skip`, `op_abort`, `conflict_take`, `conflict_mark_resolved`, `file_read`, `file_write`.

- [ ] **Step 1:** Failing tests: for each of merge, rebase, cherry-pick, revert — `abort_restores_the_pre_operation_head` and `resolve_all_then_continue_completes`; `continue_with_unresolved_files_fails_and_stays_in_progress`; `rebase_skip_drops_the_conflicting_commit`; `skip_during_merge_is_refused`; `take_ours_and_take_theirs_produce_the_right_content`; `take_side_on_a_delete_modify_conflict`; `mark_resolved_clears_the_path_from_conflicted`; `file_write_outside_the_repo_is_refused`; `multi_step_rebase_stops_again_at_the_next_conflict`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: continue, skip, abort and resolve conflicts`.

### Task 16: Branch, stash, and conflict interface

**Files:** Create `src/features/refs/{RefMenu.tsx,BranchDialog.tsx}`, `src/features/graph/CommitMenu.tsx`, `src/features/conflicts/{ConflictBanner.tsx,ConflictEditor.tsx,labels.ts,conflicts.test.tsx}`, `src/features/remotes/Toolbar.tsx` (Branch and Stash buttons only in this task), `docs/smoke/milestone-4.md`. Modify `src/features/refs/RefsPanel.tsx`, `src/features/changes/ChangesPanel.tsx`, `src/App.tsx`.

**Interfaces — Produces:** `sideLabels(op: OpKind): { ours: string; theirs: string }` → Merge, CherryPick, Revert: `{ ours: "Current branch", theirs: "Incoming change" }`; Rebase: `{ ours: "Branch being rebased onto", theirs: "Your commit" }`.

- [ ] **Step 1:** Failing tests: `ref menu offers switch, merge, rebase, rename, delete for a local branch`; `commit menu offers cherry-pick, revert, reset (three modes), new branch here, checkout`; `hard reset, stash drop and force delete each ask for confirmation`; `deleting an unmerged branch shows the NotMerged explanation and offers a confirmed force delete`; `ConflictBanner appears when Status.in_progress is set and shows Skip only for rebase, cherry-pick, revert`; `sideLabels returns the rebase wording for rebase`; `Continue is disabled while conflicted files remain`; `ConflictEditor saves through file_write then mark_resolved`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. `ConflictEditor` reuses the lazy CodeMirror chunk, editable. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Write `docs/smoke/milestone-4.md`. Commit: `feat: branch, stash and conflict interface`.

---

## Milestone 5 — Remotes

### Task 17: Credential prompts and the askpass helper

**Files:** Create `crates/askpass/{Cargo.toml,src/main.rs}`, `crates/core/src/prompt/{mod,hub}.rs`, `crates/core/tests/prompt.rs`. Modify `crates/core/src/platform/{mod,unix}.rs`, `crates/core/src/write/runner.rs`, `src-tauri/{tauri.conf.json,src/state.rs,src/events.rs,src/commands/remote.rs}`.

**Interfaces — Produces:**
```rust
pub struct PromptRequest { pub prompt_id: u64, pub text: String, pub secret: bool }
pub struct PromptHub;  impl PromptHub {
    pub fn start(dir: &Path, on_request: impl Fn(PromptRequest) + Send + Sync + 'static) -> Result<Arc<PromptHub>>;
    pub fn issue_token(&self) -> PromptToken;             // valid for one Git operation; revoked on drop
    pub fn answer(&self, prompt_id: u64, answer: Option<String>);   // None = cancelled
    pub fn socket_path(&self) -> &Path; }
// platform: transport only
pub fn prompt_listen(path: &Path) -> Result<PromptListener>;   // unix socket, mode 0600, dir 0700
pub fn prompt_connect(path: &Path) -> Result<PromptStream>;
```
- Helper binary `memegit-askpass "<prompt text>"`: reads `MEMEGIT_ASKPASS_SOCK` and `MEMEGIT_ASKPASS_TOKEN`, sends token and prompt, prints the answer and exits 0; exits 1 on refusal or cancel. Shipped beside the app through Tauri `bundle.externalBin`.
- `GitRunner::new` gains a fifth parameter `prompts: Option<Arc<PromptHub>>`; when present, `run` issues a token per command and sets both variables. `secret` is false when the prompt text starts with `Username` (case-insensitive), true otherwise.
- Event `PromptRequested(PromptRequest)`; command `prompt_answer(prompt_id, answer: Option<String>)`.

- [ ] **Step 1:** Failing tests: `helper_round_trip_returns_the_answer` (drive through `git -c credential.helper= credential fill` with input `protocol=https\nhost=example.com\n\n`; assert the username and password given to `answer` come back); `username_prompt_is_not_secret_and_password_prompt_is`; `unknown_token_is_refused_and_no_request_is_raised`; `a_token_cannot_be_used_after_its_operation_ends`; `socket_is_owner_only` (mode `0600`, directory `0700`); `answers_are_never_written_to_the_operation_log`; **Review Focus 5** `cancelled_prompt_fails_the_operation_as_prompt_refused_and_frees_the_queue`, `hub_shutdown_with_a_pending_prompt_unblocks_the_helper_with_exit_1`, `a_prompt_unanswered_for_five_minutes_is_cancelled`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: in-app credential prompts via askpass helper`.

### Task 18: Clone, fetch, pull, push

**Files:** Create `crates/core/src/write/{remote_ops,progress}.rs`, `crates/core/tests/{remote_ops.rs,progress.rs}`. Modify `src-tauri/src/{events.rs,commands/remote.rs}`.

**Interfaces — Produces:**
```rust
pub struct Progress { pub phase: String, pub percent: Option<u8> }
pub fn write::progress::parse_line(line: &str) -> Option<Progress>;   // "Receiving objects:  45% (450/1000)" → ("Receiving objects", 45)
pub async fn write::remote_ops::clone(runner: &GitRunner, url: &str, dest: &Path,
    on_progress: impl Fn(Progress) + Send + 'static, cancel: &CancelToken) -> Result<Repo>;
impl RepoWriter {
    pub async fn fetch(&self, on_progress: impl Fn(Progress) + Send + 'static, cancel: &CancelToken) -> Result<()>;   // --all --prune
    pub async fn pull(&self, on_progress: impl Fn(Progress) + Send + 'static, cancel: &CancelToken) -> Result<OpOutcome>; // user's config decides strategy
    pub async fn push(&self, force_with_lease: bool, on_progress: impl Fn(Progress) + Send + 'static, cancel: &CancelToken) -> Result<()>;
}
```
Push with no upstream runs `push -u <remote> <branch>`, where remote is `branch.<name>.pushRemote`, else `remote.pushDefault`, else `origin`, else the only remote; otherwise `GitFailed` "no remote to push to". Commands `clone(url, dest, op_id) -> RepoInfo`, `fetch(id, op_id)`, `pull(id, op_id) -> OpOutcome`, `push(id, force_with_lease, op_id)`, `op_cancel(op_id)`, `pick_directory() -> Option<String>`. `op_id` is a UUID created by the interface. Event `OpProgress { op_id: String, phase: String, percent: Option<u8> }`.

- [ ] **Step 1:** Failing tests (remotes are local bare repositories addressed by `file://`): `parse_line_reads_phase_and_percent`; `parse_line_ignores_non_progress_text`; `clone_creates_an_openable_repository`; `clone_into_a_non_empty_folder_fails_cleanly`; `cancelled_clone_leaves_no_partial_folder`; `fetch_prunes_deleted_remote_branches`; `pull_fast_forwards`; `pull_with_diverged_history_and_no_strategy_reports_gits_message`; `pull_that_conflicts_returns_conflicts`; `push_sets_upstream_when_missing`; `rejected_push_reports_the_rejection`; `force_push_uses_force_with_lease_and_fails_when_the_remote_moved`; `push_from_detached_head_is_refused_with_a_clear_message`; `push_with_no_remote_is_refused`; `clone_url_starting_with_a_dash_is_refused` (`"--upload-pack=x"`); `clone_url_with_ext_transport_is_refused` (`"ext::sh -c x"`).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. Allowed clone URL forms: `https://`, `http://`, `ssh://`, `git://`, `file://`, and `user@host:path`. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Commit: `feat: clone, fetch, pull and push with progress`.

### Task 19: Remotes interface

**Files:** Create `src/features/remotes/{CloneDialog.tsx,ProgressToast.tsx,PromptDialog.tsx,ops.ts,remotes.test.tsx}`, `docs/smoke/milestone-5.md`. Modify `src/features/remotes/Toolbar.tsx`, `src/features/tabs/TabBar.tsx`, `src/App.tsx`.

- [ ] **Step 1:** Failing tests: `Fetch, Pull and Push each create an op_id, show progress, and clear on completion`; `Cancel calls op_cancel with that op_id`; `PromptDialog masks input when secret is true and shows it when false`; `closing PromptDialog answers None`; `prompt text renders as text`; `Push offers force only after a rejection and asks for confirmation naming --force-with-lease`; `CloneDialog takes a URL, picks a destination through pick_directory, and opens the result in a new tab`; `a pull that returns Conflicts shows the conflict banner`; `toolbar buttons are disabled while an operation runs on that repository`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Write `docs/smoke/milestone-5.md` (includes one real HTTPS and one real SSH remote the owner chooses). Commit: `feat: remotes toolbar, clone dialog and prompts`.

---

## Milestone 6 — Finish

### Task 20: Terminal

**Files:** Create `crates/core/src/terminal.rs`, `crates/core/tests/terminal.rs`, `src-tauri/src/commands/terminal.rs`, `src/features/terminal/{TerminalPanel.tsx,XtermHost.tsx,terminal.test.tsx}`. Modify `crates/core/src/platform/{mod,unix}.rs`, `src/App.tsx`.

**Interfaces — Produces:**
```rust
pub fn platform::default_shell() -> PathBuf;            // $SHELL, else /bin/zsh
pub struct TermSession;  impl TermSession {
    pub fn open(cwd: &Path, env: &HashMap<String, String>, cols: u16, rows: u16,
        on_data: impl Fn(Vec<u8>) + Send + 'static, on_exit: impl FnOnce() + Send + 'static) -> Result<TermSession>;
    pub fn write(&self, data: &[u8]) -> Result<()>;
    pub fn resize(&self, cols: u16, rows: u16) -> Result<()>; }   // drop = terminate
```
Commands `term_open(id, cols, rows, on_data: Channel<Vec<u8>>) -> u32`, `term_write(term, data)`, `term_resize(term, cols, rows)`, `term_close(term)`. Login shell, working directory = repository root, environment = the login-shell environment plus `TERM=xterm-256color`. One session per repository tab, started when the panel is first shown, ended when the tab closes. `XtermHost.tsx` is the only file importing xterm.js and is lazy.

- [ ] **Step 1:** Failing tests: `echo_round_trips_through_the_session`; `session_starts_in_the_repository_root` (`pwd`); `resize_is_seen_by_the_shell` (`stty size`); `dropping_the_session_ends_the_shell_process`; `exit_in_the_shell_calls_on_exit`; Vitest `panel opens a session on first show only` and `closing the tab closes the session`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS (bundle gate proves xterm.js is lazy).
- [ ] **Step 5:** Commit: `feat: built-in terminal`.

### Task 21: Search, operation log, themes, settings; phase gates

**Files:** Create `src/features/graph/SearchBox.tsx`, `src/features/oplog/OpLogPanel.tsx`, `src/features/settings/SettingsDialog.tsx`, `src/features/{graph/search.test.tsx,oplog/oplog.test.tsx,settings/settings.test.tsx}`, `docs/smoke/milestone-6.md`. Modify `src/features/oplog/Notice.tsx`, `src/styles/theme.css`, `src/App.tsx`, `src-tauri/src/commands/misc.rs`.

**Interfaces — Produces:** commands `settings_get() -> Settings`, `settings_set_theme(theme: Theme)`. Theme applied as `data-theme` on `<html>`; `System` follows the OS and updates live.

- [ ] **Step 1:** Failing tests: `typing in SearchBox calls graph_search after a 150 ms pause and shows the match count`; `Enter and Shift+Enter move to the next and previous match and scroll it into view`; `OpLogPanel lists entries newest first and appends on OpLogAdded`; `a failed operation raises a notice whose link opens that log entry`; `log output renders as text`; `the fallback-environment notice appears when the shell environment lookup failed`; `choosing Dark sets data-theme and persists it`; `System follows a change of the OS theme`; `both themes define every colour variable` (parse `theme.css`, compare variable sets).
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** `npm run check` PASS.
- [ ] **Step 5:** Phase gates on a fresh release build — all must pass: `scripts/measure-launch.sh`; `scripts/measure-scroll.sh` (including `diff_ms` and `stage_ms`); `scripts/measure-memory.sh target/fixtures/history`; `cargo bench -p memegit-core -- --gate`; `scripts/check-bundle.sh`. Put the numbers in the commit message.
- [ ] **Step 6:** Audit: `grep -rn "cfg(unix)\|cfg(target_os\|cfg(windows)" crates src-tauri --include=*.rs` shows matches only under `crates/core/src/platform/`. `grep -rn "dangerouslySetInnerHTML\|innerHTML" src` shows none.
- [ ] **Step 7:** Write `docs/smoke/milestone-6.md` covering every §7.6 feature once. Commit: `feat: search, operation log, themes and settings`.

# Adding a command

A command is how the interface asks the app for something. This page follows two existing commands
through every layer: a read, `head_oid`, and a write that is an undo step, `stage`. A new command
takes the same path. A checklist ends the page.

The layers and what crosses between them are in
[../architecture/layers.md](../architecture/layers.md). How writes run is in
[../architecture/writes.md](../architecture/writes.md), and how a step is recorded and undone in
[../architecture/undo.md](../architecture/undo.md).

## A read: `head_oid`

`head_oid` answers the commit HEAD is at, or nothing when HEAD's branch has no commits yet.

### 1. The core function

`head_oid` in `crates/core/src/read/commits.rs`:

```rust
pub fn head_oid(repo: &Repo) -> Result<Option<String>>
```

It takes a fresh `gix` handle with `repo.gix_for_read()`, reads HEAD and peels it to a commit id.
Its comment says what it costs: "One look at HEAD: it lists nothing and starts no Git process." A
failure is an `Io` error made by `read_error` with the app's own sentence ("Could not read HEAD.").

A read in the core follows the rules in [../architecture/reads.md](../architecture/reads.md)
("Rules every read keeps"): in-process, its own handle, nothing written, bounded.

### 2. The command

`head_oid` in `src-tauri/src/commands/read.rs`:

```rust
#[tauri::command]
pub async fn head_oid(state: State<'_, AppState>, id: RepoId) -> Result<Option<String>, CoreError> {
    let repo = state.repo(id)?;
    blocking(repo, |repo| commits::head_oid(&repo)).await
}
```

- `state.repo(id)` looks the open repository up; it is `NotARepo` once the tab is closed or its
  folder is gone.
- `blocking` runs the read on a blocking thread with its own `Repo` clone (`off_thread` in
  `commands/mod.rs`). A panic there becomes an `Internal` error: "A repository read stopped
  unexpectedly."
- The doc comment on the command becomes the doc comment in the TypeScript bindings.

### 3. Registration

`specta_builder` in `src-tauri/src/lib.rs` lists the command in `collect_commands!`:
`commands::read::head_oid`. That list is the one source of the invoke handler and of the bindings.

### 4. The bindings

```sh
npm run bindings
```

This rewrites `src/ipc/bindings.ts`, where the command appears as
`headOid: (id: RepoId, …) => __TAURI_INVOKE<string | null>("head_oid", { id }, …)`. Commit the
file with the change. `bindings_are_current` fails `cargo test` while it is stale
([checks.md](checks.md)).

### 5. The interface's call

`src/features/working/useWorkingRow.ts` calls it through `commands`:

```ts
commands.headOid(repoId).then(
  (oid) => { /* use the answer */ },
  (e) => { /* report the error */ },
);
```

A read needs no gate and sends no event. The rejection is handled, never dropped.

### 6. The tests

- Core: `head_oid_is_heads_commit_or_none_before_the_first_commit`
  (`crates/core/tests/it/repo.rs`), on a `TestRepo`: `None` while unborn, then the commit id.
- Command layer: no test of its own; `bindings_are_current` holds its signature.
- Interface: `src/features/working/useWorkingRow.test.tsx` stands in for `headOid` with
  `vi.hoisted` and checks the calls and the error path. For tests that mount the whole app,
  `src/test/headOid.ts` answers `headOid` from what the stand-in `refsList` answers.

## A write that is an undo step: `stage`

`stage` stages paths as they are in the working tree, deletions and new files included.

### 1. The core function and its write turn

`RepoWriter::stage` in `crates/core/src/write/index_ops.rs`:

```rust
pub async fn stage(&self, paths: &[String]) -> Result<()> {
    self.check_all(paths)?;
    if paths.is_empty() {
        return Ok(());
    }
    let spec = StepSpec {
        kind: StepKind::Stage,
        args: StepArgs::Paths(paths.to_vec()),
    };
    self.step(spec, async |turn| {
        turn.run(from_stdin(&["add", "--all"], paths)).await?;
        Ok(())
    })
    .await
}
```

- `check_all` checks each path with `Repo::check_relative` before anything runs.
- `self.step(spec, body)` (`crates/core/src/steps/wrap.rs`) waits for the repository's write turn
  and runs `body` as one step: before-record, the body, after-record, the step filed in the
  timeline. What it does in order is in [../architecture/undo.md](../architecture/undo.md)
  ("Wrapping: how a write becomes a step").
- Inside the turn, Git runs through `turn.run`, never `RepoWriter::run` (which would wait for the
  same turn; `write/queue.rs`).
- `from_stdin` builds `git add --all --pathspec-from-file=- --pathspec-file-nul --`. The `--` ends
  the options and nothing follows it on the command line: the paths come on standard input,
  NUL-separated, and `GIT_LITERAL_PATHSPECS=1` (`index_ops::literal`) makes Git read each one as a
  literal path, not a pattern. That variable is set per command; a new command that passes paths
  sets it itself ([../architecture/security.md](../architecture/security.md), "Paths are
  literal").

### 2. The step kind and the lists it is in

- `StepKind::Stage` in `crates/core/src/steps/mod.rs`: "Paths staged (`stage`); undone by putting
  the index copy back."
- `StepArgs::Paths` holds the paths as given. `spec::title` (`steps/spec.rs`) makes the step's
  title from them: "Stage src/a.ts", or "Stage 3 files".
- `STEPS` in `steps/spec.rs` maps the method to the kinds it files: `("stage",
  &[StepKind::Stage])`.
- `OPERATIONS` in `crates/core/src/write/preview.rs` maps the method to the commands it may run:
  `("stage", &[PreviewKey::Stage])`. The template of `PreviewKey::Stage` is the `git add` line
  above. The step's main command is the first command that matches one of these templates
  (`main_keys` in `spec.rs`).
- `planner` in `steps/engine.rs` picks how a kind is undone: `Stage` goes to `files::plan`
  (`steps/files.rs`), which puts the index copy back.
- `ALL_KINDS` in `steps/engine.rs` lists every kind in declaration order.
- What a step records before and after is decided by kind in `steps/record.rs`, `steps/refs.rs`
  and `steps/files.rs` (`record::before`, `record::after`; for `Stage`, `files::copies_index` says
  the index is copied). The list of places a new kind joins is in the checklist below.

### 3. The command

`stage` in `src-tauri/src/commands/index.rs`:

```rust
#[tauri::command]
pub async fn stage(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    paths: Vec<String>,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.stage(&paths))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Index]);
    result
}
```

- `state.writer(id)` gives the repository's `RepoWriter`, its write queue; `NotARepo` once the
  tab is closed.
- `run_as_op` runs the write as operation `op_id` when there is one, so `op_cancel` can stop it; it
  then fails as `Cancelled` and its turn is released (`src-tauri/src/state.rs`). The id is checked
  as `op_begin` checks it: a UUID in its canonical form, not one still running.
- A write runs as an async task on Tauri's runtime: it waits for its turn there, not on a blocking
  thread.
- `repo_changed` is called whether the write succeeded or failed, so the interface reads the real
  state (module comment of `commands/index.rs`).

Not every write takes its operation id this way. The writes that talk to a remote or to GitHub take
a required operation id: `clone`, `fetch_all`, `fetch_remote`, `fetch_added_remote`, `pull`,
`pull_branch`, `push_branch` and `delete_remote_branch` in `commands/remote.rs`, `push_tag` in
`commands/flow.rs`, the pull request create in `commands/pulls.rs`, its checkout and merge in
`commands/pull_panel.rs`, and the repository create and fork in `commands/github_repos.rs` (the
calls of `state.op_begin(` in `src-tauri/src/commands/`). Each of these fourteen takes a required
`op_id: String`, calls `state.op_begin` first, and can be stopped through the operation's
`cancel_token()`, in the way its own code does it: `fetch_all` passes the token to the core method,
the pull request create takes its write turn with `turn_cancellable`, and the pull request merge
checks whether it was cancelled before its request. Twelve also pass `op_progress(&app, &op_id)`
(which sends `OpProgress` events): the eight in `commands/remote.rs`, `push_tag`, the pull request
create and checkout, and the repository create (which passes them to its own steps, not to one core
method). The pull request merge and the fork send no progress. `write/queue.rs` says such writes
"take a token themselves". A cancel stops a write only while it waits for the write turn or runs a
Git command: `undo_drop` (`commands/steps.rs`), which runs no Git command, is stopped only while it
waits for the turn.

### 4. The events that make the interface read again

- `repo_changed` (`src-tauri/src/events.rs`) tells the state and sends `RepoChanged { id, scopes }`
  with `ChangeScope::Index`. "write commands call this as soon as they finish, so the interface
  refetches without waiting for the file system."
- When the step is filed, the state's steps listener sends `StepsChanged { id }` (set up with
  `on_steps_changed` in `lib.rs`); the interface's steps store (`src/features/steps/store.ts`)
  listens to it.
- In the interface, `src/features/changes/statusStore.ts` reads the status again on each
  `RepoChanged` of the repository (through `onRepoChanged` in `src/ipc/events.ts`).

A new event is added to `events::all()` in `src-tauri/src/events.rs`.

### 5. Registration and bindings

As for the read: `commands::index::stage` in `specta_builder`, then `npm run bindings`. In the
bindings it is `commands.stage(id, paths, opId)`.

### 6. The interface's call through the write gate

`writeWholeFiles` in `src/features/actions/repoActions.ts`:

```ts
return gatedWrite(repoId, label, (opId) => send(repoId, paths, opId), { refresh: false }).then((r) => {
  if (r === null || (panel && !panel.alive())) return r;
  if (r.ok) moveEarly(repoId, fileWrite, paths, since);
  refreshStatus(repoId);
  panel?.after();
  return r;
});
```

Here `send` is `commands.stage` (or `commands.unstage`).

- `gatedWrite` (`src/features/layout/gatedWrite.ts`) is "The one way the interface writes to a
  repository". It passes the repository's write gate (`runWrite`, `writeGate.ts`), which refuses a
  second write of the same repository while one runs; gives the write a fresh operation id; shows
  a failure unless the caller handles it; and reads the status again unless `refresh` is `false`.
- `writeWholeFiles` passes `refresh: false` because it reads the status itself, after moving the
  rows early. `moveEarly` is the interface's one prediction, for a whole-file stage or unstage;
  the status read that follows replaces it
  ([../architecture/state-and-events.md](../architecture/state-and-events.md), "The status store").
- A failure is shown by `gatedWrite` (`notifyError`); a write refused because another one runs gets
  `notifyBusy`'s information notice ("Wait for “…” to finish.").
- The label (for example "Staging all files") is what the interface shows while the write runs.

The fetch, pull and push writes go through `repoOp` in `src/features/remotes/ops.ts` instead, which
calls `gatedWrite` with `track`: `track` registers the operation's progress and its Cancel, which
the status bar's running indicator shows. The pull
request create calls `runWrite` itself (`src/features/pulls/create.ts`); the pull request checkout
and merge use `write` in `src/features/refs/actions.ts`, a thin wrapper over `gatedWrite` (called
from `PullsSection.tsx` and `MergePullDialog.tsx`).

### 7. The action: from a button to the call

The interface builds a write's menu entries, toolbar buttons, banner buttons and palette rows from
one `Action` definition (`src/features/actions/types.ts`): "the menus, the toolbar, the conflict
banner, the tab bar, the running indicator and the palette all build from these definitions". An `Action`
has an `id`, a `label`, `disabled` (the reason it cannot run now, or `null`), `danger`, `preview`
(the `PreviewKey` of the core's write it runs) and `run`.

For `stage`, the actions are `stageAllAction` and `unstageAllAction` in
`src/features/actions/repoActions.ts`. `stageAllAction` has the id `changes.stageAll`, the label
"Stage all" and `preview: "Stage"`, and its `run` calls `writeWholeFiles`. `disabled` is the busy
reason the caller passes: `busyText(useWriteInFlight(repoId))`, which reads `Wait for “…” to
finish` while a write of the repository runs (`busyText` in `actions/types.ts`, `useWriteInFlight`
in `layout/writeGate.ts`). The palette lists the two actions (`paletteActions.ts`) and the working
changes panel draws them (`src/features/changes/ChangesPanel.tsx`).

Two tests in `src/features/actions/actions.test.tsx` check the actions: "every action names the
preview key of what it runs" lists each action's id with its key, and "a busy repository disables
every write with the menus' reason" checks `disabled`. A new action is added to both.

A write that destroys something asks first. The confirmation can carry an undo promise, which the
step redeems in its write turn (`UndoStore::redeem`; see
[../architecture/undo.md](../architecture/undo.md), "Confirmations and promises").

### 8. The tests at each layer

- Core write, on a `TestRepo` and its `writer()` (`crates/core/tests/common/mod.rs`); run them with
  `cargo test -p memegit-core --test it index_ops::`: `stage_then_unstage_round_trips_status`,
  `stage_of_an_untracked_folder_entry_stages_what_is_inside` and
  `staging_a_file_named_dash_dash_force_and_one_with_quotes` (`crates/core/tests/it/index_ops.rs`).
- Undo: `undo_of_stage_unstage_and_lines_puts_the_staging_area_back` and
  `stage_undo_refuses_when_the_staging_area_changed` (`crates/core/tests/it/undo_files.rs`).
- The lists: `every_public_write_method_is_a_step_or_listed` (`tests/it/steps.rs`) fails when a
  `pub async fn` in `src/write/` (outside `queue.rs`, `runner.rs` and `env.rs`) is in none of
  `STEPS`, `NOT_A_STEP` and `FREE_FUNCTIONS`, or when a method in `STEPS` does not call
  `self.step(`, `self.step_cancellable(` or `self.run_step(`;
  `every_public_write_method_is_listed` (`tests/it/preview.rs`) fails when such a `pub async fn`
  is in neither `OPERATIONS` nor `NO_PREVIEW`; `every_kind_has_a_planner_or_a_reason`
  (`tests/it/steps.rs`) checks that each kind in its first array has a planner and each in its
  second has none, then compares the count of kinds with a planner with its first array's length:
  it fails when a kind with a planner is missing from the first array, but a new kind with nothing
  to undo must be added to the second array by hand, as no test notices it missing;
  `every_kind_is_listed_once_in_declaration_order` (unit test in `steps/engine.rs`) fails when a
  kind is missing from `ALL_KINDS`; `spec.rs`'s unit tests check the titles and `main_keys`.
- Command layer: no test of its own for `stage`; `bindings_are_current` holds its signature.
- Interface: "clicking Stage on a file calls stage with its path"
  (`src/features/changes/changes.test.tsx`); the gate's behaviour in
  `src/features/layout/gatedWrite.test.ts`; the two action tests in
  `src/features/actions/actions.test.tsx`.
- Speed: `stage_ms` in `scripts/measure-stage.sh`, and the `undo` bench's `stage step record`
  ([benchmarks-and-gates.md](benchmarks-and-gates.md)).

## Checklist

For any new command:

- [ ] A failing test first, in the layer where the behaviour lives
  ([conventions.md](conventions.md)).
- [ ] The core function: a read in `crates/core/src/read/`, or a write as a `RepoWriter` method in
  `crates/core/src/write/`. It returns `memegit_core::Result<T>`; each failure is a `CoreError`
  with the app's own sentence and the fitting `ErrorKind`.
- [ ] Each value from the interface is checked before anything acts on it
  ([../architecture/security.md](../architecture/security.md), "Input from the interface"):
  - a repository-relative path passes `Repo::check_relative`; before content is read or written,
    the path is also resolved with `Repo::resolve_inside`, since `check_relative` follows no link;
  - a commit id passes `parse_oid` (a full 40-character id); a revision the person chose goes to
    Git through `history_ops::revision_arg`;
  - a worktree path, a conflicted path, a remote name or a stash entry is acted on only when it is,
    byte for byte, one the core lists inside the same write turn: a remote name one that
    `git remote` lists, read inside the turn (`remote_ops::listed_remote`), and for a command that
    changes a remote's settings (rename, change of address, removal) also set up in the
    repository's own settings and nowhere else (`remote_manage`); an existing worktree only by its
    listed path, never the main worktree (`worktree_ops::linked_at`), and for its removal never the
    one the tab shows (`remove_in_turn`); a conflicted path one the index lists as conflicted now
    (`merge_tool_ops`); a stash entry still the listed commit (`stash_ops`). A shape check is not
    enough for these four;
  - a folder the core writes into is the one the picker returned last in this run (for a clone, the
    folder the clone is made inside; `AppState::check_clone_dest`, `AppState::check_create_folder`);
  - the tab's id is looked up with `state.repo` or `state.writer`; an operation id is checked by
    `run_as_op` or `op_begin`.
- [ ] Names, revisions and addresses go to Git after `--` or `--end-of-options`, and a name starting
  with `-` is refused first. A command that passes paths sets `GIT_LITERAL_PATHSPECS=1` itself
  (`index_ops::literal`) and sends them on standard input where Git can read them.
- [ ] Nothing secret in the step's arguments (and so its title), the operation log, an event or an
  error. A remote name outside the remote-name rule is kept in a step only through
  `remote_ops::kept_remote`, and not quoted in a refusal when `may_hold_a_secret` says it could hold
  a secret ([../architecture/security.md](../architecture/security.md), "Remote names follow one
  rule" and "Secrets: …").
- [ ] A write that destroys or forces something asks first, and inside its write turn compares what
  is there with what the confirmation showed, refusing when it differs
  ([../architecture/security.md](../architecture/security.md), "What a confirmation named is
  compared again inside the turn").
- [ ] The command in `src-tauri/src/commands/<subject>.rs`, `#[tauri::command]`, with a doc comment.
  A read runs off the main thread: `blocking` in `commands/read.rs`, or `off_thread`
  (`commands/mod.rs`) with the module's own sentence. A local write takes `state.writer(id)` and
  runs through `run_as_op` with an optional `op_id`; a write that talks to a remote or to GitHub
  takes a required `op_id`, calls `state.op_begin` and stops on the operation's cancel token, and
  passes `op_progress` where it can report progress, as `fetch_all` does.
- [ ] A write calls `repo_changed` with the scopes it may have changed, after success and after
  failure.
- [ ] The command listed in `specta_builder` (`src-tauri/src/lib.rs`); a new event in
  `events::all()`.
- [ ] `npm run bindings`, and the new `src/ipc/bindings.ts` committed.
- [ ] The interface calls it as `commands.<name>(…)` and handles the rejection. A write to an open
  repository goes through `gatedWrite` (a fetch, pull or push through `repoOp` in `remotes/ops.ts`),
  or `runWrite` for a caller that reports by itself; the clone and the creation of a repository on
  GitHub from a folder go without a gate
  ([../architecture/interface.md](../architecture/interface.md), "Rules a change must keep").
  Repository text it shows goes through `oneLine` or `visibleText`.
- [ ] A button or menu entry is an `Action` in `src/features/actions/`, disabled with `busyText`,
  with its `preview` key, placed in the palette and the menus it belongs to, and added to the two
  tests in `actions.test.tsx`.
- [ ] Each new `pub async fn` in `crates/core/src/write/` (outside `queue.rs`, `runner.rs` and
  `env.rs`) is in `STEPS` (`steps/spec.rs`) with the
  kinds it files, or in `NOT_A_STEP` with the reason, or in `FREE_FUNCTIONS`; and in `OPERATIONS`
  (`write/preview.rs`) with a preview template for each command it runs, or in `NO_PREVIEW`. A new
  `PreviewKey` also goes in `PreviewKey::LISTED` (from which `PreviewKey::ALL` is built; tested by
  `all_is_every_key_once_in_declaration_order`) and gets its template in `PreviewKey::template`.
- [ ] The documentation: the command in [../reference/commands.md](../reference/commands.md), a new
  event in [../reference/events.md](../reference/events.md), and the feature on its page under
  [../user/](../user/index.md).

For a write that is an undo step, also:

- [ ] The method runs its Git inside `self.step(spec, …)`, `step_cancellable` or `run_step` (a
  step in a turn already taken) with a `StepSpec`, and runs Git only through the turn.
- [ ] A `StepKind` for it in `steps/mod.rs` (or an existing one), with its doc comment saying how
  it is undone, and a `StepArgs` variant in `steps/spec.rs` if its arguments need one.
- [ ] The places the compiler checks, because they `match` on every kind: `planner`
  (`steps/engine.rs`) and `spec::title` (`steps/spec.rs`).
- [ ] The places the compiler does not check, which a new kind must be considered for one by one:
  - `ALL_KINDS` (`steps/engine.rs`), at its place in declaration order (tested by
    `every_kind_is_listed_once_in_declaration_order`);
  - the two arrays of `every_kind_has_a_planner_or_a_reason` (`tests/it/steps.rs`);
  - what it records: `refs::record` (`steps/refs.rs`; a kind with no arm there records nothing of
    its own), `files::copies_index` (`steps/files.rs`), `record::records_run` and
    `record::refuses_without_record` (`steps/record.rs`), `holds_gc` and `publishes`
    (`steps/refs.rs`), `stage_family` and `opens_operation` (`steps/wrap.rs`);
  - in the interface, `SETTINGS` in `src/features/steps/words.ts`, when the kind changes only the
    repository's settings.
- [ ] Tests of the undo, including the refusal when what it would put back has moved.

Before merging, `npm run check` once ([checks.md](checks.md)).

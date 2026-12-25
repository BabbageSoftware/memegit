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

- `state.repo(id)` looks the open repository up; it is `NotARepo` once the tab is closed.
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
- `from_stdin` builds `git add --all --pathspec-from-file=- --pathspec-file-nul --` with the paths
  on standard input, NUL-separated, and `GIT_LITERAL_PATHSPECS=1`: the paths go after `--` and are
  read as literal paths, not patterns.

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
  then fails as `Cancelled` and its turn is released (`src-tauri/src/state.rs`).
- A write runs as an async task on Tauri's runtime: it waits for its turn there, not on a blocking
  thread.
- `repo_changed` is called whether the write succeeded or failed, so the interface reads the real
  state (module comment of `commands/index.rs`).

### 4. The events that make the interface read again

- `repo_changed` (`src-tauri/src/events.rs`) tells the state and sends `RepoChanged { id, scopes }`
  with `ChangeScope::Index`. "write commands call this as soon as they finish, so the interface
  refetches without waiting for the file system."
- When the step is filed, the state's steps listener sends `StepsChanged { id }` (set up with
  `on_steps_changed` in `lib.rs`); the interface's steps store (`src/features/steps/store.ts`)
  listens to it.
- In the interface, `src/features/changes/statusStore.ts` reads the status again on each
  `RepoChanged` of the repository (through `onRepoChanged` in `src/ipc/events.ts`).

Every event is listed in [../reference/events.md](../reference/events.md).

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
  ([../architecture/interface.md](../architecture/interface.md), "Writing through the gate").
- The label (for example "Staging all files") is what the interface shows while the write runs.

### 7. The tests at each layer

- Core write: `stage_then_unstage_round_trips_status`,
  `stage_of_an_untracked_folder_entry_stages_what_is_inside` and
  `staging_a_file_named_dash_dash_force_and_one_with_quotes` (`crates/core/tests/it/index_ops.rs`).
- Undo: `undo_of_stage_unstage_and_lines_puts_the_staging_area_back` and
  `stage_undo_refuses_when_the_staging_area_changed` (`crates/core/tests/it/undo_files.rs`).
- The lists: `every_public_write_method_is_a_step_or_listed` (`tests/it/steps.rs`) fails when a
  public write method is in neither `STEPS`, `NOT_A_STEP` nor `FREE_FUNCTIONS`;
  `every_public_write_method_is_listed` (`tests/it/preview.rs`) fails when a public method in
  `src/write/` is in neither `OPERATIONS` nor `NO_PREVIEW`;
  `every_kind_is_listed_once_in_declaration_order` (unit test in `steps/engine.rs`) fails when a
  kind is missing from `ALL_KINDS`; `spec.rs`'s unit tests check the titles and `main_keys`.
- Command layer: no test of its own for `stage`; `bindings_are_current` holds its signature.
- Interface: "clicking Stage on a file calls stage with its path"
  (`src/features/changes/changes.test.tsx`); the gate's behaviour in
  `src/features/layout/gatedWrite.test.ts`.
- Speed: `stage_ms` in `scripts/measure-stage.sh`, and the `undo` bench's `stage step record`
  ([benchmarks-and-gates.md](benchmarks-and-gates.md)).

## Checklist

For any new command:

- [ ] A failing test first, in the layer where the behaviour lives
  ([conventions.md](conventions.md)).
- [ ] The core function: a read in `crates/core/src/read/`, or a write as a `RepoWriter` method in
  `crates/core/src/write/`. It returns `memegit_core::Result<T>`; each failure is a `CoreError`
  with the app's own sentence and the fitting `ErrorKind`.
- [ ] Every path, name or id from the interface is checked or compared with what the core has just
  listed before anything acts on it; names go to Git after `--`
  ([../architecture/security.md](../architecture/security.md)).
- [ ] The command in `src-tauri/src/commands/<subject>.rs`, `#[tauri::command]`, with a doc comment.
  A read runs through `blocking`; a write takes `state.writer(id)` and runs through `run_as_op`.
- [ ] A write calls `repo_changed` with the scopes it may have changed, after success and after
  failure.
- [ ] The command listed in `specta_builder` (`src-tauri/src/lib.rs`); a new event in
  `events::all()`.
- [ ] `npm run bindings`, and the new `src/ipc/bindings.ts` committed.
- [ ] The interface calls it as `commands.<name>(…)`, handles the rejection, and sends a write
  through `gatedWrite`. Repository text it shows goes through `oneLine` or `visibleText`.

For a write that is an undo step, also:

- [ ] The method runs its Git inside `self.step(spec, …)` (or `step_cancellable`) with a
  `StepSpec`, and runs Git only through the turn.
- [ ] A `StepKind` for it in `steps/mod.rs` (or an existing one), with its doc comment saying how
  it is undone; the kind in `ALL_KINDS` at its place, a planner in `planner`, a title in
  `spec::title`.
- [ ] The method in `STEPS` (`steps/spec.rs`) with the kinds it files, or in `NOT_A_STEP` with the
  reason.
- [ ] The method in `OPERATIONS` (`write/preview.rs`) with a preview template for each command it
  runs, or in `NO_PREVIEW` when it runs no working Git command.
- [ ] Tests of the undo, including the refusal when what it would put back has moved.

Before merging, `npm run check` once ([checks.md](checks.md)).

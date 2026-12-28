# The file watcher

One file system watcher runs per open tab. It turns a stream of file events into a few callbacks,
each naming the views that need a refresh. The code is `crates/core/src/watch.rs`; the app wires
it up in `src-tauri/src/events.rs` (`watcher_for`) and `src-tauri/src/state.rs`
(`set_watcher`, `sync_watchers`).

## What it reports

A callback carries a sorted list of `ChangeScope` values, without repeats:

- `Worktree`: files in the working tree changed. The status needs reading.
- `Index`: the index changed. The status needs reading.
- `Refs`: branches, tags, HEAD, or an operation in progress changed. The graph and the branch
  list need reading.

A second callback, `on_gone`, runs once when the working tree or the git directory disappears
(deleted, renamed or unmounted). After it the watcher reports nothing more.

## What is watched

`watch_with_gone` starts one `notify` watcher (the `macos_fsevent` backend, set in the workspace
`Cargo.toml`) over these roots, each recursive:

- the working tree;
- the common git directory, when it differs from the repository's own (a linked worktree);
- the repository's own git directory.

A root already inside another watched root is not added again. The common directory is canonical
(`common_dir`).

Access events (`event.kind.is_access()`) are dropped where they arrive. A stream error becomes an
empty change, so the reporting thread looks whether the folder is still there.

## How a path is sorted

`classify` sorts a path by where it lies. It is pure: it looks only at the path.

Inside the git directory, `classify_git` decides by the first path component:

| Path | Scope |
| --- | --- |
| any `*.lock` file | none: the rename onto its target is the event that matters |
| `index` | `Index` |
| `FETCH_HEAD` | none |
| `HEAD`, `ORIG_HEAD`, `MERGE_HEAD`, `CHERRY_PICK_HEAD`, `REVERT_HEAD` (any single name ending in `HEAD`) | `Refs` |
| `packed-refs`, `config` | `Refs` |
| `refs/…`, `rebase-merge/…`, `rebase-apply/…`, `sequencer/…` | `Refs` |
| `worktrees/…` | see `worktree_record` below |
| `info/exclude` | `Worktree` (its rules change what the status shows) |
| anything else (objects, logs, hooks) | none |

`FETCH_HEAD` is ignored on purpose. The comment says why: every fetch rewrites it, even one that
brought nothing (a background fetch every minute). Nothing the app shows reads it. A fetch that
changed a reference also changes `refs/` or `packed-refs`.

Inside the working tree, a path is `Worktree`, unless one of its components is `.git` (compared
without case): that is a nested repository's or a submodule's own data, and counts for nothing.

Inside a linked worktree's common directory, `classify_common` counts only what the worktrees
share: `refs/…`, `packed-refs` and `config` as `Refs`, `info/exclude` as `Worktree`, and the
`worktrees/` records. Lock files count for nothing there too.

`worktree_record` handles `worktrees/…`. The list itself (a record added or removed) and each
record's `HEAD`, `locked` and `gitdir` are `Refs`. Another worktree's index and logs are not.

## What is ignored, and how

A `Worktree` path is dropped when it, or one of its folders, matches the repository's ignore rules:
`.gitignore` files, `.git/info/exclude` and `core.excludesFile`. `Ignores` answers the question.

- The ignore rules are read on the first question (`gix::Repository::excludes` over an empty
  index: no index is needed to tell whether a path is ignored).
- The answer for each folder is remembered in a map (`Ignores::folders`). A burst inside
  `node_modules/` costs one lookup per event after the first. A file (the leaf) is not
  remembered: a file is usually seen once per burst.
- The remembered answers and the rules are forgotten (`Ignores::forget`) when an ignore file that
  matters changes. An ignore file inside an ignored folder (a package's own) does not matter.

As in `git status`, a change to a tracked file inside an ignored folder still counts. `Tracked`
looks a dropped path up in the index. The index is read on the first such question and kept until
an `Index` change arrives (`Tracked::forget`).

The folders of the repository's other worktrees that lie inside this tab's working folder are not
this tab's working tree. `nested_worktrees` lists them when the thread starts, and again whenever
a `worktrees/` record changes. A path inside one is dropped.

If the repository cannot be opened for reading, nothing counts as ignored and nothing as tracked.

## How events are grouped

The reporting thread (`report`, on a thread named `perseus-watch`) coalesces events into bursts:

- `QUIET` = 100 ms: a burst is reported once the file system has been quiet this long.
- `MAX_WAIT` = 500 ms: a continuous storm is still reported at least this often.

While nothing happens the thread blocks on its channel without waking. When a burst ends, the
thread first checks that the working tree and the git directory are still folders; if either is
gone it calls `on_gone` and ends. Otherwise it sorts and deduplicates the pending scopes and calls
`on_change` once. Any event, even an ignored one, starts or extends a burst, because any event may
mean the folder went away.

An event flagged `need_rescan` (the system lost track) adds all three scopes.

## What a burst costs

Once a burst already holds `Worktree`, the callback no longer depends on whether another
working-tree path is ignored, so no further ignore lookup is made for the rest of that burst
(`worktree_pending`). An ignore file seen in that state is not looked up either; the rules are
forgotten instead: "too much at worst, never too little". The unit test
`a_burst_matches_one_worktree_path_against_the_ignore_rules` holds this: 1,000 new files in one
event cost one ignore match.

The integration tests in `crates/core/tests/it/watch.rs` hold the rest, on the real watcher:

- `ten_thousand_events_produce_at_most_three_callbacks`: 10,000 files written by four threads give
  one to three callbacks, each `[Worktree]`.
- `ignored_directory_changes_do_not_fire`: 400 writes under `node_modules/` and `target/` give no
  callback.
- `a_fetch_that_brings_nothing_in_a_linked_worktree_is_no_references_change_anywhere` and
  `a_worktree_nested_in_the_working_folder_causes_no_status_reads` hold the two exclusions above.

For tests and benches, `feed` runs the reporting thread with no file system stream, and
`excluded_calls` counts the ignore matches the thread made (both behind `test-support`).

## What a callback triggers

In the app, `watcher_for` (in `src-tauri/src/events.rs`) gives the watcher two callbacks:

- `on_change` calls `events::repo_changed(app, id, scopes)`. That is the one place a change is
  handled, whether the watcher saw it or a write made it. It tells the state
  (`AppState::repo_changed`: a `Refs` scope replaces the tab's graph, see [graph.md](graph.md))
  and sends `RepoChanged { id, scopes }` to the interface. What the interface does then is in
  [state-and-events.md](state-and-events.md).
- `on_gone` calls `repo_gone`: `AppState::mark_gone` (the tab's commands fail from then on, its
  terminal is ended) and the `RepoGone { id }` event.

The callbacks run on the watcher's own thread.

## Life of a watcher

`AppState::sync_watchers` runs after every session change. It starts a watcher for each open tab
that has none and drops those of closed tabs. It holds the `watchers` lock for all of it, so each
new watcher opens its repository (`common_dir`, through `gix_for_read`) and spawns its thread with
that lock held; it takes the session lock only to copy the tabs, before it starts any. A tab whose
folder could not be reached at launch gets none. A watcher that fails to start is logged to standard
error; the tab still works and only misses changes made outside GitPerseus.

Dropping a `Watcher` stops the event stream first, so no more events arrive, then sends `Stop` to
the thread and joins it (unless the drop runs on that thread).

## Rules a change must keep

- Nothing is read per event that a burst does not need. Remembered answers are forgotten only when
  their source changes (an ignore file, the index, a worktree record).
- A path that no view reads (`FETCH_HEAD`, objects, logs, locks) must not wake anything: a
  background fetch every minute would otherwise re-read the graph and the status.
- Forgetting too much is allowed; forgetting too little is not.
- A write the app makes does not wait for the watcher: write commands call
  `events::repo_changed` themselves as soon as they finish (see [layers.md](layers.md)).

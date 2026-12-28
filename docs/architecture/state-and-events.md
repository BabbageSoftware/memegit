# State and events

This page covers where state lives and how it moves:

- the state the command layer holds between commands (`src-tauri/src/state.rs`);
- how the settings are saved;
- every event the command layer sends to the interface, and who listens;
- how the interface holds state;
- how a change on disk becomes a change on screen.

## The command layer's state

`AppState` is the one shared state behind every command. `setup` in `src-tauri/src/lib.rs` makes it
and puts it in Tauri's managed state (`app.manage(state)`); commands take it as
`State<'_, AppState>` or reach it through `app.state::<AppState>()`.

### Sessions and tabs

`session: Mutex<Session>` holds the tabs in order, the active tab, the next tab id, the settings,
and the last HEAD read of each tab.

- A tab is `Tab::Open(Repo)`, or `Tab::Unreachable(PathBuf)` for a saved tab whose folder could not
  be reached at launch. An unreachable tab is gone from the start: every command for it fails, and
  it stays until the person closes it or opens its folder again, which replaces it in place.
- `RepoId(u32)` is the interface's handle for an open repository. It is issued on open and never
  reused. Commands about an open repository take its `RepoId`. A path from the interface names a
  file in its working tree, a folder to open or make a repository in, or another of its worktrees
  (the list is in [layers.md](layers.md)).
- `gone: Mutex<HashSet<RepoId>>` holds open tabs whose folder disappeared (`mark_gone`). A gone
  tab's commands fail with "The folder … is missing. Close its tab, or restore the folder and open
  it again." A closed tab's commands fail with "That repository is no longer open."

Every change of the tabs, the active tab or the HEADs held goes through `AppState::change`. It
applies the change to a copy of the session, works out the settings it implies, swaps the copy in,
then (with the session lock released) saves the settings if needed, syncs the watchers and the
graphs, and tells the session listener (the auto fetch timer). The comment on `lock` says why a
copy: "A panic while holding the lock leaves the session usable: every change is applied to a copy
and swapped in whole." Two kinds of change do not go through `change`: the settings commands,
which change the settings in place under the session lock through `keep_settings` (below), and the
counter of HEAD read tickets (`head_reads`), raised in place before a read starts.

`open` activates a repository that is already open instead of opening it twice, unless its tab is
gone; then the tab is replaced in its place under a new id. Closing the active tab makes the tab
to its right active (else the left); closing another tab keeps the active one. `forget` then drops
what is kept for the tab besides the session: its write queue (a command still running keeps it
alive until it ends), its gone mark, its pull request facts (`pulls`, `pr_kept`, `pull_lists`) and
its terminal. Its watcher and graph went with the
session change.

`session_restore` (`restore_telling`) answers `SessionState`: the tabs with their HEADs, the active
index, the recent list, `dropped` (first answer of a run only), `notices` (each told once, in the
next answer), and `seq`. The first call of a run reopens the saved tabs (`restore_saved`), ahead of
any tab opened meanwhile. A saved path that exists and is not a repository loses its tab and leaves
the recent list. One that cannot be reached keeps its tab as a gone tab, with a notice. Repositories
are opened and HEADs read with no lock held. A tab whose HEAD cannot be read and whose folder no
longer opens is marked gone, and `session_restore` sends `RepoGone` for it. `seq` grows by one with
every answer: the interface applies an answer only if its `seq` is above the last applied, because
answers may arrive out of order.

HEAD reads carry tickets (`head_reads`, `head_tickets`), so an older read never replaces a newer
HEAD.

### Every other field

The fields of `AppState` besides `session` and `gone`, in the order of the struct. Fields that
exist only in tests (`before_install`, `before_heads_apply`, `before_graph_sync`,
`on_settings_write`, `before_save`, `session_takes`) are left out.

| Field | What | Lifetime |
| --- | --- | --- |
| `config_dir` | where `settings.json` lives; `None` in measurement mode | the run |
| `settings_dir` | where settings are saved: `config_dir`, or `None` when the file could not be read at launch | the run |
| `notices` | sentences for the next session answer, each said once | until told |
| `tabs_changes` | counts session changes, so a graph sync can tell its copy of the tabs is current without the session lock | the run |
| `merge_records` | the queued step records of merges made on GitHub, per repository | the run |
| `theme_order` | held across a theme's save and its application to the window, so themes reach the window in the order saved | the run |
| `saves` | what the settings saves have tried and written (below) | the run |
| `git` | the Git found at launch, or why there is none | the run |
| `writes` | the operation log, the shared `GitRunner`, the login-shell environment (`Writes`) | set once by `start_writes` |
| `writers` | one `RepoWriter` (write queue and step timeline) per open repository, made on first use | until the tab closes |
| `start_watch` | the watcher factory set by `set_watcher` (unset in tests, which watch nothing) | set once |
| `watchers` | one `Watcher` per open tab ([watcher.md](watcher.md)) | until the tab closes |
| `graphs` | one `Graph` per open tab, and first graphs being started ([graph.md](graph.md)) | until the tab closes |
| `graph_listener`, `steps_listener`, `session_listener` | the callbacks set by `on_graph_progress`, `on_steps_changed` and `on_session_changed` in `setup` | set once |
| `ops` | the cancel token of each running operation, by its `op_id` | while it runs (`RunningOp` drops it) |
| `terminals` | the open terminal sessions, at most one per tab | until closed, replaced, or the tab closes |
| `prompts` | the credential prompt hub and the askpass helper's path | set once by `use_prompts` |
| `github` | the GitHub sign-in ([github.md](github.md)) | made on first use, never at launch |
| `pulls`, `pr_kept`, `pull_lists` | pull request facts per repository, in memory only | until the tab closes |
| `clone_dest`, `create_folder` | the folder the clone picker or the `On GitHub` picker returned last | the run |
| `opener` | opens a page on GitHub in the browser (`open_github_page`); tests put their own | the run |
| `device_page` | what a GitHub connect does with its code: opens the device page and puts the code on the pasteboard; tests put their own | the run |

`github` is a `OnceLock` made the first time the interface asks. The comment says why: "never at
launch, so the Keychain is not read before the first window".

### The settings and how they are saved

The settings file is `<app_config_dir>/settings.json` (`src-tauri/src/settings.rs`). It holds the
theme, the recent repositories (at most `RECENT_LIMIT` = 10), the open tabs and the active one, the
graph's commit limit, whether a merge fast-forwards, the pull mode, the auto fetch interval and each
repository's priority branches. Every field is listed with its default in
[../reference/settings.md](../reference/settings.md).

Reading (`settings::read`):

- First, the temporary files of saves that never ended are removed: a regular file (never a link)
  named exactly `.perseus-<12 lowercase hex digits>.tmp`, last modified more than an hour ago
  (`remove_leftovers`). A failure to list or remove is ignored.
- A missing file gives the defaults.
- A file that is not JSON is kept as `settings.json.bad` and the defaults are used, so a bad file
  never stops launch.
- A missing field gives its default; an extra field is ignored.
- A theme, commit limit, merge switch, pull mode, auto fetch interval or priority list of the wrong
  kind or out of range gives its default or nearest allowed value, and the rest of the file is
  kept. A commit limit outside its range is brought to the nearest end and an auto fetch interval
  into its range (0 stays off). A priority list keeps only its branch names, the first of repeats,
  at most 16.
- A wrong kind in `recent`, `open_tabs` or `active_tab` makes the whole file unreadable as
  settings: it is kept as `settings.json.bad` and every setting falls back to its default.
- Any other error (no permission, an I/O error) leaves the file alone. The run uses the defaults,
  saves nothing (`settings_dir` is `None`), and says once: "Settings could not be read, so this run
  uses the defaults and saves nothing. Your settings file is unchanged."

Writing (`settings::save`) is atomic: a new, randomly named file created only if nothing has that
name (so the new file is never a symbolic link, and never shared with another running copy; a
settings folder that is itself a link is still followed), then a rename. With `sync`, the file
reaches the disk (`sync_all`) before the rename, "so a power loss never leaves an empty file"
(`needs_sync`).

When a change is written:

- Settings changes made by a command (`set_theme_applied`, `set_graph_commit_limit`,
  `set_merge_fast_forward`, `set_pull_mode`, `set_auto_fetch_seconds`, priority changes) are
  written at once by `keep_settings`, while the session lock is held. A failed write fails the
  command and changes nothing. A slow disk therefore holds the session lock for that long.
- Session changes (tabs opened or closed) are written after the session lock is released
  (`save_unless_newer`), so commands read the session meanwhile. The change is kept either way. A
  failed save is said in the next session answer ("Your open tabs and recent repositories could not
  be saved. …") and tried again at the next change.
- A change of the active tab alone is not written at once (`needs_sync`): it happens on every tab
  click and is not worth a disk sync. It is written with the next save, or at exit
  (`save_at_exit`, which holds the session lock and then `saves` while it writes).

Saves are numbered (`Session::settings_seq`). `saves: Mutex<Saves>` records the newest settings
tried and written. A save of older settings that comes after a newer one writes nothing, because
the newer settings hold its change too. Every write of the file happens while `saves` is held, so
writes reach the file one at a time and in order.

Until the saved tabs have been restored, every save keeps them, ahead of any tab opened meanwhile.

Measurement mode (`AppState::without_settings`) reads and writes no settings file.

### Lock order

Each lock's field comment states its place. Together:

- `theme_order` is taken first, before `session`.
- `graphs`, then `session`, then `gone`. `graphs` is never taken while `session`, `watchers` or
  `writers` is held, and no store starts while it is held.
- `watchers` is locked before `session` when both are needed.
- `writers` is held across the open check (which takes `session`, then `gone`) and the insert, so
  `close` can never leave a writer behind for a closed tab.
- `saves` is taken alone or after `session`; no other lock is taken while it is held.
- `gone` comes after `session`; no other lock is taken while it is held.
- `pulls` may take `session` while held and is never taken while another `AppState` lock is held.
  `pr_kept` is as `pulls` and never taken while `pulls` is held; `pull_lists` as `pulls`, never
  while `pulls` or `pr_kept` is held.
- `notices`, `ops`, `terminals`, `clone_dest` and `create_folder` are taken alone.
- The prompt hub's own lock is taken alone, never with an `AppState` lock.

Readers clone what they need (an `Arc<Graph>`, a `Repo`, a terminal session) and work after the
lock is released. The one place a repository is opened under an `AppState` lock is
`sync_watchers`: it holds `watchers` while it starts each new watcher, and starting one opens the
repository once (`common_dir` through `gix_for_read`) and spawns the `perseus-watch` thread. The
session lock is not held then. Outside tests, every lock recovers after a panic elsewhere (the
`lock` helpers use `into_inner`).

## Events

Events go from the command layer to the interface only. Each is a Rust type registered in
`events::all()` (`src-tauri/src/events.rs`), which also puts it in the generated bindings as
`events.<name>` with a `listen` function. Payload fields are listed in
[../reference/events.md](../reference/events.md).

| Event | Sent when | Sent by | Listened to in |
| --- | --- | --- | --- |
| `RepoChanged { id, scopes }` | a repository changed: the watcher saw it, or a write finished | `events::repo_changed` | `src/ipc/events.ts` (`onRepoChanged`), used by `changes/statusStore.ts`, `changes/ChangesPanel.tsx`, `layout/Workspace.tsx`, `conflicts/ConflictEditor.tsx`, `conflicts/autoResolve.tsx`, `ghost/ghostStore.ts`, `remotes/push.ts` |
| `RepoGone { id }` | a tab's folder disappeared, or a session read found it gone | `events::repo_gone`, `session_restore` | `onRepoGone`, used by `statusStore.ts`, `ChangesPanel.tsx`, `Workspace.tsx`, `remotes/push.ts`, `remotes/ops.ts` |
| `GraphProgress` | more of a graph is known; at most 10 a second per graph, the last with `complete: true` | `graph_progress` in `lib.rs` | `onGraphProgress`, used by `graph/GraphCanvas.tsx`, `graph/SearchBox.tsx`, `palette/commitSearch.ts` |
| `StepsChanged { id }` | a repository's timeline of steps changed | every `RepoWriter`, through `on_steps_changed` | `steps/store.ts` |
| `OpLogAdded` | a command was added to the operation log | the `OpLog` made in `start_writes` | `oplog/OpLogPanel.tsx` |
| `OpProgress` | a clone, fetch, pull or push made progress; at most ten a second per operation, the last always sent | `events::op_progress` | `remotes/ops.ts` |
| `ClonePasswordIgnored` | the address given to a clone held a password, which was not used | the clone command | `remotes/ops.ts`, which says so once in an information notice |
| `PrCreateSending` | a pull request create ended its push and is about to make its first request | the create command | `onPrCreateSending`, used by `pulls/create.ts` |
| `PromptRequested` | Git or SSH asks for a username, password or passphrase | the prompt service (`lib.rs` setup) | `remotes/prompts.tsx` |
| `PromptWithdrawn` | the prompt shown is no longer wanted | the prompt service | `remotes/prompts.tsx` |
| `GithubSignInBlocked` | the sign-in will not answer HTTPS here: the repository's own settings change how it connects | the prompt service | `github/SignInLayer.tsx` |
| `GithubSignInNeeded` | GitHub is not connected and a foreground network run to GitHub over HTTPS is about to start | the prompt service | `github/SignInLayer.tsx` |
| `GithubSignInPushBlocked` | the sign-in will not answer pushes here: a `pre-push` or `reference-transaction` hook | the prompt service | `github/SignInLayer.tsx` |
| `FetchStatusChanged` | a repository's fetch status changed | `src-tauri/src/auto_fetch.rs` | `remotes/autoFetch.ts` |
| `AutoFetchFailed` | the first background fetch failure of a streak | `auto_fetch.rs` | `remotes/autoFetch.ts` |
| `MergeNotRecorded` | a merge made on GitHub could not be recorded as a step | `commands/pull_panel.rs` | `pulls/mergeNotRecorded.ts` |

An event that fails to send is logged to standard error or ignored ("Only fails once the window is
gone"). Nothing waits for the interface to receive an event.

The terminal's output does not use events. `term_open` takes a Tauri `Channel` (`on_data`) that
carries raw bytes, with flow control: the interface acknowledges what it processed (`term_ack`), and
output stops at one `OUTPUT_WINDOW` (1 MiB) unacknowledged (`src-tauri/src/commands/terminal.rs`).

The helpers in `src/ipc/events.ts` filter by repository id and return a function that stops
listening, safe to call before the listener is in place. `onRepoGone` takes a `ready` callback,
called once the listener is in place (or could not be): the workspace uses it so a `RepoGone` sent
before it listened is not missed.

## How the interface holds state

There is no global store library. State lives in three kinds of places.

**React state, for what one component shows.** `App.tsx` holds the tabs, the active tab id and the
recent list, exactly as the last applied `SessionState` says ("The core owns tabs, the active tab
and the recent list: show exactly what it returns"). `Workspace.tsx` holds the selection, the run,
the pane widths, the open menu and dialog, and whether the folder is gone. Only the active tab's
workspace is mounted (`key={active.id}`).

**Module stores outside React.** Most are keyed by repository (a `Map<RepoId, …>`) and have a
subscribe function, read with `useSyncExternalStore` or a callback. They survive a tab switch,
which unmounts the workspace. Three are not keyed by repository: the operations (a list of runs,
each naming its repository), the notifications (one list for the session), and the active refs
(the active workspace's copy only).

| Store | File | Holds |
| --- | --- | --- |
| status | `changes/statusStore.ts` | each repository's status, read once for every panel that shows it |
| steps | `steps/store.ts` | each repository's timeline of steps |
| write gate | `layout/writeGate.ts` | the write running in each repository, followed one by one (`useRunningWrite`) or all at once by the status bar's running indicator (`useRunningWrites`) ([interface.md](interface.md)) |
| view | `layout/viewState.ts` | per tab: selected commit, scroll position, pane widths, branch column width, search query, open diff |
| panel | `layout/panelState.ts` | per tab: the bottom panel's member; for the whole window: collapsed or not, the log entry or step to mark |
| ghost | `ghost/ghostStore.ts` | per tab: the forecast for the action about to be chosen |
| operations | `remotes/ops.ts` | the running (and just cancelled) clones, fetches, pulls and pushes, each with its `op_id`, its phase and percentage, for the status bar's running indicator |
| fetch status | `remotes/autoFetch.ts` | each repository's fetch status |
| pull requests | `pulls/store.ts` | each repository's pull requests |
| priority | `priority/priority.ts` | each repository's priority branches |
| folds | `refs/folds.ts` | the folded folders and remotes of the references panel |
| notifications | `notify/store.ts` | every notification of the session, at most `MAX_NOTIFICATIONS` |
| active refs | `status/activeRefs.ts` | the active workspace's last references read, for the status bar |

**Objects outside React, per component.** The graph's `GraphView` class holds everything that
changes per frame ([graph.md](graph.md)). Each tab's xterm instance and scrollback live in
`terminal/XtermHost.tsx`, kept while the tab is open, and go on processing output while hidden;
`terminal/sessions.ts` holds the session id and the queue of typed input.

When a tab leaves the session (closed, dropped, or replaced under a new id), `forgetTab` in
`App.tsx` acts once its view is gone. It ends the terminal and drops the panel, view, conflict
drafts, commit draft, steps, priority, finish state, fetch state, pull requests and folds. It
cancels the repository's running operations (`cancelRepoOps`) and removes the buttons of
notifications that act on it (`forgetNotices`); the notifications themselves stay.

Three stores are not in `forgetTab`:

- The status store and the ghost store drop a repository's entry themselves, when its last
  listener leaves; the ghost store only when it also holds no request and no ghost.
- The write gate (`layout/writeGate.ts`) has no path that forgets a repository: the entry for a
  closed repository stays in its map for the rest of the run. `RepoId`s are never reused, so no
  later tab gets that entry.
- The active refs are replaced on each references read of the active workspace and cleared when
  the app unmounts.

### The status store

`changes/statusStore.ts` reads a repository's status once for everyone who shows it (the working
changes and the conflict banner):

- Reads never overlap. One asked for while another runs is made once that one ends, so answers
  arrive in order.
- A read is made when a listener subscribes (unless one is on its way), on every `RepoChanged` of
  the repository, whatever its scopes, and when `refreshStatus` asks, as after every write.
- An answer equal to the last tells no one, so an unchanged status re-renders nothing. After a
  failed read, the next answer is told even when it is equal.
- After a whole-file stage or unstage succeeds, `moveEarly` moves the rows at once from the held
  status, where that status determines the result (`earlyStatus`), unless the status held came
  from a read started after the write began. This is the one prediction the interface makes. The
  read made after the write replaces it; a read that started before the move is not applied, and
  is made again.
- Once the repository is gone nothing more is read.

The command layer coalesces too (`StatusRuns`, see [reads.md](reads.md)), so a burst of events
costs at most one running and one queued status read per repository.

### The steps store

`steps/store.ts` reads a repository's steps when a reader first asks (`useSteps`) and again on every
`StepsChanged` for it. Reads may overlap; an older answer arriving after a newer one is dropped. The
first read waits until `StepsChanged` is listened for, so a change announced in between is not
missed. A failed read is said and tried again once after `STEPS_RETRY_MS` = 1,000 ms. A repository
nobody asked about is never read.

## From a change on disk to the screen

Take a branch moved by `git commit` in a terminal outside the app.

1. Git writes `.git/refs/heads/main` (through a lock file) and the reflog. FSEvents reports the
   paths to the tab's watcher.
2. The watcher sorts the paths: the lock file and the log count for nothing, the ref is `Refs`
   ([watcher.md](watcher.md)). It waits for `QUIET` = 100 ms without events (at most `MAX_WAIT` =
   500 ms), checks the folder is still there, and calls `on_change` on its own thread with `Refs`
   (and `Index`, when the commit also rewrote the index, as a commit of staged changes does).
3. `events::repo_changed` calls `AppState::repo_changed`. A `Refs` scope calls `refs_changed`,
   which starts a new graph for the tab (or queues one behind a replacement still walking). The
   store starts its walk thread and returns at once.
4. It sends `RepoChanged { id, scopes }` with the same scopes.
5. In the interface:
   - `Workspace` marks the references as behind and calls `RefsPanel.refresh`, which asks
     `refs_list`. The answer updates the panel, the toolbar, the status bar and the graph's pill
     marks, and withdraws menus, dialogs and confirmations whose subject went.
   - The status store asks `status`.
   - The ghost store asks its forecast again, if a request stands.
6. The new graph's walk sends `GraphProgress` with the next generation. `GraphView.apply` takes it,
   the row cache moves to the new generation, and the view keeps drawing the old rows until the new
   rows for the visible range arrive, then draws them in one frame.

A write made in the app takes the same path from step 3: most write commands call
`events::repo_changed` with the scopes they may have changed as soon as they return, whether they
succeeded or failed, directly or through a helper such as `after_push` (`commands/remote.rs`) ("so
the interface refetches real state and never predicts it", `commands/index.rs`). Some writes do not
report their change themselves (a pull request checkout, which the watcher reports; dropping an undo
step, which sends only `StepsChanged`; a clone and `git init`, which open a new tab; and others):
the checked list is on [../reference/commands.md](../reference/commands.md#shared-rules). Where a
write does report, the watcher then sees the same change on disk and reports it again; the second
round finds the graph already replaced (or queues at most one more) and the status reads coalesce.

A folder that disappears takes the other branch: the watcher calls `on_gone`, `mark_gone` marks the
tab and ends its terminal, and `RepoGone` reaches the interface. The workspace then shows "This
repository is no longer available." and withdraws everything it had asked.

## Rules a change must keep

- The core owns the session. The interface shows what `session_restore` answers, applies answers in
  `seq` order, and never edits its copy of the tabs.
- Every change of a repository, from the watcher or from a write, goes through
  `events::repo_changed`. A new write command calls it as soon as it returns, on success and on
  failure. The writes that do not call it themselves are listed, each with how its change reaches
  the screen, on [../reference/commands.md](../reference/commands.md#shared-rules).
- A new event is a type registered in `events::all()`; the bindings are regenerated
  (`npm run bindings`).
- Nothing in the command layer waits on the interface. Locks are taken in the order above. No
  repository is read and no store started while one is held, except that `sync_watchers` starts new
  watchers (opening each repository once) while holding `watchers`.
- A store kept outside React that is keyed by repository is forgotten in `forgetTab`, or drops its
  own entry when its last listener leaves (status, ghost). The write gate is the exception: it
  keeps a closed repository's entry.
- A change of the active tab alone does not sync the disk.

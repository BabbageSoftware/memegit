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
  reused. The interface never names a repository by path.
- `gone: Mutex<HashSet<RepoId>>` holds open tabs whose folder disappeared (`mark_gone`). A gone
  tab's commands fail with "The folder … is missing. Close its tab, or restore the folder and open
  it again." A closed tab's commands fail with "That repository is no longer open."

Every session change goes through `AppState::change`. It applies the change to a copy of the
session, works out the settings it implies, swaps the copy in, then (with the session lock
released) saves the settings if needed, syncs the watchers and the graphs, and tells the session
listener (the auto fetch timer). The comment on `lock` says why a copy: "A panic while holding the
lock leaves the session usable: every change is applied to a copy and swapped in whole."

`open` activates a repository that is already open instead of opening it twice, unless its tab is
gone; then the tab is replaced in its place under a new id. `close` makes the tab to the right
active (else the left). `forget` then drops what is kept for the tab besides the session: its write
queue, its gone mark, its pull requests and its terminal. Its watcher and graph went with the
session change.

`session_restore` (`restore_telling`) answers `SessionState`: the tabs with their HEADs, the active
index, the recent list, `dropped` and `notices` (first answer of a run only), and `seq`. The first
call of a run reopens the saved tabs (`restore_saved`), ahead of any tab opened meanwhile. A saved
path that exists and is not a repository loses its tab and leaves the recent list. One that cannot
be reached keeps its tab as a gone tab, with a notice. Repositories are opened and HEADs read with
no lock held. `seq` grows by one with every answer: the interface applies an answer only if its
`seq` is above the last applied, because answers may arrive out of order.

HEAD reads carry tickets (`head_reads`, `head_tickets`), so an older read never replaces a newer
HEAD.

### Everything else it holds

| Field | What | Lifetime |
| --- | --- | --- |
| `git` | the Git found at launch, or why there is none | the run |
| `writes` | the operation log, the shared `GitRunner`, the login-shell environment (`Writes`) | set once by `start_writes` |
| `writers` | one `RepoWriter` (write queue and step timeline) per open repository, made on first use | until the tab closes |
| `watchers` | one `Watcher` per open tab ([watcher.md](watcher.md)) | until the tab closes |
| `graphs` | one `Graph` per open tab, and first graphs being started ([graph.md](graph.md)) | until the tab closes |
| `ops` | the cancel token of each running operation, by its `op_id` | while it runs (`RunningOp` drops it) |
| `terminals` | the open terminal sessions, at most one per tab | until closed, replaced, or the tab closes |
| `prompts` | the credential prompt hub and the askpass helper's path | set once by `use_prompts` |
| `github` | the GitHub sign-in ([github.md](github.md)) | made on first use, never at launch |
| `pulls`, `pr_kept`, `pull_lists` | pull request facts per repository, in memory only | until the tab closes |
| `merge_records` | the queued step records of merges made on GitHub | the run |
| `clone_dest`, `create_folder` | the folder the clone picker or the `On GitHub` picker returned last | the run |
| `notices` | sentences for the next session answer, each said once | until told |

`github` is a `OnceLock` made the first time the interface asks. The comment says why: "never at
launch, so the Keychain is not read before the first window".

### The settings and how they are saved

The settings file is `<app_config_dir>/settings.json` (`src-tauri/src/settings.rs`). It holds the
theme, the recent repositories (at most `RECENT_LIMIT` = 10), the open tabs and the active one, the
graph's commit limit, whether a merge fast-forwards, the pull mode, the auto fetch interval and each
repository's priority branches. Every field is listed with its default in
[../reference/settings.md](../reference/settings.md).

Reading (`settings::read`):

- A missing file gives the defaults.
- A file that is not JSON is kept as `settings.json.bad` and the defaults are used, so a bad file
  never stops launch.
- A hand-edited value out of range falls back to the default or the nearest allowed value; the
  rest of the file is kept.
- Any other error (no permission, an I/O error) leaves the file alone. The run uses the defaults,
  saves nothing (`settings_dir` is `None`), and says once: "Settings could not be read, so this run
  uses the defaults and saves nothing. Your settings file is unchanged."

Writing (`settings::save`) is atomic: a temporary file, then a rename. With `sync`, the file reaches
the disk (`sync_all`) before the rename, so a power loss never leaves an empty file.

When a change is written:

- Settings changes made by a command (`set_theme_applied`, `set_graph_commit_limit`,
  `set_merge_fast_forward`, `set_pull_mode`, `set_auto_fetch_seconds`, priority changes) are
  written at once, inside the change, by `keep_settings`. A failed write fails the command and
  changes nothing.
- Session changes (tabs opened or closed) are written after the session lock is released
  (`save_unless_newer`), so commands read the session meanwhile. The change is kept either way. A
  failed save is said in the next session answer ("Your open tabs and recent repositories could not
  be saved. …") and tried again at the next change.
- A change of the active tab alone is not written at once (`needs_sync`): it happens on every tab
  click and is not worth a disk sync. It is written with the next save, or at exit
  (`save_at_exit`).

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
lock is released. Every lock recovers after a panic elsewhere (`lock` uses `into_inner`).

## Events

Events go from the command layer to the interface only. Each is a Rust type registered in
`events::all()` (`src-tauri/src/events.rs`), which also puts it in the generated bindings as
`events.<name>` with a `listen` function. Payload fields are listed in
[../reference/events.md](../reference/events.md).

| Event | Sent when | Sent by | Listened to in |
| --- | --- | --- | --- |
| `RepoChanged { id, scopes }` | a repository changed: the watcher saw it, or a write finished | `events::repo_changed` | `src/ipc/events.ts` (`onRepoChanged`), used by `changes/statusStore.ts`, `changes/ChangesPanel.tsx`, `layout/Workspace.tsx`, `conflicts/ConflictEditor.tsx`, `ghost/ghostStore.ts`, `remotes/push.ts` |
| `RepoGone { id }` | a tab's folder disappeared, or a session read found it gone | `events::repo_gone`, `session_restore` | `onRepoGone`, used by `statusStore.ts`, `ChangesPanel.tsx`, `Workspace.tsx`, `remotes/push.ts`, `remotes/ops.ts` |
| `GraphProgress` | more of a graph is known; at most 10 a second per graph, the last with `complete: true` | `graph_progress` in `lib.rs` | `onGraphProgress`, used by `graph/GraphCanvas.tsx`, `graph/SearchBox.tsx`, `palette/commitSearch.ts` |
| `StepsChanged { id }` | a repository's timeline of steps changed | every `RepoWriter`, through `on_steps_changed` | `steps/store.ts` |
| `OpLogAdded` | a command was added to the operation log | the `OpLog` made in `start_writes` | `oplog/OpLogPanel.tsx` |
| `OpProgress` | a clone, fetch, pull or push made progress; at most ten a second per operation, the last always sent | `events::op_progress` | `remotes/ops.ts` |
| `ClonePasswordIgnored` | the address given to a clone held a password, which was not used | the clone command | `remotes/ops.ts` |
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

**Module stores outside React, keyed by repository.** Each is a `Map<RepoId, …>` with a subscribe
function, read with `useSyncExternalStore` or a callback. They survive a tab switch, which unmounts
the workspace.

| Store | File | Holds |
| --- | --- | --- |
| status | `changes/statusStore.ts` | each repository's status, read once for every panel that shows it |
| steps | `steps/store.ts` | each repository's timeline of steps |
| write gate | `layout/writeGate.ts` | the write running in each repository ([interface.md](interface.md)) |
| view | `layout/viewState.ts` | per tab: selected commit, scroll position, pane widths, branch column width, search query, open diff |
| panel | `layout/panelState.ts` | per tab: the bottom panel's member, collapsed or not, the log entry or step to mark |
| ghost | `ghost/ghostStore.ts` | per tab: the forecast for the action about to be chosen |
| operations | `remotes/ops.ts` | running clones, fetches, pulls and pushes, by `op_id` |
| fetch status | `remotes/autoFetch.ts` | each repository's fetch status |
| pull requests | `pulls/store.ts` | each repository's pull requests |
| priority | `priority/priority.ts` | each repository's priority branches |
| folds | `refs/folds.ts` | the folded folders and remotes of the references panel |
| notifications | `notify/store.ts` | every notification of the session, at most `MAX_NOTIFICATIONS` |
| active refs | `status/activeRefs.ts` | the active workspace's last references read, for the status bar |

**Objects outside React, per component.** The graph's `GraphView` class holds everything that
changes per frame ([graph.md](graph.md)). The terminal's xterm instance and scrollback live in
`terminal/sessions.ts` and go on processing output while hidden.

When a tab leaves the session (closed, dropped, or replaced under a new id), `forgetTab` in
`App.tsx` drops what each store keeps for it, once its view is gone: the terminal, panel, view,
operations, conflict drafts, commit draft, notices, steps, priority, finish state, fetch state, pull
requests and folds. The status store drops its entry by itself when it has no listener left.

### The status store

`changes/statusStore.ts` reads a repository's status once for everyone who shows it (the working
changes and the conflict banner):

- Reads never overlap. One asked for while another runs is made once that one ends, so answers
  arrive in order.
- A read is made when a listener subscribes (unless one is on its way), on every `RepoChanged` of
  the repository (any scope), and when `refreshStatus` asks, as after every write.
- An answer equal to the last tells no one, so an unchanged status re-renders nothing.
- After a whole-file stage or unstage succeeds, `moveEarly` moves the rows at once from the held
  status, where that status determines the result (`earlyStatus`). This is the one prediction the
  interface makes. The read made after the write replaces it.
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
   500 ms), checks the folder is still there, and calls `on_change([Refs])` on its own thread.
3. `events::repo_changed` calls `AppState::repo_changed`. A `Refs` scope calls `refs_changed`,
   which starts a new graph for the tab (or queues one behind a replacement still walking). The
   store starts its walk thread and returns at once.
4. It sends `RepoChanged { id, scopes: [Refs] }`.
5. In the interface:
   - `Workspace` marks the references as behind and calls `RefsPanel.refresh`, which asks
     `refs_list`. The answer updates the panel, the toolbar, the status bar and the graph's pill
     marks, and withdraws menus, dialogs and confirmations whose subject went.
   - The status store asks `status`.
   - The ghost store asks its forecast again, if a request stands.
6. The new graph's walk sends `GraphProgress` with the next generation. `GraphView.apply` takes it,
   the row cache moves to the new generation, and the view keeps drawing the old rows until the new
   rows for the visible range arrive, then draws them in one frame.

A write made in the app takes the same path from step 3: every write command calls
`events::repo_changed` with the scopes it may have changed as soon as it returns, whether it
succeeded or failed ("so the interface refetches real state and never predicts it",
`commands/index.rs`). The watcher then sees the same change on disk and reports it again; the
second round finds the graph already replaced (or queues at most one more) and the status reads
coalesce.

A folder that disappears takes the other branch: the watcher calls `on_gone`, `mark_gone` marks the
tab and ends its terminal, and `RepoGone` reaches the interface. The workspace then shows "This
repository is no longer available." and withdraws everything it had asked.

## Rules a change must keep

- The core owns the session. The interface shows what `session_restore` answers, applies answers in
  `seq` order, and never edits its copy of the tabs.
- Every change of a repository, from the watcher or from a write, goes through
  `events::repo_changed`. A new write command calls it as soon as it returns, on success and on
  failure.
- A new event is a type registered in `events::all()`; the bindings are regenerated
  (`npm run bindings`).
- Nothing in the command layer waits on the interface. Locks are taken in the order above, and no
  repository is read and no store started while one is held.
- A store kept outside React is keyed by repository and forgotten in `forgetTab`.
- A change of the active tab alone does not sync the disk.

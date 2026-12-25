# Layers

memegit is built in layers. Each layer may call the one below it and never the one above. This page
says what each layer holds, what it may and may not do, what crosses between them, which threads
run what, and how the app starts.

## The layers

From the top:

1. `src/`: the interface, React 19 and TypeScript in the window's webview.
2. `src-tauri/src/`: the command layer, the Tauri 2 app crate `memegit`.
3. `crates/core/`: the Git core, the library `memegit-core`.
4. Git itself, run as a child process for every write.

Beside them sit two programs: `crates/askpass/` (`memegit-askpass`, shipped inside the app) and
`crates/fixtures/` (`memegit-fixtures`, a build tool, never shipped).

The Rust workspace is the root `Cargo.toml`, with members `src-tauri` and `crates/*`.

### `src/`: the interface

Everything the person sees. It knows a repository only by its `RepoId` and through the commands in
`src/ipc/bindings.ts`.

It may:

- call commands and listen to events, all through `src/ipc/bindings.ts` and the helpers in
  `src/ipc/events.ts`;
- keep state for display (see [state-and-events.md](state-and-events.md));
- start a write only through the write gate (see [interface.md](interface.md)).

It may not:

- read files, start processes, or reach the network. The window's capability
  (`src-tauri/capabilities/default.json`) grants only `core:default` and
  `core:event:allow-listen`: "No shell, fs, http, or dialog access." The content security policy
  in `src-tauri/tauri.conf.json` allows connections only to the IPC endpoints.
- predict the result of a write. After a write it reads the real state again. The one exception is
  the status store's early move of a whole-file stage or unstage (`moveEarly`), replaced by the
  read that follows.
- keep its own copy of the tabs. The core owns them.

### `src-tauri/src/`: the command layer

The app crate. It turns commands from the interface into calls to the core, holds the state between
commands (`state.rs`), and sends events. It owns everything that is about the app, not about Git:

- the settings file (`settings.rs`);
- the session: tabs, the active tab, the recent list (`state.rs`);
- the background fetch timer (`auto_fetch.rs`);
- the credential prompt service's folder and lifetime (`prompts.rs`);
- the measurement mode used by the speed scripts (`measure.rs`);
- the native folder pickers (`tauri-plugin-dialog`, in `commands/repo.rs`).

Commands live in `src-tauri/src/commands/`, one module per subject (`repo`, `read`, `index`,
`history`, `remote`, `worktree`, `flow`, `steps`, `terminal`, `priority`, `pulls`, `pull_panel`,
`github`, `github_repos`, `auto_fetch`, `misc`). `lib.rs` lists every command in `specta_builder`.

It may:

- call the core, and Tauri for windows, events and channels;
- read and write the settings file.

It may not:

- hold Git logic. A command looks the repository up, runs the core's function off the main thread,
  and reports the change.
- read a repository or start a graph while one of its locks is held (see the lock order in
  [state-and-events.md](state-and-events.md)).
- block the main thread. Every command that reads or writes a repository runs on a blocking thread.

### `crates/core/`: the Git core

"memegit-core: all Git logic. No Tauri dependency." (`crates/core/src/lib.rs`). Its tests run
without a window.

| Module | What |
| --- | --- |
| `repo.rs` | `Repo`: opening a repository, the paths, a fresh `gix` handle per read |
| `read/` | every read, in-process with `gix` ([reads.md](reads.md)) |
| `graph/` | the commit graph ([graph.md](graph.md)) |
| `watch.rs` | the file watcher ([watcher.md](watcher.md)) |
| `write/` | every change to a repository, through real `git` ([writes.md](writes.md)) |
| `steps/` | the timeline of steps and their undo ([undo.md](undo.md)) |
| `oplog.rs` | the operation log of every Git command run |
| `prompt/` | the credential prompt hub and its socket |
| `github/` | the GitHub sign-in and requests ([github.md](github.md)) |
| `terminal.rs` | the embedded terminal's pseudo-terminal |
| `platform/` | macOS specifics: finding Git, the login shell's environment, private folders |
| `error.rs` | `CoreError` and `ErrorKind` |

It may:

- read repositories in-process with `gix`;
- run `git` as a child, only through `GitRunner` (`write/runner.rs`): an explicit argument vector
  and working directory, never a shell, a fixed environment so no prompt or editor opens,
  cancellable, logged;
- talk to GitHub's two fixed hosts, only in `github/`.

It may not:

- depend on Tauri, or know about tabs, settings or the interface;
- write a repository in-process. Every change runs real `git` through the repository's write queue
  (`RepoWriter`, `write/queue.rs`: one at a time, in the order they arrived).
- start a program a repository's configuration names while reading (no filters, no text conversion
  in reads; see [reads.md](reads.md)).

### `crates/askpass/`: the prompt helper

`memegit-askpass` is run by Git and SSH (as `GIT_ASKPASS` and `SSH_ASKPASS`) when they need a
username, password or passphrase. It asks the running app over a private socket and prints the
answer. It uses only the standard library and repeats the frame protocol of
`memegit_core::prompt` (a 4-byte big-endian length, at most 64 KiB) instead of linking the core. On
any failure it prints nothing and exits 1. It never prints its token. It ships as a bundled
binary (`bundle.externalBin` in `tauri.conf.json`). The rules around it are in
[security.md](security.md).

### `crates/fixtures/`: the benchmark repositories

`memegit-fixtures` writes the repositories every speed gate measures against: `history` (100,000
commits) and `tree` (50,000 files). It writes each through one streamed `git fast-import` with fixed
dates and seeded content, so a seed always gives the same hashes. A fixture is built in
`<dir>.partial` and renamed into place when done; an existing repository is kept. `npm run fixtures`
builds both under `target/fixtures/`.

## What crosses between the interface and the command layer

Only three things cross:

- **Commands.** The interface calls `commands.<name>(…)` from `src/ipc/bindings.ts`, which invokes
  the Rust command of the same name in snake case. A command resolves with its result or rejects
  with a `CoreError`.
- **Events.** The command layer sends typed events; the interface listens with
  `events.<name>.listen` (see [state-and-events.md](state-and-events.md)).
- **Channels.** The terminal's output is a Tauri `Channel` of bytes passed to `term_open`.

Command names, arguments, results and payloads are listed in
[../reference/commands.md](../reference/commands.md) and
[../reference/events.md](../reference/events.md).

### The generated bindings

`src/ipc/bindings.ts` is generated by tauri-specta from the Rust types and commands. It is never
edited by hand ("This file has been generated by Tauri Specta. Do not edit this file manually.").

- `specta_builder` in `src-tauri/src/lib.rs` lists every command (`collect_commands!`), every event
  (`events::all()`) and `CoreError`. It is the one source of the bindings and of the invoke handler,
  so the two cannot disagree.
- The test `bindings_are_current` (in `lib.rs`) exports the bindings to a temporary file and fails
  with "src/ipc/bindings.ts is stale: run `npm run bindings`" when the committed file differs.
- `npm run bindings` runs that test with `UPDATE_BINDINGS=1`, which writes the file instead.

The Rust doc comments become the TypeScript doc comments, so a command's contract is written once.

### Types that cross

- `RepoId` is a number. The interface never names a repository by path after opening it.
- Commit ids are 40-character hexadecimal strings. Commands that take one check it.
- Repository text (names, messages, paths, author names) is a `String`, decoded lossily from Git's
  bytes. The interface shows it through `visibleText` or `oneLine` (see
  [interface.md](interface.md)).
- 64-bit numbers that cannot reach 2^53 are typed as TypeScript `number` with a `#[specta(type =
  …)]` override (the bindings refuse `usize` and `u64` otherwise). `CoreError.log_entry` is one.
- A type whose serialized form differs from its input form appears twice in the bindings, the
  output one with a `_Serialize` suffix (`RepoInfo_Serialize`, `Refs_Serialize`).

`CoreError` (`crates/core/src/error.rs`) has a `kind` (`ErrorKind`), a `message` (a sentence the
interface shows as it is), an optional `detail`, and an optional `log_entry`: the operation log
entry of the Git command that failed. `toCoreError` (`src/ipc/errors.ts`) turns any rejection into
a `CoreError`; anything that is not one becomes `Internal`. Every call follows one pattern:
`commands.x().then(use, (e) => report(toCoreError(e)))`.

## Threads

### Off the main thread

Tauri runs commands on its async runtime. A command that touches a repository, the session, or the
settings file moves the work to a blocking thread:

- `off_thread(message, f)` (`commands/mod.rs`) runs `f` with `tauri::async_runtime::spawn_blocking`.
  A panic becomes an `Internal` error with `message` and the panic as detail.
- `off_main(app, f)` (`commands/repo.rs`) does the same with the `AppState`. Its comment says why:
  "never on the main (interface) thread: session commands read repositories and save the settings".
- `blocking(repo, read)` (`commands/read.rs`) runs a read with its own `Repo` clone. "Each read runs
  on a blocking thread with its own Repo handle, so the session lock is held only to look the
  repository up."

### Long-lived threads

| Thread | Started by | Does |
| --- | --- | --- |
| the git lookup | `run` in `lib.rs` | finds Git and runs `git --version` while the window is made |
| `memegit-watch` | each `Watcher` | coalesces file events ([watcher.md](watcher.md)) |
| `memegit-graph` | each `GraphStore` | walks history and lays it out ([graph.md](graph.md)) |
| `memegit-graph-report` | a graph whose report was held back | delivers the held-back progress report |
| the login shell lookup | `EnvSource::start` | reads the login shell's environment once, for `git` children |
| `memegit-prompt-accept`, `memegit-prompt-conn`, `memegit-prompt-events` | `PromptService::start` | accept and serve the askpass helper's connections, and send prompt events |
| the auto fetch timer | `setup`, on the async runtime | fetches the active tab in the background |
| `memegit-term-read`, `memegit-term-deliver`, `memegit-term-exit` | each terminal session | read the pseudo-terminal, pass bytes to the channel, watch for the shell's exit |

### The session lock and the order of locks

`AppState` guards each part of its state with its own lock. The session lock is held only to look a
repository up, clone what is needed, or swap in a changed copy. Nothing reads a repository, starts
a graph, or waits on the interface while holding it. The full lock order is in
[state-and-events.md](state-and-events.md).

Writes are ordered by the repository's write queue (`RepoWriter`, `write/queue.rs`), not by an
`AppState` lock and not by a thread of its own: a write waits for its turn on the async runtime,
and while it waits the session stays free for reads.

## How the app starts

`run` in `src-tauri/src/lib.rs` runs before the window exists.

1. It spawns the git lookup thread (`platform::locate_git`) so `git --version` runs while Tauri
   makes the window and webview.
2. Tauri builds the app with the invoke handler from `specta_builder` and the event registry.
3. `setup` waits for the git lookup (`git_found`). A lookup that panicked counts as Git not found.
4. It parses the measurement arguments (`--measure` and friends; a bad argument exits with code 2).
5. It makes `AppState`: `AppState::new(app_config_dir, git)` reads the settings file; measurement
   mode uses `AppState::without_settings`, which reads and writes none.
6. It applies the saved theme to the window (`app.set_theme`) before the webview paints, so a dark
   setting never flashes light.
7. It starts the credential prompt service in a private folder of the temporary directory and hands
   its hub to the state (`use_prompts`).
8. It starts the writes (`start_writes`) with `EnvSource::start()`. The login shell is read in the
   background; the first `git` child waits for it, nothing else does.
9. It installs the watcher factory (`set_watcher`), the graph progress listener
   (`on_graph_progress`) and the steps listener (`on_steps_changed`).
10. It makes the auto fetch timer, hooks it to session changes (`on_session_changed`) and spawns it.
    The timer does nothing until the window is first shown, and pauses while it is hidden.
11. It puts the state in Tauri's managed state (`app.manage(state)`) before any repository opens.

Nothing in `setup` opens a repository, reads the Keychain, or contacts a host. The saved tabs are
opened by the interface's first `session_restore` call, on a blocking thread. The GitHub sign-in is
made the first time the interface asks about it.

In the webview, `src/main.tsx` reads the settings once, starts the theme, the previews, the auto
fetch listener and the merge-not-recorded listener, and renders `Root`. `App` asks `startup_check`
first: with no usable Git it shows one of "memegit cannot find Git", "memegit needs Git 2.35 or
newer" or "memegit could not start", with a Retry button. Then it calls `session_restore`.
`Root` marks the first frame (`markFirstFrame`), which lets the background fetch start, and
preloads the dialogs only after the first frame and the first graph rows (or after
`PREFETCH_WAIT_MS` = 3,000 ms).

On exit (`RunEvent::Exit`) the app cancels running operations (`cancel_all_ops`), ends the
terminals, ends a GitHub connection in progress, saves the settings (`save_at_exit`), and stops the
prompt service.

## Rules a change must keep

- The core has no Tauri dependency. Anything about tabs, settings or windows stays in the command
  layer.
- Every write runs real `git` through `GitRunner` and the repository's write queue.
- No command touches a repository on the main thread.
- A new command or event is listed in `specta_builder`; the bindings are regenerated with
  `npm run bindings` and committed. The `bindings_are_current` test fails otherwise.
- The interface gets no new Tauri capability. It reaches the system only through commands.
- Nothing at launch opens a repository before the window shows, reads the Keychain, or contacts
  a host.

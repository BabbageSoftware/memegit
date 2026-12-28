# Layers

GitPerseus is built in layers. A layer calls only the layers below it. The command layer reaches the
interface only through events and channels, never by a call. This page
says what each layer holds, what it may and may not do, what crosses between them, which threads
run what, and how the app starts.

## The layers

From the top:

1. `src/`: the interface, React 19 and TypeScript in the window's webview.
2. `src-tauri/src/`: the command layer, the Tauri 2 app crate `perseus`.
3. `crates/core/`: the Git core, the library `perseus-core`.
4. Git itself, run as a child process for every write a command asks for, and for the status of a
   repository that configures a filter driver.

Beside them sit two programs: `crates/askpass/` (`perseus-askpass`, shipped inside the app) and
`crates/fixtures/` (`perseus-fixtures`, a build tool, never shipped).

The Rust workspace is the root `Cargo.toml`, with members `src-tauri` and `crates/*`.

### `src/`: the interface

Everything the person sees. Commands about an open repository take its `RepoId`. Every command is
in `src/ipc/bindings.ts`, and its signatures there say which take a path:

- a file in the open repository's working tree: `diff_commit_file`, `diff_worktree_file`, `stage`,
  `unstage`, `stage_lines`, `unstage_lines`, `discard`, `file_read`, `file_write`,
  `conflict_sides`, `conflict_take`, `conflict_mark_resolved`, `conflict_merge_tool`, and
  `undo_cover` for a `Discard` request;
- a folder to open or make a repository in: `clone`'s `dest`, `worktree_add`'s `folder`,
  `worktree_open`'s `path` and `github_create`'s `NewRepo.folder`;
- another worktree of the open repository: `worktree_look`'s and `worktree_remove`'s `path`.

The folder pickers (`repo_open_dialog`, `repo_init_dialog`, `pick_directory`,
`worktree_pick_folder`, `github_pick_folder`) take no path, and `repo_open_recent` takes an index
into the recent list.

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
- change the tabs itself. The core owns them; `App.tsx` shows the last session answer it applied.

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
`github`, `github_repos`, `auto_fetch`, `misc`). Three live elsewhere: `app_version` in `lib.rs`,
and `measure_mark` and `measure_config` in `measure.rs`. `lib.rs` lists every command in
`specta_builder`.

It may:

- call the core, and Tauri for windows, events and channels;
- read and write the settings file.

It may not:

- hold Git logic. A command looks the repository up, runs the core's function off the main thread,
  and reports the change.
- read a repository or start a graph while one of its locks is held. The one exception is
  `sync_watchers`: it starts each new watcher, which opens the repository once and spawns its
  thread, while holding the `watchers` lock (see the lock order in
  [state-and-events.md](state-and-events.md)).
- block the main thread. Every read, and every command that works on the session or the settings
  file, runs on a blocking thread. A write runs as an async task on the async runtime (see
  "Threads" below).

### `crates/core/`: the Git core

"perseus-core: all Git logic. No Tauri dependency." (`crates/core/src/lib.rs`). Its tests run
without a window.

| Module | What |
| --- | --- |
| `repo.rs` | `Repo`: opening a repository, the paths, a fresh `gix` handle per read |
| `read/` | the reads, in-process with `gix`; status may run `git` ([reads.md](reads.md)) |
| `graph/` | the commit graph ([graph.md](graph.md)) |
| `watch.rs` | the file watcher ([watcher.md](watcher.md)) |
| `write/` | the writes, through real `git` and the write queue ([writes.md](writes.md)) |
| `steps/` | the timeline of steps and their undo ([undo.md](undo.md)) |
| `oplog.rs` | the operation log of the Git commands `GitRunner::run` ran |
| `prompt/` | the credential prompt hub and its socket |
| `github/` | the GitHub sign-in and requests ([github.md](github.md)) |
| `terminal.rs` | the embedded terminal's pseudo-terminal |
| `platform/` | everything that differs between systems (see below) |
| `error.rs` | `CoreError` and `ErrorKind` |

It may:

- read repositories in-process with `gix`;
- run `git` as a child, always with an argument vector and never through a shell. These are the
  places that start one:
  - `GitRunner::run` (`write/runner.rs`): every Git command of a write, a clone, and the `git init`
    of `On GitHub`'s create from a folder. An explicit working directory, a fixed environment so no
    prompt or editor opens, cancellable, logged. A caller can mark a command `unlogged`: the
    `git --exec-path` and the tool check before a merge tool run (`write/merge_tool_ops.rs`), the
    background fetch's `git remote` and `git fetch` (`write/background_fetch.rs`, which then
    records the fetch itself as an automatic entry with `log_automatic`), and a step command the
    log shows in other words (`steps/engine.rs`, which then logs it as shown);
  - `ssh_command`, inside `GitRunner::run`, before a command that contacts a remote: one
    `git config --get core.sshCommand`, not logged. Git's answer decides whether the app sets
    `GIT_SSH_COMMAND`;
  - `GitRunner::probe` (`write/runner.rs`), not logged: the configuration reads of the sign-in plan
    (`write/net.rs`: `git config --show-scope --get-regexp` and `git rev-parse --git-path hooks`)
    and the check whether a new clone has a commit (`git rev-parse --verify --quiet HEAD`);
  - `platform::locate_git`, not logged: `--version` of each candidate Git at launch;
  - `Repo::init`, not logged: `git init` for `repo_init_dialog`, before the repository has a tab or
    a queue;
  - `read/status.rs`, not logged: `git status` for a repository with a filter driver;
- talk to GitHub's two fixed hosts, only in `github/`.

It may not:

- depend on Tauri, or know about tabs, settings or the interface;
- change a repository's references, index or configuration in-process. Such a change runs real `git`
  through the repository's write queue (`RepoWriter`, `write/queue.rs`: one at a time, in the order
  they arrived). The exceptions are the writes that make a repository, which has no queue yet:
  `clone` (`write/remote_ops.rs`), `git init` (`Repo::init`) and `On GitHub`'s `git init`
  (`commands/github_repos.rs`, through `GitRunner::run`).
- start a program a repository's configuration names while reading (no filters, no text conversion
  in reads; see [reads.md](reads.md)).

The core writes these files in a repository itself:

- an edited conflict file saved to the working tree, through a temporary file renamed over it
  (`write/conflict_ops.rs`);
- the interactive rebase's files in the git directory (`write/rebase_interactive.rs`): its folder
  `perseus-rebase` with the todo list and messages, moved to `rebase-merge/perseus` while the
  rebase is stopped and removed otherwise (a rebase memegit 0.2.2 stopped is read from
  `rebase-merge/memegit` while `rebase-merge/perseus` is absent, when it is a folder and not a link:
  `kept_dir`), the message and stop record files there, and Git's own
  `rebase-merge/git-rebase-todo` rewritten and put back as it was;
- when a step is recorded (`steps/files.rs`, `steps/record.rs`): index copies in
  `<git dir>/perseus/undo`, one folder per running app, and the content of the files the step may
  change, saved as unreachable blobs in the object store;
- when a step is undone (`steps/files.rs`; see [undo.md](undo.md)): working-tree files written back
  from those blobs (folders made and removed, files and links removed and written, the executable
  bit set) and an index copy put in place through `index.lock`;
- after a merge tool run (`write/merge_tool_ops.rs`): the copies `git mergetool` made beside the
  file removed, and its backup put back, or the kept text written back, when the file is missing or
  cut short;
- after a failed clone (`write/remote_ops.rs`): what the clone made in the destination removed;
- after a status read: the interactive rebase's leftover folder removed (`forget_leftover`; see
  [reads.md](reads.md)).

All but the last two happen inside a write turn. Outside repositories the core writes the app's
own files: the app's SSH key pair (`github/key.rs`), the prompt socket (`prompt/`), and the
private folders and files of `platform/`.

`platform/` is the one place in the core and the app that knows the operating system. The rest of
both calls only its public API (`mod.rs`); outside it, code that ships uses no `std::os::unix`, no
`libc` and no fixed system path, except the shell text Git runs (`2>/dev/null` in the rebase
editors, `>/dev/null` in the merge-tool check). Tests still do (stream S5). The prompt helper
keeps its own Unix socket code in `crates/askpass/src/transport.rs`.

| File | What it holds |
| --- | --- |
| `mod.rs` | the portable part and the public API: finding Git, the login shell's environment, ending children and shells, the terminal's reader and writer, the prompt transport, private files and folders, path helpers (`canonical`, `same_path`, `name_allowed`, `stat_fields`). It picks the system's module once, as `os`, and every function calls `os::…` |
| `unix.rs` | shared by macOS and Linux: modes, process groups and sessions, `waitid`, the terminal's descriptors, the prompt socket, `getentropy` |
| `macos.rs` | macOS only, plus the items of `unix.rs` it re-exports: Git's install locations, the default shell (`/bin/zsh`), the process start time, the process list, `O_NOFOLLOW_ANY`, `fcopyfile` |
| `linux.rs`, `windows/` | stubs whose first line stops the build on that system, followed by the list of items it must supply |
| `github/` | what the GitHub sign-in needs of the system: `mod.rs` the portable part (the page check, running `ssh-keygen`, the tests' twins), `unix.rs` owner-only modes and the date, `macos.rs` the Keychain (`SystemStore`), `/usr/bin/open`, `/usr/bin/pbcopy`; `linux.rs` and `windows.rs` stubs |

A function a system lacks is a compile error on that system alone. The core knows its own
system through `platform::OS_NAME` and the `os` module. The interface knows its system from
its build: the Vite constant `__MG_OS__`, set from `TAURI_ENV_PLATFORM` or else from the
machine that builds it.

### `crates/askpass/`: the prompt helper

`perseus-askpass` is run by Git and SSH (as `GIT_ASKPASS` and `SSH_ASKPASS`) when they need a
username, password or passphrase. It asks the running app over a private socket and prints the
answer. It uses only the standard library and repeats the frame protocol of
`perseus_core::prompt` (a 4-byte big-endian length, at most 64 KiB) instead of linking the core. On
any failure it prints nothing and exits 1. It never prints its token. Its connection to the app
(the Unix socket, its time limits) is in `src/transport.rs`, apart from the protocol in
`src/main.rs`. It ships as a bundled
binary (`bundle.externalBin` in `tauri.conf.json`). The rules around it are in
[security.md](security.md).

### `crates/fixtures/`: the benchmark repositories

`perseus-fixtures` writes the repositories every speed gate measures against: `history` (100,000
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

- `RepoId` is a number. An open repository is named by it; a path from the interface names a file
  in its working tree, a folder to open or make a repository in, or another of its worktrees (the
  list is under `src/` above).
- Commit ids are full 40-character hexadecimal strings. The reads and writes that take one refuse
  any other text (`parse_oid` in `read/commits.rs`). The graph store's lookups (`graph_index_of`)
  answer "not found" instead.
- Repository text (names, messages, paths, author names) is a `String`, decoded lossily from Git's
  bytes. The interface shows it through `visibleText` or `oneLine` (see
  [interface.md](interface.md)).
- 64-bit numbers that cannot reach 2^53 are typed as TypeScript `number` with a `#[specta(type =
  …)]` override, because the bindings refuse 64-bit integers and `usize` otherwise.
  `CoreError.log_entry` and `GraphRow.time` are two; the value is still sent whole.
- A type whose serialized form differs from its input form appears twice in the bindings, the
  output one with a `_Serialize` suffix (`RepoInfo_Serialize`, `Refs_Serialize`).

`CoreError` (`crates/core/src/error.rs`) has a `kind` (`ErrorKind`), a `message` (a sentence the
interface shows as it is), an optional `detail`, and an optional `log_entry`: the operation log
entry of the Git command that failed. `toCoreError` (`src/ipc/errors.ts`) turns any rejection into
a `CoreError`; anything that is not one becomes `Internal`. Every call follows one pattern:
`commands.x().then(use, (e) => report(toCoreError(e)))`.

## Threads

### Off the main thread

Tauri runs `async` commands on its async runtime. Every read, and every command that works on the
session or the settings file, moves its work to a blocking thread:

- `off_thread(message, f)` (`commands/mod.rs`) runs `f` with `tauri::async_runtime::spawn_blocking`.
  A panic becomes an `Internal` error with `message` and the panic as detail.
- `off_main(app, f)` (`commands/repo.rs`) does the same with the `AppState`. Its comment says why:
  "never on the main (interface) thread: session commands read repositories and save the settings".
- `blocking(repo, read)` (`commands/read.rs`) runs a read with its own `Repo` clone. "Each read runs
  on a blocking thread with its own Repo handle, so the session lock is held only to look the
  repository up."

Three exceptions answer on the async runtime without a blocking thread: `graph_len` reads only a
store's length, `repo_gone` reads only the gone set, and every write command. A write takes the
repository's `RepoWriter` (`AppState::writer`, which locks `session`, `writers` and `gone` briefly),
then awaits its turn in the queue and its `git` child there (`commands/index.rs`). No command
touches a repository on the main thread.

### Threads of their own

Every thread the app's code names (`perseus-…`), plus two unnamed ones worth knowing. Short helper
threads without a name (such as the login shell lookup's output reader) are left out.

| Thread | Started by | Does |
| --- | --- | --- |
| the git lookup (unnamed) | `run` in `lib.rs` | finds Git and runs `git --version` while the window is made |
| `perseus-shell-env` | `EnvSource::start` | reads the login shell's environment once, for `git` children |
| `perseus-shell-end` | `end_shell` (`platform/mod.rs`), when a login shell lookup or a terminal's shell is ended | ends the shell's process group or session after its grace period, so the caller does not wait |
| `perseus-watch` | each `Watcher` | coalesces file events ([watcher.md](watcher.md)) |
| `perseus-graph` | each `GraphStore` | walks history and lays it out ([graph.md](graph.md)) |
| `perseus-graph-report` | a graph whose report was held back | delivers the held-back progress report |
| `perseus-progress` | the pacing of Git's progress lines (`write/progress.rs`) | delivers an update held back by the pacing |
| `perseus-prompt-accept`, `perseus-prompt-conn`, `perseus-prompt-events` | `PromptService::start` | accept and serve the askpass helper's connections, and send prompt events |
| `perseus-github-connect`, `perseus-github-repos` | the GitHub account (`github/account.rs`) | run a sign-in, and list the account's repositories |
| `perseus-term-read`, `perseus-term-deliver`, `perseus-term-exit` | each terminal session (`terminal.rs`) | read the pseudo-terminal, hand the output to the session's callbacks, watch for the shell's exit |
| `perseus-term-pump` | `term_open` (`commands/terminal.rs`) | joins the queued output into messages and sends them on the channel within `OUTPUT_WINDOW` |
| the measurement timeout (unnamed) | `measure::start_timeout`, measurement mode only | ends the run at `TIMEOUT` = 30 s |

The auto fetch timer is not a thread: it is one async task spawned by `setup` on the async runtime
(`auto_fetch.rs`).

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
2. It parses the measurement arguments (`measure::parse_args`). A bad argument exits with code 2
   before any window exists.
3. Tauri builds the app with the dialog plugin and the invoke handler from `specta_builder`.
4. `setup` mounts the events (`mount_events`), then waits for the git lookup (`git_found`). A lookup
   that panicked counts as Git not found.
5. It makes `AppState`: `AppState::new(app_config_dir, git)` reads the settings file; measurement
   mode uses `AppState::without_settings`, which reads and writes none. In measurement mode,
   `--commits` sets the graph's commit limit for this run only (`set_graph_commit_limit`).
6. It applies the saved theme to the window (`app.set_theme`) before the webview paints, so a dark
   setting never flashes light.
7. It starts the credential prompt service in a private folder of the temporary directory and hands
   its hub to the state (`use_prompts`).
8. It starts the writes (`start_writes`) with `EnvSource::start()`. The login shell is read in the
   background; the first `git` child waits for it, nothing else does.
9. It installs the watcher factory (`set_watcher`), the graph progress listener
   (`on_graph_progress`) and the steps listener (`on_steps_changed`).
10. It makes the auto fetch timer, hooks it to session changes (`on_session_changed`) and spawns it.
    The timer does nothing until the window is first shown, and pauses while it is hidden. In
    measurement mode its interval is 0: it is off.
11. It puts the state in Tauri's managed state (`app.manage(state)`) before any repository opens.
12. It hands the prompt hub the sign-in's token source (`use_sign_in`). The token is read from the
    sign-in only when Git asks.
13. In measurement mode with `--repo`, it opens that repository (`state.open`) and starts the
    measurement timeout.
14. It manages `StatusRuns` and `MeasureState`.

Outside measurement mode, nothing in `setup` opens a repository, reads the Keychain, or contacts a
host. With `--measure … --repo <path>`, `setup` opens that one repository itself. The saved tabs are
opened by the interface's first `session_restore` call, on a blocking thread. The GitHub sign-in is
made the first time the interface asks about it.

In the webview, `src/main.tsx` reads the settings once for the theme and the merge fast-forward
and pull settings (`startTheme`, `startFastForward`), loads the previews, starts the auto fetch
listener and the merge-not-recorded listener, and renders `Root`. `App` asks `startup_check`
first: with no usable Git it shows one of "GitPerseus cannot find Git", "GitPerseus needs Git 2.35 or
newer" or "GitPerseus could not start", with a Retry button. Then it calls `session_restore`.
`Root` marks the first frame (`markFirstFrame`), which lets the background fetch start, and
preloads the dialogs only after the first frame and the first graph rows (or after
`PREFETCH_WAIT_MS` = 3,000 ms).

On exit (`RunEvent::Exit`) the app cancels running operations (`cancel_all_ops`), ends the
terminals, ends a GitHub connection in progress, saves the settings (`save_at_exit`), and stops the
prompt service.

## Rules a change must keep

- The core has no Tauri dependency. Anything about tabs, settings or windows stays in the command
  layer.
- Every write a command asks for runs inside the repository's write queue, its Git commands
  through `GitRunner::run`. The core's own file writes in a repository (named above) happen inside
  a write turn, except a failed clone's clean-up and the status read's `forget_leftover`. The
  writes that make a repository run before it has a queue: `clone` (through `GitRunner`, with no
  queue), `git init` (`Repo::init`) and `On GitHub`'s `git init` (through `GitRunner`).
- No command touches a repository on the main thread. Reads and session or settings work run on a
  blocking thread; writes run as async tasks.
- A new command or event is listed in `specta_builder`; the bindings are regenerated with
  `npm run bindings` and committed. The `bindings_are_current` test fails otherwise.
- The interface gets no new Tauri capability. It reaches the system only through commands.
- Outside measurement mode, nothing at launch opens a repository before the window shows, reads
  the Keychain, or contacts a host.

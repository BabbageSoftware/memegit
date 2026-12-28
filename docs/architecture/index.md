# Architecture

GitPerseus is a Git client for macOS. It is a Tauri 2 app: a Rust core that knows Git, a thin Rust
layer that serves commands to the window, and a React interface in the window's webview. This page
is the whole app on one page. Each section links to the page that goes deeper.

## Processes

**The app.** One macOS process, `perseus`. Its main thread runs the window and the webview. Tauri's
async runtime takes the commands the interface sends. Reads and the commands that work on the
session or the settings file move to a blocking thread; writes run as async tasks that wait for
their turn in the repository's write queue. No command touches a repository on the main thread.
Long-lived threads of its own watch each open repository's folders, walk each tab's history, serve
the credential prompt socket, and run the embedded terminals. Reads of a repository run in-process
with `gix`.

**The webview.** The interface's JavaScript runs in the system's web view inside the app's window.
It has no file, shell, network or dialog access of its own (`src-tauri/capabilities/default.json`);
it reaches everything through the app's commands and hears back through events.

**Git.** Every change to a repository's references, index, configuration or working tree that a
command asks for is a real `git` child process, started by the core with an explicit argument
vector, no shell, and an environment where no prompt or editor can open. The exceptions are the
core's own file writes, named under the last rule below. Git also reads the status of a repository
that configures a filter driver.

**The prompt helper.** When Git or SSH needs a username, password or passphrase, they run
`perseus-askpass`, shipped inside the app. It asks the running app over a private socket and prints
the answer the person typed.

**The terminal's shell.** Each embedded terminal runs the person's login shell in a
pseudo-terminal.

## Crates

**`src-tauri` (`perseus`).** The app crate: the commands (`src-tauri/src/commands/`), the shared
state of sessions, tabs and graphs (`state.rs`), the settings file (`settings.rs`), the events
(`events.rs`), the background fetch timer (`auto_fetch.rs`) and the startup (`lib.rs`). It holds no
Git logic.

**`crates/core` (`perseus-core`).** All Git logic, with no Tauri dependency: opening repositories,
every read, the commit graph, the file watcher, every write through the write queue, the steps and
their undo, the operation log, the prompt hub, the GitHub sign-in, and the terminal.

**`crates/askpass` (`perseus-askpass`).** The prompt helper. "Started by Git and SSH many times:
standard library only" (`crates/askpass/Cargo.toml`); it links nothing of the core.

**`crates/fixtures` (`perseus-fixtures`).** A build tool that writes the benchmark repositories
every speed gate measures against. Never shipped.

## Folders

| Folder | What |
| --- | --- |
| `src/` | the interface: `main.tsx`, `App.tsx`, `features/` (one folder per subject), `ipc/` |
| `src/ipc/bindings.ts` | generated: every command and event the interface can reach |
| `src/styles/theme.css` | the one stylesheet and its theme variables |
| `src-tauri/src/` | the app crate |
| `src-tauri/capabilities/` | what the window may do |
| `crates/core/src/` | the Git core: `read/`, `graph/`, `write/`, `steps/`, `github/`, `prompt/`, `platform/`, `watch.rs`, `oplog.rs`, `terminal.rs` |
| `crates/core/benches/` | the speed gates of the core |
| `crates/core/tests/` | the core's integration tests |
| `crates/askpass/` | the prompt helper |
| `crates/fixtures/` | the benchmark repository writer |
| `scripts/` | the full check, the bundle check, the app's speed and memory measurements |
| `public/` | static files served as they are, such as `theme-boot.js` |
| `docs/` | this documentation |

## Pages

How the app is built:

- [layers.md](layers.md): the layers, what each may do, what crosses between them, threads, and how
  the app starts.
- [state-and-events.md](state-and-events.md): the state the command layer holds, the settings file,
  every event and who listens, the interface's stores, and a change on disk followed to the screen.
- [watcher.md](watcher.md): the file watcher that turns file events into a few refresh signals.
- [graph.md](graph.md): the commit graph from Git to pixels, and the numbers it is held to.
- [reads.md](reads.md): every other read of a repository, with its caps and caches.
- [interface.md](interface.md): how `src/` is organised, the layout, dialogs, menus, the palette,
  the write gate, safe text, themes and tests.
- [writes.md](writes.md): how a change to a repository runs as a real Git command.
- [undo.md](undo.md): the timeline of steps and how a step is undone.
- [github.md](github.md): the GitHub sign-in and the requests made to GitHub.
- [security.md](security.md): what the app protects and how.
- [auto-resolve.md](auto-resolve.md): resolving conflicted files automatically.

Elsewhere:

- [../develop/index.md](../develop/index.md): how to build, test and measure the app.
- [../reference/commands.md](../reference/commands.md): every command the interface can call.
- [../reference/events.md](../reference/events.md): every event and its payload.
- [../reference/settings.md](../reference/settings.md): every field of the settings file.
- [../reference/git-config.md](../reference/git-config.md): the Git settings GitPerseus reads and
  writes.

## The rules that shape everything

**Nothing at launch that can wait.** Outside measurement mode, `setup` opens no repository, reads no
Keychain, and contacts no host. In measurement mode with `--repo`, `setup` opens that one repository
itself. Git is looked up while the window is made. The GitHub sign-in is made the first time the
interface asks about it, "so the Keychain is not read before the first window". The background fetch
waits for the first frame. Rarely used dialogs made with `lazyDialog` load their code in the
background after the first frame and the first graph rows, or when first opened; the settings dialog
loads its code when first opened. The diff editor and the terminal load their
code only when first shown. See [layers.md](layers.md).

**Nothing per frame that a change could compute once.** The graph draws one canvas the size of the
viewport, from a small window of row pages. Text widths, dates, counts and remote marks are worked
out once and kept. The core holds at most the newest commits up to the limit, and builds rows
only for the range asked for. See [graph.md](graph.md).

**Nothing per keystroke or per event that a pause could coalesce.** The commit search waits for a
pause in typing, and only the newest answer counts. The watcher turns a storm of file events into at
most a few callbacks. Status reads of one repository never overlap, in the interface or in the
core. A burst of reference changes starts at most two graphs. See [watcher.md](watcher.md) and
[state-and-events.md](state-and-events.md).

**Git writes, through the queue, through the gate.** Reads are in-process and change no index,
reference or object. The one file a read removes is the app's own leftover interactive-rebase folder
in the git directory (`forget_leftover`, after a status read). A change a command asks for runs as
real `git` through the core's `GitRunner`, inside that repository's write queue, one at a time; a
clone and `git init` run before the repository has a queue. Inside its write turn the core also
writes some files itself: an edited conflict file saved to the working tree; a conflicted file
resolved automatically, with its earlier content and the run's record in
`<git dir>/perseus/auto-resolve`; the interactive
rebase's own files in the git directory; when a step is recorded, index copies in
`<git dir>/perseus/undo` and the content of the files it may change, saved as unreachable blobs;
when a step is undone, those bytes written back to the working tree (folders, files, links, the
executable bit) and an index copy put in place through `index.lock`; and the clean-up after a merge
tool run. A failed clone removes what it made. In the interface, every write to an open repository
passes that repository's write gate, so two never run at once from the interface. The two writes
that come before a tab exists, a clone and `On GitHub`'s create from a folder, have no gate. Every
write, those two included, carries an operation id and can be cancelled. After a write the interface
reads the real state; the one prediction is the status store's early move of a whole-file stage or
unstage. See [layers.md](layers.md), [writes.md](writes.md) and [interface.md](interface.md).

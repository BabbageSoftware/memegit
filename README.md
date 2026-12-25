# memegit

memegit is a desktop Git client for working with local repositories: history graph,
changes and staging, commits, branches, stashes, conflicts (with automatic resolution of the
files it can resolve safely), remotes and a terminal per tab.
It runs on your machine only, with a Rust core and a React interface in a Tauri 2 window.

## Platform support

macOS 13.3 or later only. Linux and Windows builds do not compile today: the platform
module stops the build with a message naming what is missing.

## Prerequisites

- The Rust toolchain named in `rust-toolchain.toml` (rustup installs it on first use).
- Node.js with npm.
- Git 2.35 or later on the machine (memegit runs it for every write). Automatic conflict
  resolution needs Git 2.43 or later; with an older Git it leaves every file for you.

## Getting started

```sh
npm ci
npm run tauri dev       # run in development
```

## Building the app

```sh
npm run tauri build
```

The app lands at `target/release/bundle/macos/memegit.app`. It is not signed or
notarised. The credential helper `memegit-askpass` is bundled beside the executable in
`memegit.app/Contents/MacOS/`; when it is missing, memegit says so at startup and Git
cannot ask for passwords.

## Checks

```sh
npm run check           # type check, interface tests, interface build, cargo fmt,
                        # clippy, Rust tests, and the interface bundle size gate
npm run bindings        # regenerate src/ipc/bindings.ts after changing a command
```

`npm run check` fails when `src/ipc/bindings.ts` is out of date with the Rust commands.

## Fixtures and performance gates

```sh
npm run fixtures                          # builds target/fixtures/history and tree
cargo bench -p memegit-core -- --gate     # gates: status, graph, diff, forecast, undo, auto_resolve
```

The bench gates fail when a measure is over its limit. All but `auto_resolve` read the fixtures.

The measure scripts start the release app and need an unlocked screen (windows appear
briefly). Build the app first with `npm run tauri build`.

- `scripts/measure-launch.sh`: launch time.
- `scripts/measure-memory.sh`: idle memory.
- `scripts/measure-scroll.sh`: graph first rows and scrolling. The app's graph holds
  only the newest 1,000 commits by default (Settings → Commits loaded per repository).
  This script starts it with `--commits 100000`, so it walks the whole 100,000-commit
  fixture. The limit applies to that run only and is never saved.
- `scripts/measure-stage.sh`: time for a staged file to show as staged.

## Documentation

[docs/README.md](docs/README.md) is the index of the documentation: the user guide, the
architecture, the reference lists and the developer pages.

## Manual smoke checks

The smoke checklists are in `docs/smoke/` (one per milestone).

## The history graph

Three chips above the graph choose which commits it shows. **All** shows the history of `HEAD`
and of every branch, remote branch and tag. **Current branch** shows the commits reachable from `HEAD` and from
the checked-out branch's upstream, when it has one. **Mine** shows the commits whose author
e-mail equals Git's `user.email` for the repository, case ignored; it is unavailable while
`user.email` is not set. Every scope is bounded by the commit limit (Settings → Commits
loaded per repository): Mine shows your commits among the newest N commits walked, not your
newest N. The scope belongs to each tab, starts at All, and is not remembered across
launches.

The **working row**, pinned above the graph, stands for the working tree: it says what is
in conflict, staged, changed and untracked, and choosing it shows the working changes.
While a merge, rebase, cherry-pick, revert or reset is about to be chosen (its menu item
has the focus), a **ghost** shows what it would do, as the core reads it from the
repository: a sentence in the working row and dashed marks on the commits in view. Where
the core cannot be sure it says there is no preview. A branch, remote branch or tag can be
dragged from the branch list, and a commit, a branch pill or a tag pill from the graph, onto
the working row: held there it shows the ghost of the first thing that could be done, and
dropped there it opens a menu of what can be done with it and the current branch. A drop
only opens that menu; nothing runs until an item is chosen.

## Keyboard

Cmd+K opens the command palette: every action, branch, tag, stash, changed file, repository and loaded commit; Cmd+K again (or Esc) closes it. Action rows show the Git command they run. The status bar at the bottom shows the current branch and the last Git command with its time; click it to see that command in the operation log.

Cmd+Z undoes the newest step in the active repository, outside text fields: a dialog shows what it puts back and the Git commands it runs; Enter does it. Discard, reset, commit, staging, branch changes, merge, rebase, pull, cherry-pick, revert, the stash actions and conflict resolutions can be undone; push cannot. The operation log shows the active repository's steps; the status bar shows the newest one.

## Security note

The interface has a terminal, so any script that runs in the web view can do what a
shell of the user can do. The defence is the content security policy in
`src-tauri/tauri.conf.json` (only the app's own scripts run) and the rule that the
interface shows repository content as text only, never as HTML.

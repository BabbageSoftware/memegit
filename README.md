# memegit

memegit is a desktop Git client for working with local repositories: history graph,
changes and staging, commits, branches, stashes, conflicts, remotes and a terminal per tab.
It runs on your machine only, with a Rust core and a React interface in a Tauri 2 window.

## Platform support

macOS 13.3 or later only. Linux and Windows builds do not compile today: the platform
module stops the build with a message naming what is missing.

## Prerequisites

- The Rust toolchain named in `rust-toolchain.toml` (rustup installs it on first use).
- Node.js with npm.
- Git 2.35 or later on the machine (memegit runs it for every write).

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
cargo bench -p memegit-core -- --gate     # status, graph and diff gates
```

The bench gates read the fixtures and fail when a measure is over its limit.

The measure scripts start the release app and need an unlocked screen (windows appear
briefly). Build the app first with `npm run tauri build`.

- `scripts/measure-launch.sh`: launch time.
- `scripts/measure-memory.sh`: idle memory.
- `scripts/measure-scroll.sh`: graph first rows and scrolling. The app's graph holds
  only the newest 1,000 commits by default (Settings → Commits loaded per repository).
  This script starts it with `--commits 100000`, so it walks the whole 100,000-commit
  fixture. The limit applies to that run only and is never saved.
- `scripts/measure-stage.sh`: time for a staged file to show as staged.

## Manual smoke checks

The smoke checklists are in `docs/smoke/` (one per milestone).

## Keyboard

Cmd+K opens the command palette: every action, branch, tag, stash, changed file, repository and loaded commit; Cmd+K again (or Esc) closes it. Action rows show the Git command they run. The status bar at the bottom shows the current branch and the last Git command with its time; click it to see that command in the operation log.

Cmd+Z undoes the newest step in the active repository, outside text fields: a dialog shows what it puts back and the Git commands it runs; Enter does it. Discard, reset, commit, staging, branch changes, merge, rebase, pull, cherry-pick, revert, the stash actions and conflict resolutions can be undone; push cannot. The operation log shows the active repository's steps; the status bar shows the newest one.

## Security note

The interface has a terminal, so any script that runs in the web view can do what a
shell of the user can do. The defence is the content security policy in
`src-tauri/tauri.conf.json` (only the app's own scripts run) and the rule that the
interface shows repository content as text only, never as HTML.

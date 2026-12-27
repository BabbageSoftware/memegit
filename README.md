<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" alt="memegit icon">
</p>

<h1 align="center">memegit</h1>

<p align="center">A quick desktop Git client for macOS, with a Rust core, that runs your own Git.</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-macOS%2013.3%2B-lightgrey" alt="Platform: macOS 13.3 or later">
  <img src="https://img.shields.io/badge/built%20with-Tauri%202-24c8db" alt="Built with Tauri 2">
  <img src="https://img.shields.io/badge/core-Rust-b7410e" alt="Core: Rust">
</p>

<!-- Screenshot: add docs/assets/screenshot.png and show it here. -->

memegit is a Git client for macOS, for developers who want to see and change their repositories
in a window without giving up the Git they already use. Each repository opens in its own tab with
its history as a graph, its working changes and a terminal. It is held to speed limits that the
repository defines and its gates check: a launch, a scroll through 100,000 commits and a staged
file each have a number they must stay under. Most changes can be undone with ⌘Z: the newest 30
steps of each open tab, back to the last step that left your machine (a push, a pushed tag, a
branch deleted on a remote). When a merge, rebase, cherry-pick or revert stops with conflicts,
the files that can be merged safely by function, class and key are merged again and written to
the working tree; none counts as resolved until you accept it, and you can put the conflict back.
It runs on your machine and runs your own `git`. The Git commands it runs go to your remotes,
among them a background fetch of the active repository every 60 seconds unless you turn it off;
apart from those, it connects only to GitHub, for the GitHub features.

## Features

**History** ([commit graph](docs/user/commit-graph.md), [diffs](docs/user/viewing-changes.md),
[command palette](docs/user/command-palette.md))

- Read the history as a graph, and show all commits, the current branch's or only yours.
- Search the loaded commits' messages, authors and ids.
- Load the newest 1,000 commits by default, or up to 100,000 (a setting).
- Read the diff of an uncommitted file or of any file in a commit.
- See what a merge, rebase, cherry-pick, revert or reset would do before you choose it.
- Find any action, branch, tag, changed file, repository or loaded commit with ⌘K.

**Changes and commits** ([working changes](docs/user/working-changes.md),
[committing](docs/user/committing.md), [stashes](docs/user/stashes.md))

- Stage and unstage whole files or single lines, and discard a file's changes.
- Commit and amend with your Git hooks and commit signing (a passphrase needs a graphical pinentry).
- Stash everything, untracked files included, then apply, pop or drop a stash.

**Branches** ([branches](docs/user/branches.md), [merging](docs/user/merging.md),
[rebase](docs/user/rebase.md), [history actions](docs/user/history-actions.md),
[tags](docs/user/tags.md), [git flow](docs/user/git-flow.md), [worktrees](docs/user/worktrees.md))

- Create, switch, rename and delete branches, and set their upstreams.
- Merge or rebase from a menu, or drag a branch onto the working row and choose from a menu.
- Rebase interactively: reorder, reword, squash, fix up or drop up to 200 commits with no merge
  among them.
- Cherry-pick, revert, reset to or check out a commit, or cherry-pick a run of commits.
- Check out and push tags.
- Set up git flow, then start and finish feature, release and hotfix branches.
- Add worktrees, open each in its own tab, and remove them.

**Conflicts** ([conflicts](docs/user/conflicts.md),
[automatic resolution](docs/user/auto-resolve.md))

- Resolve a conflicted file block by block, take a whole side, or open your own merge tool.
- Continue or abort a stopped merge, rebase, cherry-pick or revert, or skip a commit.
- Have TypeScript, JavaScript, Python, Go, Rust, Java, JSON and TOML files merged again by
  function, class and key, and written when every check passes; then accept each file or put the
  conflict back (Git 2.43 or later).

**Remotes and GitHub** ([remotes](docs/user/remotes.md), [sync](docs/user/sync.md),
[GitHub](docs/user/github.md), [pull requests](docs/user/pull-requests.md))

- Clone a repository; add, rename and remove remotes, change a remote's address, and delete a
  branch on a remote.
- Fetch, pull and push, each with a cancel, and force push with a lease once you confirm.
- Fetch the active repository in the background, every 60 seconds by default.
- Connect your GitHub account with a device code; the sign-in is kept in the macOS Keychain.
- Publish, create or fork a repository on GitHub, and have memegit make an SSH key and add it to
  your account.
- Create, check out and merge pull requests, and open a repository, branch, commit or pull
  request on GitHub. GitHub is the only hosting service built in.

**A safety net** ([undo](docs/user/undo.md), [notifications](docs/user/notifications.md),
[terminal](docs/user/terminal.md))

- Undo the newest step with ⌘Z; a dialog shows what it puts back and the Git commands it runs.
- Read the Git commands memegit ran, with their output, in the operation log.
- Use a terminal in each tab: your login shell, in the repository's folder.

## Performance

Being quick is the app's promise, and the repository holds it to numbers. The bench programs in
`crates/core/benches/` time the core, and the scripts in `scripts/` start the release app and time
what a person would see. A gate fails when its number reaches its limit, or for the scroll when
fewer than 95% of the frame slots are on time. `npm run check` runs the bundle gate; the benches
and the scripts are run by hand (there is no CI). The fixtures they read are generated
repositories: a history of 100,000 commits and a tree of 50,000 files.

| What is measured | Limit | One run |
| --- | --- | --- |
| Launch to the first frame shown, median of 5 runs | under 1,000 ms | 327 ms |
| Idle memory after 30 s, the app and its web view processes | under 250 MB | 198 MB (4 processes) |
| Scrolling the whole 100,000-commit graph, in 60 fps frame slots | 95% on time, no blank row | 1,200 slots, 0 missed, 0 blank rows |
| A file staged in the 50,000-file tree, until it shows as staged | under 100 ms | 64 ms |
| The first 2,000 graph rows of 100,000 commits, median of 5 | under 150 ms | 55 ms |
| Status of the 50,000-file tree with 200 files changed, median of 15 | under 150 ms | 111 ms (`git status`: 239 ms) |
| The interface code loaded at launch | under 1,500,000 bytes | 569,611 bytes |

The last column is one run on one machine (an Apple silicon Mac, release build,
25 December 2026). Your numbers will differ; the limits are what the repository holds itself to.
Other gates cover a 2,000-line diff, the merge preview, the cost of undo and automatic
resolution: see [Benchmarks and launch gates](docs/develop/benchmarks-and-gates.md).

How it stays quick: nothing runs at launch that can wait; reads of a repository run in-process
with gitoxide; the graph draws only the rows in view and works out text, dates and counts once;
bursts of file events and typing are coalesced before anything is read
([the whole app on one page](docs/architecture/index.md)).

## Status

memegit is at version 0.2.1. Releases are on [GitHub](https://github.com/BabbageSoftware/memegit/releases); you can also build it from source.
The Windows installer is not signed. The Mac app is signed ad hoc (no Apple certificate) and is not
notarised.

| Platform | Support |
| --- | --- |
| macOS 13.3 or later | Supported. |
| Linux | Does not build. The core's platform module stops the build: "memegit: Linux is not ported yet". |
| Windows 10 or 11 (x64) | Supported: an installer is on each release. [Building on Windows](docs/develop/windows.md) says what a Windows build needs. |

## Install

memegit updates itself once installed.

**Windows 10 or 11 (x64).** Each way installs memegit for you alone and asks for no
administrator rights.

- With winget, once the package is accepted into winget's community repository:

  ```powershell
  winget install BabbageSoftware.memegit
  ```

- With [Scoop](https://scoop.sh) (from the release after v0.2.1):

  ```powershell
  scoop install https://github.com/BabbageSoftware/memegit/releases/latest/download/memegit.json
  ```

  Scoop runs memegit's own installer, which puts it in `%LOCALAPPDATA%\memegit`, not in Scoop's
  folder.
- Or download `memegit_<version>_x64-setup.exe` from the
  [latest release](https://github.com/BabbageSoftware/memegit/releases/latest) and run it.
  SmartScreen warns about an unknown publisher the first time: choose **More info**, then
  **Run anyway**.

**macOS 13.3 or later on Apple silicon.**

- In Terminal (from the release after v0.2.1):

  ```sh
  curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/memegit/main/install.sh | sh
  ```

  It downloads the latest release's app, checks it against the release's `SHA256SUMS` and
  checks that the app's (ad hoc) code seal is intact, then moves it into Applications
  (`~/Applications` when `/Applications` is not writable); it never asks for your password.
  This catches a damaged or altered download, not a compromised release: `gh attestation
  verify` (below) is what ties a file to this repository's build. You can read the script first
  at [that address](https://raw.githubusercontent.com/BabbageSoftware/memegit/main/install.sh).
- Or download `memegit_<version>_aarch64.dmg` from the
  [latest release](https://github.com/BabbageSoftware/memegit/releases/latest), open it and drag
  memegit into Applications. At the first open, macOS says it cannot verify the app and does not
  open it. Open **System Settings → Privacy & Security**, choose **Open Anyway** beside the
  message about memegit, and confirm. This is needed once.

A Mac with an Intel processor has no download: build it from source.

### Verify a download

From the release after v0.2.1, each release carries `SHA256SUMS`. With it in the same folder as the downloaded file:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
```

This ties the file to that release's `SHA256SUMS`, which comes from the same release. In
PowerShell, `(Get-FileHash <file>).Hash -eq '<sum from the file's line>'` prints `True` when they
match (`Get-FileHash` prints upper case, `SHA256SUMS` lower case; `-eq` ignores the case). Each
installer and package also has a build provenance attestation: with the
[GitHub CLI](https://cli.github.com),

```sh
gh attestation verify <file> -R BabbageSoftware/memegit
```

shows that the file was built from this repository by its release workflow.

## Getting started

### Requirements

- macOS 13.3 or later.
- The Xcode Command Line Tools (`xcode-select --install`): the build compiles C code and links
  with Apple's tools.
- Rust 1.100.1, pinned in `rust-toolchain.toml`; [rustup](https://rustup.rs) installs it on first
  use.
- Node.js `^22.22.2`, `^24.15.0` or 26 or later (the range `jsdom` asks for), with npm.
- Git 2.35 or later; automatic conflict resolution needs Git 2.43 or later.

### Build and run

```sh
git clone https://github.com/BabbageSoftware/memegit.git
cd memegit
npm ci
npm run tauri dev       # run in development
npm run tauri build     # build the app
```

The built app is `target/release/bundle/macos/memegit.app`, and the disk image is in
`target/release/bundle/dmg/`. Making the disk image drives Finder to lay out its window, so macOS
asks once for permission to control Finder; `CI=true npm run tauri build` skips that step. The
credential helper `memegit-askpass` is bundled beside the executable; without it, Git cannot ask
you for passwords.
What to do once the window opens is in [Getting started](docs/user/getting-started.md).

## Documentation

[docs/](docs/README.md) has four parts: the [user guide](docs/user/index.md), the
[architecture](docs/architecture/index.md), the [reference](docs/reference/index.md) lists built
from the code, and the [developer pages](docs/develop/index.md). Pages to start with:

- [Getting started](docs/user/getting-started.md)
- [Automatic conflict resolution](docs/user/auto-resolve.md)
- [Undo](docs/user/undo.md)
- [Keyboard shortcuts](docs/reference/shortcuts.md)
- [The whole app on one page](docs/architecture/index.md)

## Development

- `npm run check` is the full check: type check, comment check, interface tests and build, bundle
  size, `cargo fmt`, clippy and the Rust tests.
- `npm run bindings` regenerates `src/ipc/bindings.ts` after a command changes; the check fails
  while it is stale.
- `npm run fixtures`, then `cargo bench -p memegit-core -- --gate`, runs the core's speed gates.

The rest is in [docs/develop/](docs/develop/index.md).

## Contributing

Bug reports and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) says how to build,
what to run before a pull request, the rules a review holds a change to, and what a bug report
needs.

## Security

memegit runs Git with an argument vector and no shell, checks every name and path the window sends
before it acts on one, and keeps the GitHub sign-in in the macOS Keychain.
[The security model](docs/architecture/security.md) lists each rule with its reason and the code
that keeps it. Please report a vulnerability privately, not in a public issue: use **Report a
vulnerability** on the repository's **Security** tab.

## License

memegit is released under the [MIT License](LICENSE). The third-party packages whose code ships in
the app, each with its licence and the licence and notice files found in its folder, are listed in
[src-tauri/resources/THIRD-PARTY-NOTICES.txt](src-tauri/resources/THIRD-PARTY-NOTICES.txt),
which the app bundle carries next to `LICENSE`; [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md)
says how that list is made. The two vendored crates and their changes are described in
[vendor/README.md](vendor/README.md).

## Acknowledgements

memegit stands on these projects:

- [Git](https://git-scm.com), which memegit runs for its writes.
- [Tauri](https://tauri.app), the window and the bridge between the interface and the core.
- [gitoxide](https://github.com/GitoxideLabs/gitoxide) (`gix`), which reads repositories
  in-process.
- [React](https://react.dev), the interface.
- [CodeMirror](https://codemirror.net), the diff and conflict editors.
- [xterm.js](https://xtermjs.org), the terminal.
- [tree-sitter](https://tree-sitter.github.io/tree-sitter/), the parsers behind automatic
  resolution.
- [weave](https://github.com/Ataraxy-Labs/weave), the syntax-aware three-way merge behind
  automatic resolution.

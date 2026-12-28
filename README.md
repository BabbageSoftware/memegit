<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" alt="GitPerseus icon">
</p>

<h1 align="center">GitPerseus</h1>

<p align="center">A quick desktop Git client for Windows and macOS, with a Rust core, that runs your own Git.</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/BabbageSoftware/perseus" alt="License: MIT"></a>
</p>

<!-- screenshot -->

Free and open source (MIT), for Windows 10 or 11 and macOS 13.3 or later on Apple silicon.
You need no account; connecting GitHub is optional.

## Features

- **Quick.** It starts fast and stays smooth, even on large repositories.
- **History.** A graph per tab, diffs, file history and blame, and search across all of it.
- **Changes.** Stage files or single lines, commit with your hooks and signing, and stash.
- **Branches.** Merge and rebase (interactive too), cherry-pick, revert, reset, tags, git flow, worktrees.
- **Conflicts.** Resolve block by block, or have supported files merged again by function and class.
- **Undo.** Undo most steps with ⌘Z (Ctrl+Z on Windows).
- **GitHub.** Clone, publish, fork and merge pull requests; grant access from a notice where GitPerseus has none.
- **Palette and terminal.** ⌘K finds anything; each tab has a terminal.
- **Your own Git.** Writes run your `git`; apart from your remotes, GitPerseus connects only to GitHub.

## Install

GitPerseus updates itself. [Installing GitPerseus](docs/user/installing.md) has every detail.

**Windows 10 or 11 (x64).** Each installs for you alone, with no administrator rights.

- Download `GitPerseus_<version>_x64-setup.exe` from the [latest release](https://github.com/BabbageSoftware/perseus/releases/latest) and run it.
  SmartScreen warns about an unknown publisher the first time: choose **More info**, then **Run anyway**.
- With [Scoop](https://scoop.sh):

  ```powershell
  scoop install https://github.com/BabbageSoftware/perseus/releases/latest/download/perseus.json
  ```

- With winget, once the package is accepted into winget's community repository:

  ```powershell
  winget install BabbageSoftware.GitPerseus
  ```

**macOS 13.3 or later on Apple silicon.**

- In Terminal:

  ```sh
  curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh | sh
  ```

  It checks the download and never asks for your password. [Read the script](https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh) first.
- Or download `GitPerseus_<version>_aarch64.dmg` from the [latest release](https://github.com/BabbageSoftware/perseus/releases/latest) and drag GitPerseus into Applications.
  macOS refuses the first open: in **System Settings → Privacy & Security**, choose **Open Anyway** beside the message about GitPerseus, and confirm. This is needed once.

An Intel Mac has no download: build from source.

To check a download's checksum or where it was built, see [Installing GitPerseus](docs/user/installing.md#verify-a-download).

## Build from source

### Requirements

macOS 13.3 or later with the Xcode Command Line Tools, Rust (pinned in `rust-toolchain.toml`),
Node.js `^22.22.2`, `^24.15.0` or 26 or later, and Git 2.35 or later.

```sh
git clone https://github.com/BabbageSoftware/perseus.git
cd perseus
npm ci
npm run tauri dev       # run in development
npm run tauri build     # build the app
```

Windows builds and the rest: [docs/develop/](docs/develop/index.md).

## Documentation

The [user guide](docs/user/index.md) and [all the docs](docs/README.md).

## Contributing

Bug reports and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md).

## Security

Report a vulnerability privately on the **Security** tab, not in a public issue.

## License

The [MIT License](LICENSE): free to use, change and share.
Third-party notices: [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

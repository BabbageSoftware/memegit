<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" alt="memegit icon">
</p>

<h1 align="center">memegit</h1>

<p align="center">A quick desktop Git client for Windows and macOS, with a Rust core, that runs your own Git.</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/github/license/BabbageSoftware/memegit" alt="License: MIT"></a>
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
- **GitHub.** Clone, publish, fork and merge pull requests; grant access from a notice where memegit has none.
- **Palette and terminal.** ⌘K finds anything; each tab has a terminal.
- **Your own Git.** Writes run your `git`; apart from your remotes, memegit connects only to GitHub.

## Install

memegit updates itself. [Installing memegit](docs/user/installing.md) has every detail.

**Windows 10 or 11 (x64).** Each installs for you alone, with no administrator rights.

- Download `memegit_<version>_x64-setup.exe` from the [latest release](https://github.com/BabbageSoftware/memegit/releases/latest) and run it.
  SmartScreen warns about an unknown publisher the first time: choose **More info**, then **Run anyway**.
- With [Scoop](https://scoop.sh) (from the release after v0.2.1):

  ```powershell
  scoop install https://github.com/BabbageSoftware/memegit/releases/latest/download/memegit.json
  ```

- With winget, once the package is accepted into winget's community repository:

  ```powershell
  winget install BabbageSoftware.memegit
  ```

**macOS 13.3 or later on Apple silicon.**

- In Terminal (from the release after v0.2.1):

  ```sh
  curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/memegit/main/install.sh | sh
  ```

  It checks the download and never asks for your password; it catches a damaged download, not a
  compromised release (`gh attestation verify` below does). [Read the script](https://raw.githubusercontent.com/BabbageSoftware/memegit/main/install.sh) first.
- Or download `memegit_<version>_aarch64.dmg` from the [latest release](https://github.com/BabbageSoftware/memegit/releases/latest) and drag memegit into Applications.
  macOS refuses the first open: in **System Settings → Privacy & Security**, choose **Open Anyway** beside the message about memegit, and confirm. This is needed once.

An Intel Mac has no download: build from source.

### Verify a download

From the release after v0.2.1, each release carries `SHA256SUMS`. In the downloaded file's folder:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
```

In PowerShell, `(Get-FileHash <file>).Hash -eq '<sum from the file's line>'` prints `True` if they match.
The [GitHub CLI](https://cli.github.com) shows a file came from this repository's release workflow:

```sh
gh attestation verify <file> -R BabbageSoftware/memegit
```

## Build from source

### Requirements

macOS 13.3 or later with the Xcode Command Line Tools, Rust (pinned in `rust-toolchain.toml`),
Node.js `^22.22.2`, `^24.15.0` or 26 or later, and Git 2.35 or later.

```sh
git clone https://github.com/BabbageSoftware/memegit.git
cd memegit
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

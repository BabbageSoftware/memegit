# Installing GitPerseus

GitPerseus updates itself once installed.

**Windows 10 or 11 (x64).** Each way installs GitPerseus for you alone and asks for no
administrator rights.

- With winget, once the package is accepted into winget's community repository:

  ```powershell
  winget install BabbageSoftware.GitPerseus
  ```

- With [Scoop](https://scoop.sh):

  ```powershell
  scoop install https://github.com/BabbageSoftware/perseus/releases/latest/download/perseus.json
  ```

  Scoop runs GitPerseus's own installer, which puts it in `%LOCALAPPDATA%\GitPerseus`, not in Scoop's
  folder.
- Or download `GitPerseus_<version>_x64-setup.exe` from the
  [latest release](https://github.com/BabbageSoftware/perseus/releases/latest) and run it.
  SmartScreen warns about an unknown publisher the first time: choose **More info**, then
  **Run anyway**.

**macOS 13.3 or later on Apple silicon.**

- In Terminal:

  ```sh
  curl -fsSL https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh | sh
  ```

  It downloads the latest release's app, checks it against the release's `SHA256SUMS` and
  checks that the app's (ad hoc) code seal is intact, then moves it into Applications
  (`~/Applications` when `/Applications` is not writable); it never asks for your password.
  This catches a damaged or altered download, not a compromised release: `gh attestation
  verify` (below) is what ties a file to this repository's build. You can read the script first
  at [that address](https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh).
- Or download `GitPerseus_<version>_aarch64.dmg` from the
  [latest release](https://github.com/BabbageSoftware/perseus/releases/latest), open it and drag
  GitPerseus into Applications. At the first open, macOS says it cannot verify the app and does not
  open it. Open **System Settings → Privacy & Security**, choose **Open Anyway** beside the
  message about GitPerseus, and confirm. This is needed once.

A Mac with an Intel processor has no download: build it from source ([Building and running](../develop/building.md)).

## Verify a download

From v0.2.2 on, each release carries `SHA256SUMS`. With it in the same folder as the downloaded file:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing
```

This ties the file to that release's `SHA256SUMS`, which comes from the same release. In
PowerShell, `(Get-FileHash <file>).Hash -eq '<sum from the file's line>'` prints `True` when they
match (`Get-FileHash` prints upper case, `SHA256SUMS` lower case; `-eq` ignores the case). Each
installer and package also has a build provenance attestation: with the
[GitHub CLI](https://cli.github.com),

```sh
gh attestation verify <file> -R BabbageSoftware/perseus
```

shows that the file was built from this repository by its release workflow.

## Coming from memegit

GitPerseus was called memegit up to version 0.2.2. memegit 0.2.2 updates itself to GitPerseus.

**What comes along.** The first time GitPerseus starts, it copies across, once:

- your settings: theme, recent repositories, open tabs, how many commits load, merging, the
  default pull, auto fetch, priority branches, automatic conflict resolution and automatic
  updates. Each value is checked as GitPerseus checks its own settings file; a value it would
  not accept is dropped or set to its default, and a file it cannot read gives every default.
- the SSH key memegit made for GitHub, so a key you added to GitHub keeps working. It is still
  listed on GitHub as `memegit (<date>)`.

Inside each repository, GitPerseus also finishes what memegit left stopped there: a conflict it
resolved automatically, and an interactive rebase stopped on a line. memegit's own folders are
never changed or deleted.

**What does not come along.**

- **Your GitHub sign-in.** GitPerseus never reads memegit's. Connect again in **Settings** ›
  **GitHub** ([GitHub](github.md)). memegit's sign-in stays where memegit kept it until you
  remove it:
  - macOS: open **Keychain Access**, search for `com.memegit.app.github` in the login keychain,
    and delete that item.
  - Windows: open **Credential Manager** › **Windows Credentials**, find the generic credential
    `com.memegit.app.github`, and choose **Remove**.
- The crash log, and anything memegit kept only while it ran.

**The active remote.** memegit kept each repository's active remote as `memegit.activeRemote`
in the repository's Git configuration; GitPerseus writes `perseus.activeRemote`. While a
repository has only the old one, GitPerseus uses it. Once you choose an active remote in
GitPerseus, the new one is written and wins; the old one stays, unused, and you can remove it
with `git config --unset memegit.activeRemote`.

**After the update.**

- macOS: the update replaces the app inside its folder, so it can still be at
  `/Applications/memegit.app`. You can rename it to `GitPerseus.app` while it is not running.
- Windows: GitPerseus installs into `%LOCALAPPDATA%\GitPerseus`; memegit's own install in
  `%LOCALAPPDATA%\memegit` can stay beside it. If memegit is still listed in **Settings** ›
  **Apps**, uninstall it there; your settings and key have been copied already.
- memegit's folders can be deleted by hand once you no longer need them: on macOS
  `~/Library/Application Support/com.memegit.app`; on Windows `%APPDATA%\com.memegit.app` and
  `%LOCALAPPDATA%\com.memegit.app`.

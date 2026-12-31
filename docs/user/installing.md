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

GitPerseus was called memegit up to version 0.2.5. memegit 0.2.2's updater is built to install
GitPerseus as its next version: it reads the same release address, and GitPerseus's update
packages are signed with the same key. You can also install GitPerseus fresh, as above.

**What comes along.** While GitPerseus has no settings file of its own (in practice, at its first
start), it copies across:

- your settings: theme, recent repositories, open tabs, how many commits load, merging, the
  default pull, auto fetch, priority branches, automatic conflict resolution and automatic
  updates. Each value is checked as GitPerseus checks its own settings file; a value it would
  not accept is dropped or set to its default, and a file it cannot read gives every default.
- the SSH key memegit made for GitHub, so a key you added to GitHub keeps working. It is still
  listed on GitHub as `memegit (<date>)`.

memegit's settings folders are only read, never changed. Inside each repository, GitPerseus
finishes what memegit left stopped there, in memegit's folders under `.git`:

- a conflict memegit resolved automatically (`.git/memegit/auto-resolve`): GitPerseus uses that
  folder while it has none of its own, and removes it when the stop ends, as memegit would have;
- an interactive rebase memegit stopped on a line (`.git/rebase-merge/memegit`): continue and skip
  keep the messages you typed;
- copies memegit kept for undo (`.git/memegit/undo`): those of a memegit that is no longer running
  are removed, as memegit removed its own.

An interactive rebase whose memegit was ended in the middle of a run (not stopped on a line)
continues with Git's own messages: the ones you typed in memegit's dialog are lost.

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

- macOS: the update replaces what is inside the app's bundle and keeps the bundle where it is,
  so the updated app keeps its old name, `memegit.app`, in Applications. It is GitPerseus, and it
  updates itself from then on. To have the new name, quit it, install GitPerseus fresh (as
  above), then delete `memegit.app`. Do not keep both: they are the same app, and each would
  update itself.
- Windows: GitPerseus's installer installs into `%LOCALAPPDATA%\GitPerseus`, beside memegit's
  `%LOCALAPPDATA%\memegit`, which it does not remove. When it finds memegit's Start menu
  shortcut, it puts a GitPerseus shortcut in its place and removes memegit's; the same for a
  desktop shortcut. A taskbar pin of memegit is not changed: unpin it and pin GitPerseus.
  memegit stays listed in **Settings** › **Apps**: once GitPerseus has started once (it copies
  your settings and key then), uninstall memegit there. GitPerseus and its shortcut stay.
- memegit's settings folders can be deleted by hand once GitPerseus has started once: on macOS
  `~/Library/Application Support/com.memegit.app`; on Windows `%APPDATA%\com.memegit.app` and
  `%LOCALAPPDATA%\com.memegit.app`.

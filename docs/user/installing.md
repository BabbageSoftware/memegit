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

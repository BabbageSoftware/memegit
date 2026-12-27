# Installing memegit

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

A Mac with an Intel processor has no download: build it from source ([Building and running](../develop/building.md)).

## Verify a download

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

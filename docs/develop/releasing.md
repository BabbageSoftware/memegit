# Releasing and updates

GitPerseus updates itself from this repository's GitHub releases. The updater only reads
releases that are **published** in a **public** repository, through the addresses in
`plugins.updater.endpoints` in `src-tauri/tauri.conf.json`, in this order:

    https://github.com/BabbageSoftware/perseus/releases/latest/download/latest.json
    https://github.com/BabbageSoftware/memegit/releases/latest/download/latest.json

The updater tries the next address when one does not answer with success. The second is the
repository's name up to 0.2.5 (the app was called memegit): memegit 0.2.5 and earlier know only
that address, and GitHub redirects it once the repository is renamed (expected, not tested
here). `bundle_tests.rs` pins both and their order.

## What the person sees

- At the first start, a notice asks: **Install automatically** or **Ask me first**. Closing
  it without an answer asks again at the next start. The answer is `auto_update` in
  `settings.json` and the **Updates** switch in Settings → General.
- GitPerseus looks for a new version at start and every six hours (release builds only; a
  debug build and a measurement run never look).
- **Automatic:** the new version downloads in the background and installs when GitPerseus quits.
  A notice says so and offers **Restart now**.
- **Ask me first:** a notice says a new version is available and offers **Update now**. It
  comes back at every look while the version is still new.
- Windows runs the NSIS installer in passive mode (a progress bar, no questions); macOS
  replaces the app bundle in place. Either way the app restarts after **Restart now** or
  **Update now**.

Code: `src-tauri/src/updates.rs` (check, download, install, install at quit) and
`src/features/updates/updates.ts` (the question, the looks, the notices).

## The signing key

Every update package is signed, and the app refuses one whose signature does not match the
public key in `tauri.conf.json` (`plugins.updater.pubkey`). This is separate from Windows
code signing and Apple notarisation.

- The private key is kept outside the repository, at `%USERPROFILE%\.tauri\memegit-updater.key`
  on the machine that made it, with no password. Back it up somewhere safe: **if it is
  lost, installed copies can no longer be updated**; a new key needs a new public key in
  the app, which only a manual install delivers.
- CI reads it from the repository secret `TAURI_SIGNING_PRIVATE_KEY`. To set it:

      gh secret set TAURI_SIGNING_PRIVATE_KEY --repo BabbageSoftware/perseus < "$env:USERPROFILE\.tauri\memegit-updater.key"

## Making a release

1. The repository must be `BabbageSoftware/perseus` (renamed from `BabbageSoftware/memegit`).
   The README, `install.sh`, the Scoop and winget manifests and the release notes name that
   address, so the workflow's first step stops any other repository with:
   `Rename the repository to BabbageSoftware/perseus before releasing: the README, install
   commands and manifests name that address.` (tested in `scripts/release-workflow.test.ts`).
2. Raise the version in the root `Cargo.toml` (`[workspace.package] version`) and in
   `package.json`, and commit it to `main`. The app's version comes from `Cargo.toml`.
3. Tag and push:

       git tag v0.3.0
       git push origin v0.3.0

4. `.github/workflows/release.yml` checks the repository and that the tag matches the version, builds Windows (on
   GitHub's runner) and macOS on Apple silicon (on GitHub's hosted Mac), signs the
   update packages, attests the built files, and uploads the installers, the update
   packages and `latest.json` to a draft release. On Windows it then checks the built
   `target/release/perseus.exe` with `scripts/check-windows-exe.mjs`: an 8 MiB stack reserve
   for the main thread, and no stack frame over 256 KiB (see "The main thread's stack" in
   `docs/develop/windows.md`). `tauri-action` builds and uploads in one step, so the check runs
   after the draft holds the installer; when it fails, the Windows job fails and the draft is
   never published. Once every build passed, the `publish`
   job downloads the draft's installers, writes `SHA256SUMS`, the Scoop and winget
   manifests and the release notes from them (`scripts/release-files.mjs`), uploads them,
   and publishes the release.
   Running copies see it at their next look.

   When the exe check fails, the tag leaves an unpublished draft that holds the installer, the
   update packages and `latest.json`. The updater does not see a draft. Re-running the job
   builds the same commit and fails again: delete the draft by hand, fix the cause, raise the
   version and tag the new one. To find out before tagging, run
   `scripts/windows/check.ps1 -Bundle` on a Windows PC: its bundle step runs the same check on
   the exe it built, so the stack size and the frames are proven first.
5. Submit the winget manifest by hand (below).

A local `npm run tauri build` makes the installer without update packages and needs no
key. To make them locally, set `TAURI_SIGNING_PRIVATE_KEY` to the key file's path and add
`--config src-tauri/tauri.release.conf.json`. On a Mac, making the `.dmg` drives Finder to
lay out its window, and macOS asks once for permission to control Finder; with `CI=true` in
the environment that step is skipped.

## What a release holds

- **Windows:** `GitPerseus_<version>_x64-setup.exe`, the NSIS installer. It installs GitPerseus and
  is also the update package (with its `.sig`).
- **macOS (Apple silicon):** `GitPerseus_<version>_aarch64.dmg` for the first install, and the
  app bundle packed as `GitPerseus_aarch64.app.tar.gz` (with its `.sig`), which is the update
  package and what `install.sh` installs. Both hold the same app.
- `latest.json`, which names the version and points each system at its update package.
- `SHA256SUMS`: the SHA-256 of the setup, the disk image and the `.app.tar.gz`, sorted by
  name, in the format `shasum -a 256 -c` reads. The `.sig` files and `latest.json` are not in
  it: the updater checks those.
- `perseus.json`: the Scoop manifest. `scoop install <its latest/download address>` runs the
  setup silently (`/S`), so GitPerseus lands in `%LOCALAPPDATA%\GitPerseus` as with the setup, not
  in Scoop's folder; `scoop uninstall perseus` (and every `scoop update`) runs GitPerseus's own `uninstall.exe`
  silently, and stops with a sentence, leaving GitPerseus in place, if that uninstall fails.
  `checkver` and `autoupdate` let a Scoop bucket follow new releases, if one ever lists it.
- `BabbageSoftware.GitPerseus.yaml`, `BabbageSoftware.GitPerseus.installer.yaml` and
  `BabbageSoftware.GitPerseus.locale.en-US.yaml`: the winget manifest set (version, installer,
  default locale), schema 1.6.0. They are three plain assets rather than one zip, so each can
  be read in the browser and copied as it is into the submission.
- A build provenance attestation for each file the builds made (setup, disk image,
  `.app.tar.gz`), made by `actions/attest-build-provenance` in the `build` job and kept by
  GitHub: `gh attestation verify <file> -R BabbageSoftware/perseus` checks a file against
  it. A failed attestation fails the build, so the release is not published.
- The notes: how to install on each system and how to verify a download, then "See the
  commits since the last release."

### How the files are written

`node scripts/release-files.mjs <version> <assets folder> <output folder>` reads the three
installers and packages of `<version>` from the folder (a missing one, or a second one of the
same kind, is refused by name), and writes `SHA256SUMS`, `perseus.json`, `winget/` and
`release-notes.md`. It fetches nothing and gives the same bytes for the same inputs, so it
can be run by hand over a release's downloaded assets to check what CI uploaded. The
installer addresses in the manifests are the versioned ones
(`releases/download/v<version>/…`), so an old manifest keeps naming the file whose sum it
holds. Tests: `scripts/release-files.test.ts`.

### The Mac install command

`install.sh` at the repository root is served from `main` at
`https://raw.githubusercontent.com/BabbageSoftware/perseus/main/install.sh`. It reads the
latest release's `GitPerseus_aarch64.app.tar.gz` and `SHA256SUMS`, and refuses unless the sum
matches, `codesign --verify --deep --strict` passes on the unpacked app and its bundle
identifier is `com.gitperseus.app`. The sum ties the package to the release's own
`SHA256SUMS` and the ad-hoc seal shows the bundle is intact, so together they catch a damaged
or altered download, not a compromised release; the attestation is what ties a file to this
workflow. It replaces an older copy only after those checks, and not while GitPerseus runs; if
the swap does not finish (a failed move, Ctrl-C), it puts the old copy back. Its whole body is
in `main()`, called on the last line, so a download cut short runs nothing. Because a change to it reaches everyone who runs the command at once,
review it as carefully as a release. Tests: `scripts/install.test.ts` (macOS only; they run
it over a fake signed app with `PERSEUS_INSTALL_FROM` and `PERSEUS_INSTALL_DIR`, and stub
`uname`, `sw_vers`, `pgrep` and, for the swap's failures, `mv` on `PATH`).

### Submitting to winget

winget's community repository takes a pull request per version; it is done by a person,
not by the workflow, since the first submission is reviewed and a fork of `winget-pkgs` is
needed.

1. On a Windows machine with winget, download the release's three
   `BabbageSoftware.GitPerseus*.yaml` files into one folder, and check them:

       winget validate --manifest <folder>

   Optionally, install from them in a Windows Sandbox: `winget install --manifest <folder>`.
   That needs local manifests turned on once, as administrator:
   `winget settings --enable LocalManifestFiles`.
2. In a fork of `microsoft/winget-pkgs`, put them under
   `manifests/b/BabbageSoftware/GitPerseus/<version>/` and open a pull request. The files use
   schema 1.6.0, which winget accepts; a newer `ManifestVersion` (with its `$schema` line)
   can be used at submission if the repository asks for one.
3. Until the first version is merged, `winget install BabbageSoftware.GitPerseus` finds
   nothing; the README says so.

### Not verified until it runs on GitHub and on a PC

- The `publish` job's new steps and the attestation step have not run yet: the first tagged
  release after this change is their first run.
- The Windows exe check (`Check the Windows exe's stack`) and the 8 MiB stack reserve the build
  script links in have not run on Windows: the check's tests use small made-up PE files, and its
  only run on a real exe was on 0.2.2's (reserve 1 MiB, 101 frames over 256 KiB, the largest
  1,482,816 bytes), which it fails as it should. The first tagged release after this change is
  the first build it checks. If a frame over 256 KiB is left that the clippy lint does not see,
  that run fails, and the five largest frames it lists say where to look.
- The Scoop manifest's install and uninstall scripts have not run on Windows. The install
  folder (`%LOCALAPPDATA%\GitPerseus`), the uninstaller's name (`uninstall.exe`) and the uninstall
  entry (`HKCU\…\Uninstall\GitPerseus`, Publisher `BabbageSoftware`, from `bundle.publisher`) come from the NSIS template in the
  Tauri CLI this repository pins, read offline, not from an installed copy.
- The winget manifests have not been through `winget validate`.
- The installer hook `src-tauri/windows/installer-hooks.nsh` (named by
  `bundle.windows.nsis.installerHooks`) has not been built by makensis nor run. It exists for
  memegit 0.2.x users: the template installs GitPerseus beside memegit and, in update mode,
  makes no shortcut, so their Start menu would keep opening memegit, which would install the
  same release again at every quit. After the template's own steps, the hook replaces memegit's
  Start menu and desktop shortcuts (found through memegit's uninstall entry, only when they
  point at memegit's executable) with GitPerseus's, made as the template makes them; it removes
  nothing else and runs nothing. `bundle_tests.rs` pins what can be pinned without NSIS (the
  config names it, ASCII, the macros it defines and uses are the pinned template's). Before the
  first release, on a Windows PC:
  1. Fresh install (no memegit ever): run the new setup. The Start menu and desktop are what
     the template makes; nothing about memegit appears.
  2. Install memegit 0.2.5 (its setup from the v0.2.5 release), start it once, then run the new
     setup as its updater does: `GitPerseus_<v>_x64-setup.exe /P /UPDATE`. Check: the Start menu
     has `GitPerseus` and no `memegit`; a desktop `GitPerseus` only if memegit had one; the
     shortcut starts `%LOCALAPPDATA%\GitPerseus\perseus.exe`; Apps & features lists both
     GitPerseus and memegit. Start GitPerseus from the Start menu, quit it, start it again: no
     installer runs, and it is GitPerseus each time.
     GitPerseus's window groups on the taskbar under its own shortcut, and under a pin of
     GitPerseus made from it, not under memegit's.
  3. Uninstall memegit under Apps & features. GitPerseus stays installed, its Start menu (and
     desktop) shortcut stays and starts it, and its settings are the carried ones.
  4. Shortcuts the hook must leave alone, each with memegit 0.2.5 installed again first:
     a `memegit.lnk` the person renamed, moved to another folder, or pointed elsewhere stays as
     it is; a `GitPerseus.lnk` already in the Start menu or on the desktop is kept, not
     replaced.
  5. Uninstall GitPerseus: the shortcuts the hook made are removed with it, as the template's
     own are.
  6. The real 0.2.5 updater path (**Update now**, and install at quit) can only be tried once a
     GitPerseus release exists, or against a local update feed that 0.2.5 reads; steps 2-3 run
     the setup by hand with the flags 0.2.5 passes (`/P /UPDATE`).
  7. Delete the hook once no 0.2.x installation is left to update.
- `install.sh` has run in its tests over a fake app, and once over the real v0.2.1
  `memegit_aarch64.app.tar.gz` (the app was called memegit up to 0.2.5) from a local folder; it
  has not yet fetched from a release over https. Whether macOS asks for **Open Anyway** after it (curl does not mark
  files as downloaded, as a browser does) is not checked on a clean Mac.

The Mac app is signed ad hoc (`bundle.macOS.signingIdentity` is `"-"` in `tauri.conf.json`):
the whole bundle is sealed, `perseus-askpass` included, but with no Apple certificate and
no notarisation. The build needs no certificate and no Apple account. What this means for
the person:

- At the first open, macOS says it cannot verify the app and does not open it. They open
  **System Settings → Privacy & Security** and choose **Open Anyway** beside the message
  about GitPerseus. This is needed once.
- The GitHub sign-in is a generic password item in the login Keychain
  (`crates/core/src/platform/github/macos.rs`), and macOS lets the app that made the item
  read it without asking. It knows that app by its signature, and an ad-hoc signature
  changes with every build. After each update, macOS may ask once more for the Keychain
  item; **Always Allow** answers it for that version.

## Not covered

- The Windows installer is not code-signed, and the Mac app is signed ad hoc but not
  notarised: Windows SmartScreen and macOS Gatekeeper warn at the first install (see above).
  Updates install without that warning.
- The Mac app has no Developer ID signature, so macOS may ask again for the Keychain item
  after an update.
- macOS on Intel is not built by the workflow.

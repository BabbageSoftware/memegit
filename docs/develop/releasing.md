# Releasing and updates

memegit updates itself from this repository's GitHub releases. The updater only reads
releases that are **published** in a **public** repository, through the address in
`plugins.updater.endpoints` in `src-tauri/tauri.conf.json`:

    https://github.com/BabbageSoftware/memegit/releases/latest/download/latest.json

## What the person sees

- At the first start, a notice asks: **Install automatically** or **Ask me first**. Closing
  it without an answer asks again at the next start. The answer is `auto_update` in
  `settings.json` and the **Updates** switch in Settings → General.
- memegit looks for a new version at start and every six hours (release builds only; a
  debug build and a measurement run never look).
- **Automatic:** the new version downloads in the background and installs when memegit quits.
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

      gh secret set TAURI_SIGNING_PRIVATE_KEY --repo BabbageSoftware/memegit < "$env:USERPROFILE\.tauri\memegit-updater.key"

## Making a release

1. Raise the version in the root `Cargo.toml` (`[workspace.package] version`) and in
   `package.json`, and commit it to `main`. The app's version comes from `Cargo.toml`.
2. Tag and push:

       git tag v0.2.1
       git push origin v0.2.1

3. `.github/workflows/release.yml` checks the tag matches the version, builds Windows (on
   GitHub's runner) and macOS on Apple silicon (on GitHub's hosted Mac), signs the
   update packages, uploads the installers, the update packages and `latest.json` to a
   draft release, and publishes
   it once every build passed.
   Running copies see it at their next look.

A local `npm run tauri build` makes the installer without update packages and needs no
key. To make them locally, set `TAURI_SIGNING_PRIVATE_KEY` to the key file's path and add
`--config src-tauri/tauri.release.conf.json`. On a Mac, making the `.dmg` drives Finder to
lay out its window, and macOS asks once for permission to control Finder; with `CI=true` in
the environment that step is skipped.

## What a release holds

- **Windows:** `memegit_<version>_x64-setup.exe`, the NSIS installer. It installs memegit and
  is also the update package (with its `.sig`).
- **macOS (Apple silicon):** `memegit_<version>_aarch64.dmg` for the first install, and the
  app bundle packed as a `.app.tar.gz` (with its `.sig`), which is the update package. Both
  hold the same app.
- `latest.json`, which names the version and points each system at its update package.

The Mac app is signed ad hoc (`bundle.macOS.signingIdentity` is `"-"` in `tauri.conf.json`):
the whole bundle is sealed, `memegit-askpass` included, but with no Apple certificate and
no notarisation. The build needs no certificate and no Apple account. What this means for
the person:

- At the first open, macOS says it cannot verify the app and does not open it. They open
  **System Settings → Privacy & Security** and choose **Open Anyway** beside the message
  about memegit. This is needed once.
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

# Releasing and updates

memegit updates itself from this repository's GitHub releases. The updater only reads
releases that are **published** in a **public** repository, through the address in
`plugins.updater.endpoints` in `src-tauri/tauri.conf.json`:

    https://github.com/Nodios/memegit/releases/latest/download/latest.json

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

      gh secret set TAURI_SIGNING_PRIVATE_KEY --repo Nodios/memegit < "$env:USERPROFILE\.tauri\memegit-updater.key"

## Making a release

1. Raise the version in the root `Cargo.toml` (`[workspace.package] version`) and in
   `package.json`, and commit it to `main`. The app's version comes from `Cargo.toml`.
2. Tag and push:

       git tag v0.2.0
       git push origin v0.2.0

3. `.github/workflows/release.yml` checks the tag matches the version, builds Windows (on
   GitHub's runner) and macOS (on the project's self-hosted Mac runner, labels `self-hosted`
   and `macOS`; off for now, see the comment in the workflow), signs the update packages, uploads
   the installers, the update packages and `latest.json` to a draft release, and publishes
   it once every build passed.
   Running copies see it at their next look.

A local `npm run tauri build` makes the installer without update packages and needs no
key. To make them locally, set `TAURI_SIGNING_PRIVATE_KEY` to the key file's path and add
`--config src-tauri/tauri.release.conf.json`.

## Not covered

- The installers are not code-signed (Windows) or notarised (macOS): Windows SmartScreen
  and macOS Gatekeeper warn at the first install. Updates install without that warning.
- macOS is built for the architecture of the self-hosted Mac only.

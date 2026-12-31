# Milestone 12 smoke check: GitHub sign-in and an SSH key

**This check needs a real client id.** The build as committed has an empty
`GITHUB_CLIENT_ID` (`crates/core/src/github/mod.rs`), so section 1 is all it can show.
For sections 2 to 7, register an OAuth App on GitHub first (Settings → Developer
settings → OAuth Apps → New OAuth App; any homepage and callback address; tick "Enable
Device Flow"), put its Client ID into the constant, and build again. Do not commit that
change unless the owner says the id is to ship.

Each step is one thing to do and one thing to see. Tick each box when you see what it
describes. If something looks different, write down what you saw next to the step. It
takes about thirty minutes.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- A GitHub account you may add an SSH key to, and a repository of yours on GitHub.
- Keychain Access (in /System/Applications/Utilities) and Terminal.

## 1. Not set up (the build as committed)

- [ ] 1.1 Open Settings (⌘,). The `GitHub` section reads `GitHub sign-in is not set up in
  this build.` and has no button.
- [ ] 1.2 In Keychain Access, search `com.gitperseus.app.github`: nothing is found, and
  opening Settings did not ask for Keychain access.

## 2. Connect

With a build that has the client id:

- [ ] 2.1 Quit and start GitPerseus. The first window appears as fast as before; Keychain
  Access shows no prompt at launch.
- [ ] 2.2 Open Settings. The `GitHub` section shows `Connect to GitHub`.
- [ ] 2.3 Click it. A dialog `Connect to GitHub` shows `Asking GitHub for a code…`, then
  `1. Copy this code:` with a code like `WDJB-MJHT` and `Copy`, `2. Enter it on GitHub:`
  with `Open GitHub`, and `Waiting for GitHub…` with `Cancel`.
- [ ] 2.4 Click `Copy`; it reads `Copied`. Paste in TextEdit: the code.
- [ ] 2.5 Click `Open GitHub`: the default browser opens `https://github.com/login/device`.
- [ ] 2.6 Enter the code and approve. The page asks for permission to manage public keys
  (write:public_key), to reach repositories (repo) and to update GitHub Action workflows
  (workflow). Within a few seconds the dialog closes by itself and the
  section reads `Connected as <your login>` with `Disconnect`, and `Generate an SSH key
  and add it to GitHub`.
- [ ] 2.7 In Keychain Access, search `com.gitperseus.app.github`: one item. In Finder, open
  `~/Library/Application Support/com.gitperseus.app/`: `settings.json` does not contain the
  token (open it in TextEdit; it has no `gho_` text).
- [ ] 2.8 Open the operation log panel: no entry mentions GitHub's token or the device
  code.

## 3. Endings

- [ ] 3.1 Disconnect, then Connect again, and click `Cancel`. The dialog closes; the section
  still shows `Connect to GitHub`.
- [ ] 3.2 Connect again; on GitHub click `Cancel` instead of approving. The dialog reads
  `Access was not granted on GitHub, so GitPerseus is not connected.` with `Close`.
- [ ] 3.3 Turn Wi-Fi off and click Connect. The dialog reads `Could not reach GitHub. Check
  the connection and try again.` Turn Wi-Fi on.
- [ ] 3.4 (Optional, 15 minutes) Connect and wait without entering the code. The dialog
  reads `The code expired before it was entered on GitHub. Connect again to get a new
  one.`
- [ ] 3.5 After each, Keychain Access finds no `com.gitperseus.app.github` item.

## 4. Add a key

- [ ] 4.1 Connect, then click `Generate an SSH key and add it to GitHub`. The section reads
  `SSH key added to GitHub` with a fingerprint `SHA256:…` and `Remove key`.
- [ ] 4.2 On github.com/settings/keys a key titled `GitPerseus (YYYY-MM-DD)` (today) is listed
  with the same fingerprint.
- [ ] 4.3 In Terminal: `ls -la ~/Library/Application\ Support/com.gitperseus.app/ssh` shows
  the folder `drwx------` and `perseus_ed25519` `-rw-------`.

## 5. Use the key

- [ ] 5.1 Make sure your own SSH setup does not already reach GitHub for this test: in
  Terminal, `ssh-add -D` (empties the agent; re-add your keys afterwards).
- [ ] 5.2 Open a repository whose remote is `git@github.com:OWNER/REPO.git`. Fetch, then
  Pull, then Push a new commit: each succeeds with no passphrase prompt.
- [ ] 5.3 Clone `git@github.com:OWNER/REPO.git` into a new folder: it succeeds.
- [ ] 5.4 In that repository run `git config core.sshCommand "ssh -o IdentitiesOnly=yes"`
  in Terminal and Fetch in GitPerseus: it fails with `Permission denied (publickey)` (GitPerseus
  adds nothing when you chose your own SSH command). Then `git config --unset
  core.sshCommand`.

## 6. Remove and disconnect

- [ ] 6.1 Click `Disconnect`. The section shows `Connect to GitHub`, and still `SSH key
  added to GitHub` with the fingerprint. Fetch still works.
- [ ] 6.2 Click `Remove key`. The section reads `The key is still listed on GitHub. Delete
  it there: github.com/settings/keys.` The `ssh` folder no longer has the key files.
- [ ] 6.3 Delete the key on github.com/settings/keys.

## 7. A revoked sign-in

- [ ] 7.1 Connect. On GitHub, Settings → Applications → Authorized OAuth Apps, revoke the
  app. In GitPerseus click `Generate an SSH key and add it to GitHub`. A notice says `GitHub no
  longer accepts this sign-in. Connect again.`; the section shows `Connect to GitHub` and
  the same sentence; no key files were left in the `ssh` folder.

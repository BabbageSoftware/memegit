# Milestone 18 smoke check: Add a remote with `URL` and `GitHub`

This checks what only the real window and a real GitHub account show of the `Add a
remote` dialog: its two tabs, the keyboard, the account's repositories listed in the
dialog, the name it suggests, adding a remote from the list, and the box that offers to
fork. It takes about twenty minutes. Tick each box when you see what it describes. If
something looks different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock,
  not from a terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A GitHub account that GitPerseus can sign in with (Settings → GitHub → `Connect to GitHub`).
- A public repository on GitHub owned by someone else, here `OTHER/REPO` (any small one).
- A throwaway folder made for this session. Copy these lines into Terminal as they are.
  They set the repository's own `user.name` and `user.email`, so your global Git settings
  are not used or changed. They touch nothing outside `~/Desktop/perseus-smoke-18`.

  ```sh
  mkdir -p ~/Desktop/perseus-smoke-18 && cd ~/Desktop/perseus-smoke-18
  git init -q -b main work && cd work
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  echo one > a.txt && git add a.txt && git commit -qm one
  ```

## 1. Not connected

Start with GitPerseus not connected to GitHub (Settings → GitHub → `Disconnect` if it is).
Open `~/Desktop/perseus-smoke-18/work`.

- [ ] Press the plus beside `REMOTE`. `Add a remote` opens with two tabs under its title,
      `URL` (a chain-link icon) and `GitHub` (the GitHub mark), and `URL` is chosen.
      `Name` says `origin`, focus is in `GitHub address`, and there is no
      `Choose from GitHub…` button.
- [ ] Type `https://github.com/OTHER/REPO.git`. Within a moment the line under it says
      `OTHER/REPO on GitHub`.
- [ ] Shift+Tab to the `URL` tab and press Right. `GitHub` is chosen and says
      `Connect to GitHub to choose from your repositories.` with `Connect…`. Press Left:
      `URL` again, and the address you typed is still there.
- [ ] In `GitHub`, press `Connect…` and finish connecting in the browser. Back in the
      dialog, the tab now shows `Repository`, a filter field and your repositories.
- [ ] Press Escape. The dialog closes and focus is back on the plus beside `REMOTE`.

## 2. Connected: adding from the list

- [ ] Press the plus beside `REMOTE` again. The dialog now opens on `GitHub`.
- [ ] Nothing is chosen and `Add remote` is disabled. Click in `Name` and press Enter:
      nothing happens.
- [ ] Click one of your repositories. Its line is marked, `YOU/NAME on GitHub` shows
      under the list, and `Name` says `origin`.
- [ ] Type a few letters in the filter so the chosen line is hidden. The choice is
      dropped: the line under the list goes and `Add remote` is disabled; Enter adds
      nothing. Clear the filter and click the repository again.
- [ ] Switch the address form below the list to `HTTPS`, press `URL`, then `GitHub`. The
      same repository is still chosen and `Name` still says `origin`.
- [ ] Press `Add remote`. The dialog closes and `origin` appears under `REMOTE`. Hover it:
      its address is `https://github.com/YOU/NAME.git`, built by GitPerseus.

## 3. The suggested name and the fork box

- [ ] In Terminal, in the same folder: `git remote rename origin mine`, then
      `git remote add origin https://github.com/OTHER/REPO.git`. Back in GitPerseus the
      references read shows `mine` and `origin`.
- [ ] Press the plus beside `REMOTE`. On `GitHub`, `Name` is empty (`origin` is taken).
      Click a repository owned by `OTHER` (it shows under `Related` if it is the fork
      parent; otherwise filter for it): `Name` says `OTHER`. Type `up` in `Name`, then
      choose another line: `Name` still says `up`.
- [ ] No fork box shows: `mine` already points at a repository of yours.
- [ ] Press Escape. In Terminal: `git remote remove mine`. Open the dialog again. Under
      `Add remote` a box says `Fork OTHER/REPO on GitHub and add your fork as a remote.`
      with `Fork and add remote…`.
- [ ] Press `Fork and add remote…`. `Add a remote` closes and `Fork on GitHub` opens for
      `origin`. Press Cancel (no fork is made).

## 4. VoiceOver

- [ ] With VoiceOver on (Cmd+F5), open the dialog. VoiceOver says the tab list and
      `GitHub, selected, tab, 2 of 2` (or the same for `URL`). Left and Right move
      between the tabs and VoiceOver says each as it is chosen.
- [ ] Turn VoiceOver off (Cmd+F5).

## Cleaning up

```sh
rm -rf ~/Desktop/perseus-smoke-18
```

If section 2 added a remote to a repository you care about, nothing was changed on
GitHub: only the local folder above had a remote added.

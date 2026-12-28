# Milestone 17 smoke check: repositories on GitHub

This checks what only the real window and a real GitHub account show of Part 3 of
`docs/superpowers/specs/2026-12-24-remotes-and-github-design.md`. It covers
`New…` with `Local only` and `On GitHub`, `Publish to GitHub…`, `Fork on GitHub…`, the
`Related` group of the repository picker, and `Open on GitHub`. It takes about thirty
minutes. Tick each box when you see what it describes. If something looks different, write
down what you saw next to the step.

Some steps create repositories on your GitHub account. They are named `mg17-…` and are
private. Delete them on GitHub at the end (section 7).

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`. Start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- A GitHub account you may create private repositories on. Connect it later in this
  check, not before.
- Throwaway folders made for this session. Copy these lines into Terminal as they are.
  They set each repository's own `user.name` and `user.email`, so your global Git settings
  are not used or changed. Nothing outside `/tmp/mg17-repos` is touched.

  ```sh
  rm -rf /tmp/mg17-repos && mkdir -p /tmp/mg17-repos && cd /tmp/mg17-repos
  mkdir empty-one empty-two empty-three
  git init -q -b main publish-me && cd publish-me
  git config user.name "Smoke Test" && git config user.email "smoke@example.com"
  echo one > a.txt && git add a.txt && git commit -qm "first commit"
  cd .. && git init -q -b main taken && cd taken
  git config user.name "Smoke Test" && git config user.email "smoke@example.com"
  echo one > a.txt && git add a.txt && git commit -qm "first commit"
  git remote add origin /tmp/mg17-repos/nowhere.git
  cd .. && git init -q -b main related && cd related
  git config user.name "Smoke Test" && git config user.email "smoke@example.com"
  echo one > a.txt && git add a.txt && git commit -qm "first commit"
  git remote add origin https://github.com/octocat/Hello-World.git
  ```

  The last line only records an address: nothing is fetched.

## 1. New… with no account connected

- [ ] In Settings, the GitHub section says you are not connected. If it shows `Connected as
      …`, choose `Disconnect` first.
- [ ] Click `New…` in the tab bar. A dialog `New repository` opens with two choices:
      `Local only`, chosen, and `On GitHub`, greyed out. Under them it says `Connect to
      GitHub to create repositories there.` beside a `Connect…` button.
- [ ] With `Local only` chosen, click `Choose folder…`. The dialog closes and the macOS
      folder dialog opens, as `New…` did before. Choose `/tmp/mg17-repos/empty-one`. It
      opens in a new tab as an empty repository. Close the tab.
- [ ] Click `New…` again, then `Connect…`. The `Connect to GitHub` dialog opens. Follow it
      to the end. When it closes, `On GitHub` can be chosen in the same `New repository`
      dialog: you did not have to close and reopen it.

## 2. New… On GitHub

- [ ] Choose `On GitHub`. The form shows `Folder` with `No folder chosen` and `Choose…`,
      `Owner` with your login first, `Name` empty, `Description` empty and `Private`
      ticked. `Create` is greyed out.
- [ ] Click `Choose…`. The folder dialog is titled `Create Repository on GitHub in Folder`.
      Choose `/tmp/mg17-repos/empty-two`. `Name` now reads `empty-two`.
- [ ] Type `my app` in `Name`. Under it: `Use only letters, digits, ".", "-" and "_".`
      Type `.git`: `A name cannot be ".", ".." or ".git".` Type `-x`: `A name cannot start
      with "-".` Empty it: `Give the repository a name.` Each time `Create` is greyed out.
- [ ] Type `mg17-new` in `Name`. Paste 351 characters into `Description`: under it, `A
      description is at most 350 characters.` Clear the description.
- [ ] Click `Create`. While it runs the dialog says `Creating the repository on GitHub…`
      with `Cancel`. Then the dialog closes and `/tmp/mg17-repos/empty-two` opens in a tab.
      Its REMOTE section lists `origin`, with the GitHub icon. Nothing was pushed: the
      repository has no commit.
- [ ] On github.com, `mg17-new` exists, is private and is empty (no README).
- [ ] Click `New…` again, choose `On GitHub`, choose `/tmp/mg17-repos/empty-one` (made a
      repository in section 1). Click `Create`. The dialog stays open with
      `/tmp/mg17-repos/empty-one is a Git repository already. Open it, then publish it to
      GitHub.` (or the same sentence with the folder's full path), and every field keeps
      what you typed.
- [ ] Click `Choose…` again and choose `/tmp/mg17-repos/empty-three`. Set `Name` to
      `mg17-new` (taken since the step before last) and click `Create`. The dialog closes,
      `empty-three` opens in a tab with no remote, and a notice says `OWNER already has a
      repository named mg17-new. The local repository was created and opened, without a
      remote.` (your login in place of OWNER).

## 3. Publish to GitHub…

- [ ] Open `/tmp/mg17-repos/publish-me`. Right-click the `REMOTE` heading in the left
      panel. The menu has `Publish to GitHub…`. Choose it.
- [ ] The dialog `Publish to GitHub` has `Owner`, `Name` (reading `publish-me`),
      `Description` and `Private` (ticked). There is no folder and no remote name.
- [ ] Set `Name` to `mg17-published` and click `Publish`. The dialog closes. REMOTE lists
      `origin`, and `main` shows it is tracking `origin/main`, with nothing to push. On
      github.com, `mg17-published` has the commit `first commit`.
- [ ] Open `/tmp/mg17-repos/taken` (its `origin` is a local folder). Press Cmd+K, type
      `publish`, choose `Publish to GitHub…`. The dialog also has `Remote name`, reading
      your login.
- [ ] Type `origin` in `Remote name`: under it, `A remote named origin already exists.`
      Type `-x`: `That is not a valid remote name: use letters, digits, ".", "_" and "-".`
      Each time `Publish` is greyed out. Cancel (do not publish this one).

## 4. Fork on GitHub…

The `related` repository's `origin` is `octocat/Hello-World`, a public repository you do
not own.

- [ ] Open `/tmp/mg17-repos/related`. Right-click `origin` under REMOTE. The menu has `Open
      on GitHub` and `Fork on GitHub…`. In the `taken` tab, right-click its `origin` (a
      local folder): neither entry is there.
- [ ] Back in `related`, choose `Fork on GitHub…` on `origin`. The dialog shows `Remote
      name` with your login.
      Click `Fork`. It says `Waiting for GitHub to make the fork…` with `Cancel`. When it
      closes, REMOTE lists a remote named after your login. The active remote has not
      changed.
- [ ] Choose `Fork on GitHub…` on `origin` again. The name field reads your login, and under
      it, `A remote named LOGIN already exists.` `Fork` is greyed out. Cancel.

## 5. The Related group

- [ ] In the `related` tab, click `Add remote`, then `Choose from GitHub…`. The picker
      shows `Related` first, with forks of `octocat/Hello-World` (at most 100). Under them,
      after a line, your own repositories follow. Cancel both dialogs.
- [ ] Right-click `origin`, choose `Change address…` and type the address of your fork,
      `https://github.com/LOGIN/Hello-World.git` (your login in place of LOGIN). Open `Add
      remote`, then `Choose from GitHub…` again. `Related` now starts with
      `octocat/Hello-World`, marked `parent`.
- [ ] Type part of a related name in the filter: only matching lines remain, `Related`
      first. Type something that matches only one of your own repositories: the `Related`
      heading goes. Cancel both dialogs.
- [ ] Open `/tmp/mg17-repos/taken` (no GitHub remote). Add remote, `Choose from GitHub…`:
      there is no `Related` group. Cancel both.

## 6. Open on GitHub

Each step opens a page in your browser. Check the address it opens.

- [ ] In `publish-me`, right-click `origin` under REMOTE and choose `Open on GitHub`:
      `https://github.com/LOGIN/mg17-published`.
- [ ] Right-click `origin/main` under REMOTE (unfold `origin`): `Open on GitHub` opens
      `…/mg17-published/tree/main`.
- [ ] Right-click `main` under LOCAL: `Open on GitHub` opens the same `…/tree/main`.
- [ ] Right-click the commit `first commit` in the graph: `Open on GitHub` opens
      `…/mg17-published/commit/` followed by the full commit id.
- [ ] In `taken` (no GitHub remote), right-click `main` and the commit. Neither menu has
      `Open on GitHub`.

## 7. Clean up

- [ ] On github.com, delete `mg17-new`, `mg17-published` and your fork of `Hello-World`.
- [ ] In Terminal: `rm -rf /tmp/mg17-repos`.

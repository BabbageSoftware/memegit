# Milestone 13 smoke check: managing remotes

This checks renaming a remote, changing its address and removing it in the real window: the
remote line's tip and menu, the three palette pickers, the three dialogs, the undo of each,
an address that held a token, and a remote changed from outside while its dialog is open. It
takes about thirty minutes. Tick each box when you see what it describes. If something looks
different, write down what you saw next to the step.

Each step is one thing to do and one thing to see. Sections 1 to 9 contact nothing: no step
fetches, pulls or pushes. Sections 10 and 11 need a real GitHub sign-in and do contact
GitHub; they are marked so. The addresses are GitHub addresses only because GitPerseus accepts no
others.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock,
  not from a terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A small repository made for this session, in a folder of its own. Copy these lines into
  Terminal as they are. They set the repository's own `user.name` and `user.email`, so your
  global Git settings are not used or changed. The remotes' branches are made by hand, so
  nothing is fetched. The token in `tokened` is made up.

  ```sh
  mkdir -p ~/perseus-smoke-13 && cd ~/perseus-smoke-13
  git init -q -b main app && cd app
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  echo one > a.txt && git add a.txt && git commit -qm "First"
  git branch feature/login
  git remote add origin git@github.com:example/app.git
  git remote add upstream https://github.com/example-up/app.git
  git config remote.upstream.pushurl git@github.com:example/app.git
  git remote add tokened https://x-access-token:ghp_madeUpToken123@github.com/example/tok.git
  for r in origin upstream; do
    for b in main feature/login dev release; do git update-ref refs/remotes/$r/$b HEAD; done
  done
  git symbolic-ref refs/remotes/upstream/HEAD refs/remotes/upstream/main
  git branch -u upstream/main main
  git branch -u upstream/feature/login feature/login
  ```

- When you are done: `rm -rf ~/perseus-smoke-13`.

## 1. The remote line

1. [ ] Open `~/perseus-smoke-13/app` in GitPerseus. Under REMOTE there are three lines:
   `origin` (with `active`), `upstream` and `tokened`.
2. [ ] Hover `origin`: the tip is `git@github.com:example/app.git`. Hover `upstream`: the
   tip is `https://github.com/example-up/app.git`.
3. [ ] Hover `tokened`: the tip is `https://github.com/example/tok.git`. Neither
   `x-access-token` nor `ghp_madeUpToken123` appears.
4. [ ] Open the menu (`⋯`) of `upstream`. In this order: `Make upstream the active remote`,
   `Rename upstream…`, `Change address…`, `Remove upstream…`. `Remove upstream…` is in the
   danger colour. Press Escape.

## 2. Rename

1. [ ] From the menu of `upstream`, choose `Rename upstream…`. A dialog `Rename the remote
   upstream` opens. Its field holds `upstream` and has the focus.
2. [ ] Press `Rename remote` with the name unchanged. Under the field, in the danger colour:
   `The name is unchanged.` The dialog stays.
3. [ ] Type `origin` and press `Rename remote`. Under the field: `A remote named "origin"
   already exists.`
4. [ ] Type `Upstream` (capital U) and press `Rename remote`. Under the field: `"Upstream"
   differs from "upstream" only in letter case, which Git cannot rename a remote to. Choose
   another name.`
5. [ ] Type `up` and press Enter. The dialog closes. REMOTE shows `up` with `up/dev`,
   `up/feature/login`, `up/main` and `up/release` under it; `upstream` is gone.
6. [ ] Under Local, `main` still shows its counts against its upstream (it now tracks
   `up/main`). Check in Terminal: `git config branch.main.remote` prints `up`.
7. [ ] Open the step list (the undo button's menu, or the palette's `Undo`). The newest step
   is `Rename remote upstream to up`.
8. [ ] Undo it (Cmd+Z). The undo dialog says `Renames up back to upstream.` Confirm. REMOTE
   shows `upstream` again with its four branches, and `git config branch.main.remote`
   prints `upstream`.

## 3. Rename the active remote

1. [ ] Rename `origin` to `web` from its menu. REMOTE shows `web` with `active` (without
   a choice written down, `tokened` would have become the active remote: it comes first by
   name once there is no `origin`).
2. [ ] In Terminal: `git config perseus.activeRemote` prints `web`.
3. [ ] Undo it. `origin` is back and `active`; `git config perseus.activeRemote` prints
   nothing.

## 4. Change address

1. [ ] From the menu of `origin`, choose `Change address…`. A dialog `Change the address of
   origin` opens. Its field holds `git@github.com:example/app.git`. There is no line about a
   push address.
2. [ ] Type `https://gitlab.com/example/app` and press `Change address`. Under the field, in
   the danger colour, a sentence that starts `This address cannot be added:`. The dialog
   stays.
3. [ ] Type `https://github.com/example/app2.git` and press Enter. The dialog closes. Hover
   `origin`: the tip is `https://github.com/example/app2.git`. Its branches are still listed.
4. [ ] The newest step is `Change address of origin`. Undo it: the undo dialog says `Changes
   the address of origin back to git@github.com:example/app.git.` Confirm. The tip is
   `git@github.com:example/app.git` again.
5. [ ] Open `Change address…` of `upstream`. Under the field: `upstream pushes to a different
   address. It is not changed.` Change the address to `https://github.com/example-up/app2`
   and confirm. In Terminal, `git config remote.upstream.pushurl` still prints
   `git@github.com:example/app.git`.
6. [ ] Undo it. `git config remote.upstream.url` prints `https://github.com/example-up/app.git`.

## 5. An address that held a token

1. [ ] Open `Change address…` of `tokened`. The field holds
   `https://github.com/example/tok.git`, with no token. Above the buttons, in the danger
   colour: `The stored address holds a password. Saving removes it, and this cannot be
   undone.` The same dialog for `origin` has no such line.
2. [ ] Change it to `https://github.com/example/tok2.git` and confirm.
3. [ ] The newest step, `Change address of tokened`, cannot be undone, and says why: `The
   old address held a password. It was not kept.` Cmd+Z does nothing to it.
4. [ ] Open the operation log. No entry shows `ghp_madeUpToken123`.

## 6. Remove

1. [ ] From the menu of `upstream`, choose `Remove upstream…`. A dialog `Remove the remote
   upstream?` opens, and Cancel has the focus. It says:
   - `Its 4 branches leave the list. Nothing on the server is touched.`
   - `2 local branches lose their upstream: feature/login, main.`
   There is no line about the active remote. `Remove remote` is in the danger colour.
2. [ ] Press Enter: the dialog closes (Cancel had the focus) and nothing changed.
3. [ ] Open it again and press `Remove remote`. REMOTE no longer lists `upstream` or its
   branches. Under Local, `main` and `feature/login` show no counts.
4. [ ] The newest step is `Remove remote upstream`. Undo it: the undo dialog says it brings
   back the remote with its settings, its 4 branches at the commits they were at, and the
   upstream of 2 local branches. Confirm.
5. [ ] `upstream` is back with its four branches, and `main` shows its counts again. In
   Terminal, `git config --get-regexp '^remote\.upstream\.'` prints `url`, `fetch` and
   `pushurl`, in that order, and `git symbolic-ref refs/remotes/upstream/HEAD` prints
   `refs/remotes/upstream/main`.

## 7. Remove the active remote

1. [ ] Make `upstream` the active remote (its menu). Open `Remove upstream…`: the third
   line reads `origin becomes the active remote.` Remove it. `origin` shows `active`.
2. [ ] Undo it. `upstream` is back and `active`.
3. [ ] Remove `tokened` (its look has no branches: `It has no branches in the list.
   Nothing on the server is touched.`). The step `Remove remote tokened` cannot be undone,
   and says why.
4. [ ] Remove `upstream`, then open `Remove origin…`: the third line reads `No remote is
   left. Push, Pull and Fetch will have nowhere to go.` Press Cancel. Undo the removal of
   `upstream`.

## 8. The palette

1. [ ] Open the palette (Cmd+K) and type `remote`. `Rename a remote…`, `Change a remote's
   address…` and `Remove a remote…` are listed, with `Set the active remote…`.
2. [ ] Choose `Rename a remote…`: the remotes are listed. Choose `origin`: the rename dialog
   opens for `origin`. Press Escape.
3. [ ] Choose `Remove a remote…`, then `upstream`: the removal dialog opens for `upstream`.
   Press Cancel.

## 9. Changed from outside

1. [ ] Open `Remove upstream…` and leave it open. In Terminal: `git update-ref
   refs/remotes/upstream/extra HEAD`. Back in GitPerseus, press `Remove remote`. A notice
   says `The remote changed since you confirmed. Open the dialog again.` and `upstream` is
   still listed.
2. [ ] Open `Rename upstream…` and leave it open. In Terminal: `git remote rename upstream
   elsewhere`. Within a few seconds the dialog closes by itself, and REMOTE lists
   `elsewhere`.

## 10. Connect again (needs a real GitHub sign-in; contacts GitHub)

You need a GitHub account you may sign in with. If GitPerseus was connected before this build,
start at step 1; otherwise start at step 3.

1. [ ] Open Settings. In the GitHub section, under `Connected as LOGIN`, one line reads
   `GitPerseus cannot list your repositories yet.` with `Connect again` beside it.
2. [ ] Press `Connect again`, then Cancel in the dialog. The section still reads
   `Connected as LOGIN` and the line is still there: the old sign-in was kept.
3. [ ] Press `Connect again` (or `Connect to GitHub`) and approve on GitHub. GitHub's page
   names two permissions: adding public SSH keys, and full control of private
   repositories. The dialog closes by itself; the line `GitPerseus cannot list your
   repositories yet.` is gone.
4. [ ] Open `Add remote…` (the plus beside REMOTE). A `Choose from GitHub…` button sits
   beside the address field. Press Cancel.

## 11. Choose from GitHub (needs a real GitHub sign-in with the permission; contacts GitHub)

1. [ ] Open `Add remote…` and press `Choose from GitHub…`. A dialog `Choose a repository`
   opens with `Refresh`, a filter with focus, your repositories most recently pushed first
   (`owner/name`, `private` on the private ones), the line `Repositories of an
   organisation that has not approved GitPerseus are not listed.`, a switch reading `SSH` and
   `Cancel`. Lines appear while the rest are still coming, and typing in the filter works
   at once.
2. [ ] Type part of a repository's name: the list narrows. Press the down arrow twice and
   Enter. The picker closes; the address field holds `git@github.com:OWNER/NAME.git`, the
   line under it reads `OWNER/NAME on GitHub`, and nothing was added: the dialog is still
   open. If the name field was empty and no remote is named `origin`, it now reads
   `origin`.
3. [ ] Press `Choose from GitHub…` again. The list is there at once (no waiting). Switch
   `SSH` to `HTTPS` and double-click a line: the field holds
   `https://github.com/OWNER/NAME.git`. Press Cancel in `Add a remote`.
4. [ ] Open `Change address…` of `tokened`. Press `Choose from GitHub…`: the switch still
   reads `HTTPS`. Pick a line. The field holds its address; the line `The stored address
   holds a password. Saving removes it, and this cannot be undone.` is still shown. Press
   Cancel.
5. [ ] Open `Clone…` and press `Choose from GitHub…`. Pick a line: the address field holds
   its address; nothing is cloned until you choose a folder and press `Clone`. Press
   Cancel.
6. [ ] Open the picker and press `Refresh`: the list empties and comes again.
7. [ ] Turn Wi-Fi off. Press `Refresh`: one sentence, `Could not reach GitHub. Check the
   connection and try again.`, and `Retry`. Turn Wi-Fi on and press `Retry`: the list
   comes back.
8. [ ] Open the operation log: no line mentions GitHub's answer or a token.
9. [ ] In Settings, press `Disconnect`. Open `Add remote…`: no `Choose from GitHub…`.

# Milestone 17 smoke check: push, pull and fetch follow the upstream

This checks, in the real window, that push and pull follow each branch's upstream: the Pull
button and its menu, `Default pull` in Settings, the first push's dialog, `Set upstream…` and
`Remove upstream`, `Fetch NAME`, `Fetch all`, `Delete REMOTE/NAME…`, the drop menu's push, and
the tips that name where each goes. It takes about thirty minutes. Tick each box when you see
what it describes. If something looks different, write down what you saw next to the step.

Each step is one thing to do and one thing to see. No step contacts a server: both remotes are
folders inside the throwaway folder, so every fetch, pull and push stays on this Mac.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see `README.md`).
  Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a
  terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A throwaway folder made by these lines. Copy them into Terminal as they are. They touch
  nothing outside `~/perseus-smoke-17`, and set each repository's own `user.name` and
  `user.email`, so your global Git settings are not used or changed.

  ```sh
  mkdir -p ~/perseus-smoke-17 && cd ~/perseus-smoke-17
  git init -q --bare -b main origin.git && git init -q --bare -b main fork.git
  git init -q -b main seed && cd seed
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  echo one > a.txt && git add a.txt && git commit -qm "First"
  git push -q ../origin.git main && git push -q ../fork.git main:trunk
  git push -q ../origin.git main:old
  cd .. && git clone -q origin.git app && cd app
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  git remote add fork ../fork.git && git fetch -q fork
  git branch feat && git branch dev && git branch --set-upstream-to=main dev
  ```

  `main` tracks `origin/main`; `feat` has no upstream; `dev` tracks the local `main`.
- A second Terminal window in `~/perseus-smoke-17/seed`, for the steps that change a remote
  from outside.
- When you are done: `rm -rf ~/perseus-smoke-17`.

## 1. Tips

1. [ ] Open `~/perseus-smoke-17/app` in GitPerseus. Hover Fetch: `Fetch every remote and remove
   remote branches that are gone from it`.
2. [ ] Hover Pull: `Pull origin/main into main (fast-forward if possible)`.
3. [ ] Hover Push: `Push main to origin/main`.
4. [ ] No tip of Fetch, Pull or Push mentions the active remote or your Git settings.

## 2. The Pull button and its menu

1. [ ] Beside Pull there is a small arrow. VoiceOver (⌘F5) says `Pull options` on it. Turn
   VoiceOver off again.
2. [ ] Press the arrow. A menu opens under it with, in this order: `Fetch all`,
   `Pull (fast-forward if possible) (default)`, `Pull (fast-forward only)`, `Pull (rebase)`.
   There is no entry that changes the default.
3. [ ] Press Escape. The menu closes and the arrow has the focus.
4. [ ] In the second Terminal: `echo two > b.txt && git add b.txt && git commit -qm Second &&
   git push -q ../origin.git main`.
5. [ ] Open the arrow's menu and choose `Pull (fast-forward only)`. The graph shows `Second` on
   `main` and `origin/main` together.
6. [ ] Open the menu again: `(default)` is still on `Pull (fast-forward if possible)`.

## 3. Default pull

1. [ ] Open Settings (⌘,). Under `Default pull` there are three choices with the menu's words;
   `Pull (fast-forward if possible)` is chosen.
2. [ ] Choose `Pull (rebase)`. Close Settings.
3. [ ] Hover Pull: `Pull origin/main into main (rebase)`. Open the arrow's menu: `(default)` is
   now on `Pull (rebase)`.
4. [ ] Quit GitPerseus and start it again. Settings still shows `Pull (rebase)`. Set it back to
   `Pull (fast-forward if possible)`.

## 4. Pull without an upstream

1. [ ] Switch to `feat` (double-click it under LOCAL). Pull is disabled; its tip is `feat has
   no upstream. Set one from its menu.`
2. [ ] Open the arrow's menu: `Fetch all` is enabled; the three pulls are disabled.

## 5. The first push asks where

1. [ ] Still on `feat`, hover Push: `Push feat… (choose where)`.
2. [ ] Press Push. A dialog `Push feat` opens: `Remote` shows `origin` (the active remote),
   and lists `fork` and `origin`; `Branch name` holds `feat` and has the focus.
3. [ ] Press Enter. The dialog closes and the push runs. Under REMOTE, `origin` now has `feat`.
4. [ ] Hover Push again: `Push feat to origin/feat`. Press Push: no dialog; it pushes at once.
5. [ ] Switch to `dev` (it tracks the local `main`). Press Push: the dialog opens. Choose `fork`,
   type `dev-copy`, press Push. `fork` now has `dev-copy`.
6. [ ] Press Push on `dev` again: the dialog opens again (its upstream is still `main`; the
   push did not change it). Press Cancel.

## 6. Set upstream and Remove upstream

1. [ ] Open the menu of `dev` under LOCAL. After `Push dev` come `Set upstream…` and
   `Remove upstream`.
2. [ ] Choose `Set upstream…`. A dialog `Set the upstream of dev` opens with `Remote` =
   `origin` and `Branch` = `dev`. Under the field, one plain line: `origin has no branch dev
   yet. The next push of dev makes it.`
3. [ ] Choose `fork` as Remote and type `dev-copy`. The line goes away. Press Enter. The dialog
   closes. Hover Push with `dev` checked out: `Push dev… (choose where)`, since `dev-copy` is
   another name. Press Push: the dialog says `dev's upstream is fork/dev-copy, a branch with
   another name.` and offers `Use fork/dev-copy`. Press Cancel.
4. [ ] Undo (⌘Z): the upstream of `dev` is `main` again (Push asks where).
5. [ ] Open the palette (⌘K) and type `upstream`: `Set upstream…` and `Remove upstream` are
   listed for the current branch. Choose `Remove upstream`. Pull is now disabled with `dev has
   no upstream. Set one from its menu.` Undo (⌘Z) brings it back.
6. [ ] Open the menu of `feat` (it tracks `origin/feat` since section 5): `Remove upstream` is
   there. In Terminal, in `~/perseus-smoke-17/app`: `git branch solo`. The menu of `solo` has
   `Set upstream…` and no `Remove upstream`.

## 7. Fetch

1. [ ] In the second Terminal: `echo three > c.txt && git add c.txt && git commit -qm Third &&
   git push -q ../fork.git main:trunk`.
2. [ ] Open the menu of `fork` under REMOTE. After `Make fork the active remote` comes
   `Fetch fork`. Choose it. `fork/trunk` moves to `Third`.
3. [ ] In the second Terminal: `git push -q ../origin.git main`. Press the toolbar's Fetch:
   `origin/main` moves too (every remote is fetched).
4. [ ] Make one remote fail: in Terminal, in `~/perseus-smoke-17`, `mv fork.git fork-away.git`.
   Choose `Fetch all` from the Pull arrow's menu. A notice says `Could not fetch fork: …`;
   `origin` was still fetched. `mv fork-away.git fork.git`.

## 8. Delete a remote branch

1. [ ] Open the menu of `old` under `origin`. At its end, in the danger colour:
   `Delete origin/old…`. Choose it.
2. [ ] A dialog asks `Delete old on origin?` and says `This removes the branch on the server
   for everyone. GitPerseus cannot undo it.` Cancel has the focus; the button is `Delete
   origin/old`. Press Enter: the dialog closes and nothing is deleted.
3. [ ] Open it again and press `Delete origin/old`. `old` leaves `origin`'s list. In Terminal:
   `git -C ~/perseus-smoke-17/origin.git branch` no longer lists `old`.
4. [ ] Open the menu of `origin/feat` and choose `Delete origin/feat…`: the dialog also says
   `Your local branch feat tracks it. It is kept.` Press Cancel.

## 9. Drag a branch onto a remote branch

1. [ ] Drag `feat` from LOCAL onto `trunk` under `fork` (or onto the `fork/trunk` pill in the
   graph). The line is marked while the pointer is on it. Release.
2. [ ] The drop menu holds `Push feat to fork/trunk`. Press Escape: nothing ran.
3. [ ] Drag again and choose it. The push is refused (`fork/trunk` has commits `feat` does not);
   the notice offers `Force push…`, and the force confirmation opens by itself. Press Cancel: do
   not force. The upstream of `feat` is still `origin/feat`.

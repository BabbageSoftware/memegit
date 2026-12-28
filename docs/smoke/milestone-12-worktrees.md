# Milestone 12 smoke check: worktrees

This checks Git worktrees in the real window: the WORKTREES section, opening a worktree in
a tab, `New worktree…`, the two removal dialogs, a branch checked out in another worktree,
the worktree pill in the graph, undo of both steps, and the window learning of a worktree
added from outside the app. It takes about forty minutes. Tick each box when you see what
it describes. If something looks different, write down what you saw next to the step.

Each step is one thing to do and one thing to see.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock,
  not from a terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- VoiceOver (Cmd+F5) for section 5, step 7.
- A small repository made for this session, in a folder of its own. Copy these lines into
  Terminal as they are. They set the repository's own `user.name` and `user.email`, so your
  global Git settings are not used or changed. Nothing here touches another repository.

  ```sh
  mkdir -p ~/perseus-smoke-12 && cd ~/perseus-smoke-12
  git init -q -b main app && cd app
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  echo one > a.txt && git add a.txt && git commit -qm "First"
  git branch feature/login
  git branch spare
  git worktree add -q ../app-outside -b outside
  ```

- When you are done: `rm -rf ~/perseus-smoke-12`.

## 1. The section

1. [ ] Open `~/perseus-smoke-12/app` in GitPerseus. The left panel has a fifth section,
   **Worktrees (2)**, after Stashes, with its own drawn icon and a `+` in its heading.
2. [ ] The first line is `app`, then `main`, with the chips `main worktree` and `here`. The second is
   `app-outside`, then `outside`, with no chip.
3. [ ] Hover each line: the tip is the full path (`/Users/…/perseus-smoke-12/app`, then
   `…/app-outside`). The tip of `app`, the main worktree, adds a second line: `The main
   worktree cannot be removed.`
4. [ ] Under Local, `outside` has a small worktree mark after its name. Hover it: the tip
   says `Checked out in the worktree at /Users/…/app-outside`.
5. [ ] Type `outs` in the filter: Worktrees (1) keeps `app-outside`. Type `main`: it
   keeps `app` (by its branch). Clear the filter.
6. [ ] Click `app-outside` once: nothing happens (the graph does not move, nothing is
   selected).

## 2. Opening a worktree in a tab

1. [ ] Double-click `app-outside`: a new tab opens for it and becomes the active tab. Its
   own WORKTREES section shows `app-outside` with `here`, and `app` without it.
2. [ ] Go back to the `app` tab. Double-click `app-outside` again: no new tab; the
   existing `app-outside` tab becomes active.
3. [ ] In the `app` tab, open the menu (`⋯`) of `app`: only `Open in a tab`, disabled,
   with the reason `This tab shows this worktree.` No `Remove worktree…`. In the
   `app-outside` tab, the menu of `app-outside`: only `Remove worktree…`, disabled, with
   the reason `This tab shows this worktree. Remove it from another tab.`
4. [ ] In the `app-outside` tab, open the menu of `app` (the main worktree): only
   `Open in a tab`. No `Remove worktree…`.
5. [ ] In the `app` tab, open the menu of `outside` under Local: `Switch to outside` is
   disabled with the reason `Checked out in the worktree at …/app-outside`; there is
   `Open its worktree`; `Rename outside…` is enabled. There is no `Open outside in a new
   worktree…`.
6. [ ] Double-click `outside` under Local: the `app-outside` tab becomes active; HEAD in
   `app` did not change.
7. [ ] In the `app-outside` tab, the line `app` shows the chip `main worktree`; its tip
   adds `The main worktree cannot be removed.` Its menu has no `Remove worktree…`.

## 3. New worktree

1. [ ] In the `app` tab, press the `+` in the Worktrees heading. The `New worktree`
   dialog opens with `A new branch` chosen and the focus in `Branch name`.
2. [ ] Type `fix/typo`: `Folder` reads `/Users/…/perseus-smoke-12/app-fix-typo`.
   `Starts from` reads `main (current)`.
3. [ ] Change `Folder` to `/Users/…/perseus-smoke-12/app/inner`: under it, `Choose a
   folder outside the repository.`, and `Add worktree` is disabled.
4. [ ] Press `Choose…`: the macOS folder picker, titled `Choose the New Worktree's
   Folder`, opens. Pick `~/perseus-smoke-12` and press Open: `Folder` reads that path.
   That folder is not empty: press `Add worktree`. Under `Folder`: `… exists and is not
   empty.` The dialog stays open.
5. [ ] Type `feature/login` as the branch name: under it, `A branch named feature/login
   exists.`
6. [ ] Set the name back to `fix/typo` and `Folder` back to
   `/Users/…/perseus-smoke-12/app-fix-typo`. Press `Add worktree`: the dialog closes and a
   tab for `app-fix-typo` opens and is active. In Finder the folder exists with `a.txt`.
7. [ ] In the `app` tab, the section reads **Worktrees (3)**, and `fix/typo` under Local
   has the worktree mark.
8. [ ] Open the menu of `spare` under Local: `Open spare in a new worktree…`. Choose it:
   the dialog opens with `An existing branch` chosen and `spare` selected; the list holds
   only branches checked out nowhere (`feature/login`, `spare`). Press Cancel.
9. [ ] Press Cmd+K and type `worktree`: `New worktree…` is a row. Run it: the same
   dialog opens. Press Escape.
10. [ ] Press Cmd+Z in the `app` tab and confirm: the `app-fix-typo` worktree and its
    branch `fix/typo` are gone (the step created the branch). Undo does not close its tab:
    it shows the repository as gone. Close it.

## 4. The graph

1. [ ] In the `app` tab, the commit `First` has a pill for `app-outside`: an outline
   with a small folder mark, then `app-outside`. No new colour.
2. [ ] Narrow the branch column until the row shows `+N`: the worktree pill is counted.
   Hover the row: the card lists `Worktree at /Users/…/app-outside, on outside`.
3. [ ] Right-click the worktree pill: its menu, `Open in a tab` and `Remove worktree…`.
   Press Escape.
4. [ ] Double-click the worktree pill: the `app-outside` tab becomes active.
5. [ ] Press on the worktree pill and drag: the commit is dragged, not the pill.

## 5. Removing a worktree

1. [ ] In Terminal: `cd ~/perseus-smoke-12/app-outside && echo two > a.txt && echo new >
   b.txt && git commit -qam "Only here" && echo three > a.txt`.
2. [ ] In the `app` tab, open the menu of `app-outside` and choose `Remove worktree…`.
   The dialog reads `Remove the worktree app-outside?`, `The folder /Users/…/app-outside
   is deleted, with everything in it.`, `The branch outside is deleted.` with `Delete the branch too` ticked,
   `1 file in it has changes that are not committed. It is lost.` and `1 commit on outside
   is on no other branch. It will no longer be on any branch.`
3. [ ] The focus is on Cancel. Pressing Enter cancels; nothing was removed.
4. [ ] Open it again. The danger button reads `Remove and discard 1 file`. Untick
   `Delete the branch too`: the line reads `The branch outside is kept.` and the commit
   line goes away.
5. [ ] Tick it again. In Terminal: `echo four > c.txt` (one more changed file). Press the
   danger button: nothing is removed; a notice says `The worktree changed since you
   confirmed. Open the dialog again.`
6. [ ] Open the dialog again (`2 files …`). Press `Remove and discard 2 files`: the
   `app-outside` tab closes, the folder is gone in Finder, `outside` is gone from Local,
   and Worktrees reads (1).
7. [ ] With VoiceOver on, open the removal dialog of a worktree with changes (repeat steps
   3.6 and 5.1 for a new one first, then remove it after this step):
   the title and the loss lines are read; the list `What is lost` is reachable with
   VO+arrow keys.
8. [ ] Press Cmd+Z and confirm in the `app` tab after step 6: the plan says `Brings back
   the branch outside at …, with its settings.`, `Adds the worktree at …/app-outside
   again.`, `Files that were not committed in it do not come back.` After it runs, the
   worktree and `outside` are back, at `Only here`, with no `c.txt`.

## 6. Deleting a branch checked out in a worktree

1. [ ] Open the menu of `outside` under Local and choose `Delete outside`. The dialog
   reads `Delete the branch outside?` and `outside is checked out in the worktree at
   /Users/…/app-outside. That worktree is removed too.` and `The folder /Users/…/app-outside
   is deleted, with everything in it.` There is no tick box. The button
   reads `Delete branch and worktree`.
2. [ ] Press Cancel. In the `app-outside` tab, open the menu of `main` under Local:
   `Delete main` is disabled with `main is checked out in the main worktree at
   /Users/…/app. Switch that worktree to another branch first.`

## 7. A locked or missing worktree, and changes from outside

1. [ ] In Terminal: `cd ~/perseus-smoke-12/app && git worktree lock ../app-outside`.
   Within a second the line gets the chip `locked`, without a refresh.
2. [ ] Its `Remove worktree…` is disabled with `app-outside is locked. Unlock it with git
   worktree unlock, then remove it.`
3. [ ] `git worktree unlock ../app-outside && mv ../app-outside ../gone`: the line gets
   the chip `missing`. `Open in a tab` is disabled. `Remove worktree…` says `The folder …
   is gone already; nothing is deleted from disk.`; removing it works.
4. [ ] `git worktree add -q ../app-late spare`: within a second `app-late` appears in the
   section and `spare` gets the worktree mark.

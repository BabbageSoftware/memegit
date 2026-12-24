# Milestone 16 smoke check: the left panel's nesting, folders and worktrees

This checks what only the real window shows of the left panel's new shape: remote branches
nested under their remote, branches grouped into folders, and the worktree lines with their
icons and highlight. It takes about twenty-five minutes. Tick each box when you see what it
describes. If something looks different, write down what you saw next to the step.

You need:

- memegit built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/memegit.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- macOS VoiceOver (Cmd+F5 turns it on and off) for the steps that check what is said.
- Two bare repositories to act as remotes, a clone with branches in folders, and a second
  worktree, made in a terminal:

  ```sh
  mkdir -p ~/pn-smoke && cd ~/pn-smoke
  git init -q --bare -b main remote.git
  git init -q --bare -b main fork.git
  git clone -q remote.git work
  cd work
  git commit -q --allow-empty -m base
  for b in features/login features/search release/2026/q1 release/2026/q2 hotfix-1 sdd/mem-probe; do
    git branch "$b"
  done
  git push -q origin main features/login features/search release/2026/q1 release/2026/q2 hotfix-1
  git remote add fork ../fork.git
  git push -q fork main
  git branch -q old-stray && git update-ref refs/remotes/upstream-old/main HEAD
  git worktree add -q -b sdd/a-branch-with-a-very-long-name-indeed ../work-a-much-longer-worktree-name
  cd ..
  ```

  `work` is opened in memegit, with `main` checked out. It has two remotes, `origin` (six
  branches) and `fork` (one), a remote branch of no configured remote (`upstream-old/main`),
  and a second worktree, `work-a-much-longer-worktree-name`.

## 1. Remote branches nest under their remote

- [ ] Open `~/pn-smoke/work`. Under `REMOTE` the line `origin` starts with a fold arrow (▾)
  and its server's icon, and ends with `active` and then `6`. `fork` has its arrow and `1`.
- [ ] Under `origin` its branches are indented one step and read without `origin/` in front,
  in this order: the folder `features`, `hotfix-1`, `main`, the folder `release` (part 3).
- [ ] Point at `main` under `origin`: its tip starts with `origin/main`. Open its menu (`⋯`):
  the menu is about `origin/main`. Double-click it: the switch is about `origin/main`.
- [ ] Click the arrow of `origin`: its branches fold away and the arrow points right; the
  count `6` stays. Click it again: they come back.
- [ ] Press Tab until the focus is on the arrow of `origin`. Press Left: it folds. Press
  Right: it opens. Right-click the `origin` line: its menu is as before. Double-click its
  name: as before.
- [ ] In a terminal: `git -C ~/pn-smoke/work remote add empty ../remote.git`. Back in
  memegit, the line `empty` says `no branches yet` and has no arrow and no number. Remove it
  again: `git -C ~/pn-smoke/work remote remove empty`.
- [ ] `upstream-old/main` stands after the last remote, flat, with its full name.
- [ ] Type `mai` in the filter field: under `origin` and `fork` their `main` lines show
  `main`, without the remote's name, and every remote is open. Empty the field: the folds of
  before come back.

## 2. Worktrees

- [ ] Under `WORKTREES` the first line starts with a house icon and reads `work`, then
  `main`. There is no `main worktree` chip and no `here` chip on any line.
- [ ] The line `work` has the accent tint and a thin accent bar on its left edge, exactly as
  `main` has under `LOCAL`. The line `work-a-much-longer-worktree-name` starts with the
  worktree icon (a folder with a branch) and has no tint and no bar.
- [ ] Point at `work`: its tip is its full path, then `The main worktree cannot be removed.`
  Point at the other one: its tip is its path alone.
- [ ] Drag the panel's edge to make it narrow, slowly. The branch name
  `sdd/a-branch-with-a-very-long-name-indeed` is cut (it ends in `…`) and shrinks to nothing
  before `work-a-much-longer-worktree-name` loses a single letter. Only then is the worktree's
  name cut. The icon never shrinks. Drag the edge back.
- [ ] Double-click `work-a-much-longer-worktree-name`: it opens in a new tab. In that tab,
  under `WORKTREES`, that line now has the tint and the bar, and `work` (still with its house
  icon) has neither.
- [ ] In the first tab, in a terminal: `git -C ~/pn-smoke/work worktree lock
  ../work-a-much-longer-worktree-name`. Its line shows the chip `locked` at the line's end.
  In the second tab (where that worktree is the one shown, on the tint) the chip and the
  branch name read clearly, not faint. Unlock it: `git -C ~/pn-smoke/work worktree unlock
  ../work-a-much-longer-worktree-name`.
- [ ] Turn on VoiceOver. In the first tab move to the line `work`: it is read as `work, main
  worktree, shown in this window`, then `main`. Move to the other line: its name is read with
  no ending. In the second tab, the other line is read `work-a-much-longer-worktree-name,
  shown in this window` and `work` is read `work, main worktree`. Turn VoiceOver off.

## 3. Folders

- [ ] Under `LOCAL`: `features` is a folder line (arrow, name, `2` at the end), with `login`
  and `search` indented one step under it. `release` is a folder (`2`) holding `2026/q1` and
  `2026/q2` on one level, the level `2026` kept joined. `sdd` is a folder of two
  (`a-branch-with-a-very-long-name-indeed`, `mem-probe`). The order is `features`,
  `hotfix-1`, `main`, `old-stray`, `release`, `sdd`: each folder stands where its name sorts.
- [ ] Point at `login`: its tip starts with `features/login`. Open its menu: it is about
  `features/login`. Drag `login` onto `main`: the drop menu is about `features/login`. Press
  Escape.
- [ ] Click the folder `features`: `login` and `search` fold away, the arrow points right,
  and the `2` stays. Click it again: they are back. Press Tab to it and press Enter, then
  Space, then Left, then Right: it folds, opens, folds, opens.
- [ ] Right-click the folder `features`: no menu opens. Double-click it: nothing is switched.
  Press on it and drag: nothing is dragged. Drag `main` over the folder: it is not marked as
  a drop target.
- [ ] Fold `features`. Drag `hotfix-1` slowly down the list, over the lines below the folder:
  the line marked is always the one under the pointer. While still dragging, press Tab to the
  folder and press Right so it opens; move the pointer a little: the mark is on the line now
  under the pointer. Press Escape.
- [ ] Switch to `features/login` (double-click `login`). Fold `features`: the folder line now
  has the tint and the bar and its name is in bold. Open it: the tint and the bar move to
  `login`. With VoiceOver, the folded folder is read `features, folder, 2 branches, holds the
  current branch`. Switch back to `main`.
- [ ] Under `origin`, the folder `release` folds on its own: folding it does not fold
  `release` under `LOCAL`.
- [ ] Make `main` a priority branch (its menu, `Make main a priority branch`). It stands
  first with its number, flat, outside every folder.
- [ ] Fold `features`, switch to another tab and back: `features` is still folded. Fold the
  `TAGS` section too. Quit and start memegit again: `TAGS` and `features` both start open
  (neither a section's fold nor a folder's is kept across a restart).
- [ ] Fold `features`. In a terminal: `git -C ~/pn-smoke/work branch -D features/search`.
  The folder is gone (`login` stands alone as `features/login`). Recreate it:
  `git -C ~/pn-smoke/work branch features/search`. The folder is back, open.
- [ ] Type `log` in the filter field: `features/login` is a flat line with its full name, with
  no folder. Empty the field: the folders and their folds come back.

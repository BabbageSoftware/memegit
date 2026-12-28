# Milestone 16 smoke check: the left panel's nesting, folders and worktrees

This checks what only the real window shows of the left panel's new shape: remote branches
nested under their remote, branches grouped into folders, and the worktree lines with their
icons and highlight. It takes about twenty-five minutes. Tick each box when you see what it
describes. If something looks different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- macOS VoiceOver (Cmd+F5 turns it on and off) for the steps that check what is said.
- The theme is switched in Settings (press Cmd+K, type `Settings`, press Enter): under
  `Theme` choose `Light` or `Dark`. The steps that check contrast say which.
- A window tall enough that the whole of `LOCAL` is in view (part 3's Tab step needs it).
- Tab on buttons: macOS moves the focus with Tab only between text fields unless Keyboard
  navigation is on (System Settings → Keyboard → `Keyboard navigation`); turn it on for the
  Tab steps. A click does not put the focus on a button in the window: to put the focus in
  the panel, click in its `Filter` field and press Tab (the focus goes to the `LOCAL`
  heading).
- Two bare repositories to act as remotes, a clone with branches in folders, and a second
  worktree, made in a terminal:

  ```sh
  rm -rf ~/pn-smoke && mkdir ~/pn-smoke && cd ~/pn-smoke
  git init -q --bare -b main remote.git
  git init -q --bare -b main fork.git
  git clone -q remote.git work
  cd work
  git config user.name "Smoke Test" && git config user.email "smoke@example.com"
  git commit -q --allow-empty -m base
  for b in features/login features/search release/2026/q1 release/hotfix hotfix-1 \
           sdd/mem-probe fix-1 fix/a team/api team/ui/menu team/ui/panel; do
    git branch "$b"
  done
  git push -q origin main features/login features/search release/2026/q1 release/hotfix hotfix-1
  git remote add fork ../fork.git
  git push -q fork main
  git branch -q old-stray && git update-ref refs/remotes/upstream-old/main HEAD
  git worktree add -q -b sdd/a-branch-with-a-very-long-name-indeed ../work-a-much-longer-worktree-name
  cd ..
  ```

  The name and e-mail are set in `work` only, not in your global Git settings.
  `work` is opened in GitPerseus, with `main` checked out. It has two remotes, `origin` (six
  branches) and `fork` (one), a remote branch of no configured remote (`upstream-old/main`),
  and a second worktree, `work-a-much-longer-worktree-name`.

## 1. Remote branches nest under their remote

- [ ] Open `~/pn-smoke/work`. Under `REMOTE` the line `origin` starts with a fold arrow (▾)
  and its server's icon, and ends with `active` and then `6`. `fork` has its arrow and `1`.
- [ ] Look closely at the arrow of `origin` (zoom with the macOS accessibility zoom if
  needed). It is drawn whole, wholly inside the line: no part of it is cut by, or touches,
  the panel's left edge. It stands in the same column as the arrow of `fork`, and its left
  edge lines up with the arrows of the folders under `LOCAL` (`features`, part 3). Click the
  arrow itself, not the name: the remote folds. Click it again: it opens.
- [ ] Under `origin` its branches are indented one step and read without `origin/` in front,
  in this order: the folder `features`, `hotfix-1`, `main`, the folder `release` (part 3).
- [ ] Point at `main` under `origin`: its tip starts with `origin/main`. Open its menu (`⋯`):
  the menu is about `origin/main`; press Escape. Double-click `hotfix-1` under `origin`:
  GitPerseus switches to the local `hotfix-1` (the branch for `origin/hotfix-1`), and the
  current-branch mark moves to `hotfix-1` under `LOCAL`. Double-click `main` under `LOCAL` to
  switch back.
- [ ] Click the arrow of `origin`: its branches fold away and the arrow points right; the
  count `6` stays. Click it again: they come back.
- [ ] Click in the panel's `Filter` field, then press Tab until the focus is on the arrow of
  `origin`. Press Left: it folds. Press
  Right: it opens. Right-click the `origin` line: its menu is as before. Double-click its
  name: as before.
- [ ] In a terminal: `git -C ~/pn-smoke/work remote add empty ../remote.git`. Back in
  GitPerseus, the line `empty` says `no branches yet` and has no arrow and no number. Remove it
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
- [ ] Contrast on the tint, in both themes. Go to the second tab (where
  `work-a-much-longer-worktree-name` is the one shown, on the tint). In Settings choose
  `Light`. On that line the name, the branch name, the chip `locked` and the `⋯` button are
  all dark text, as dark as the names on lines without the tint; none is faint grey. Choose
  `Dark`: the same, in light text. (To measure: macOS Digital Color Meter gives the text's
  and the tint's colours; any contrast checker must give at least 4.5:1.) Choose the theme
  you had again. Unlock it: `git -C ~/pn-smoke/work worktree unlock
  ../work-a-much-longer-worktree-name`.
- [ ] Turn on VoiceOver. In the first tab move to the line `work`: what VoiceOver says contains
  `work, main worktree, shown in this window`, then `main`. Move to the other line: what it
  says contains its name with no ending. In the second tab, what it says for the other line
  contains `work-a-much-longer-worktree-name, shown in this window`, and for `work` it
  contains `work, main worktree`. Turn VoiceOver off.

## 3. Folders

- [ ] Under `LOCAL`: `features` is a folder line (arrow, name, `2` at the end), with `login`
  and `search` indented one step under it.
- [ ] `release` is a folder (`2`) holding `2026/q1` and `hotfix`, one step in: the level
  `2026` is kept joined, because only one branch continues it.
- [ ] `team` is a folder (`3`) holding `api` and the folder `ui` (`2`), one step in; `ui`
  holds `menu` and `panel`, two steps in.
- [ ] `sdd` is a folder of two (`a-branch-with-a-very-long-name-indeed`, `mem-probe`).
- [ ] The order under `LOCAL` is `features`, `fix-1`, `fix/a`, `hotfix-1`, `main`,
  `old-stray`, `release`, `sdd`, `team`: each folder stands where its name sorts.
  `fix/a` is alone under its prefix, so it is a plain line with its full name. It stands
  after `fix-1`, sorted by its full name, not before it as the prefix `fix` would.
- [ ] Point at `login`: its tip starts with `features/login`. Open its menu: it is about
  `features/login`. Drag `login` onto `main`: the drop menu is about `features/login`. Press
  Escape.
- [ ] Click the folder `features`: `login` and `search` fold away, the arrow points right,
  and the `2` stays. Click it again: they are back. Press Tab to it and press Enter, then
  Space, then Left, then Right: it folds, opens, folds, opens.
- [ ] Tab order follows the drawing. Fold `release` under `LOCAL` and `ui` (under `team`);
  leave `features`, `sdd` and `team` open. Click in the panel's `Filter` field and press Tab:
  the focus is on the `LOCAL` heading. Press Tab again and again. The focus goes, in this order: `features`;
  `login`, its `⋯`; `search`, its `⋯`; `fix-1`, its `⋯`; `fix/a`, its `⋯`; `hotfix-1`, its `⋯`;
  `main`, its `⋯`; `old-stray`, its `⋯`; `release` (folded: nothing inside it is reached);
  `sdd`; `a-branch-with-a-very-long-name-indeed`, its `⋯`; `mem-probe`, its `⋯`; `team`;
  `api`, its `⋯`; `ui` (folded: `menu` and `panel` are not reached); then the `REMOTE`
  heading. Press Shift+Tab: the same order backwards. Open `release` (under `LOCAL`) and `ui` again.
- [ ] Right-click the folder `features`: no menu opens. Double-click it: nothing is switched.
  Press on it and drag: nothing is dragged. Drag `main` over the folder: it is not marked as
  a drop target.
- [ ] Fold `features`. Drag `hotfix-1` slowly down the list, over the lines below the folder:
  the line marked is always the one under the pointer. Press Escape. Open `features`.
- [ ] Switch to `features/login` (double-click `login`). Fold `features`: the folder line now
  has the tint and the bar and its name is in bold. With VoiceOver, what it says for the folded
  folder contains `features, folder, 2 branches, holds the current branch`.
- [ ] Contrast on the tint, in both themes. With `features` still folded, in Settings choose
  `Light`. On the folder's line the arrow, the name `features` and the count `2` are all
  dark text, as dark as the names on lines without the tint; the count is not faint grey.
  Choose `Dark`: the same, in light text. (To measure: Digital Color Meter and a contrast
  checker, at least 4.5:1.) Choose the theme you had again.
- [ ] Open `features`: the tint and the bar move to `login`. Switch back to `main`.
- [ ] Under `origin`, the folder `release` folds on its own: folding it does not fold
  `release` under `LOCAL`.
- [ ] Make `main` a priority branch (its menu, `Make main a priority branch`). It stands
  first with its number, flat, outside every folder.
- [ ] Fold `features`, switch to another tab and back: `features` is still folded. Fold the
  `TAGS` section too. Quit and start GitPerseus again: `TAGS` and `features` both start open
  (neither a section's fold nor a folder's is kept across a restart).
- [ ] Fold `features`. In a terminal: `git -C ~/pn-smoke/work branch -D features/search`.
  The folder is gone (`login` stands alone as `features/login`). Recreate it:
  `git -C ~/pn-smoke/work branch features/search`. The folder is back, open.
- [ ] Type `log` in the filter field: `features/login` is a flat line with its full name, with
  no folder. Empty the field: the folders and their folds come back.

When done: `rm -rf ~/pn-smoke`.

# Milestone 16 smoke check: the working row steps aside

This checks what only the real window shows of Part 4 of
`docs/superpowers/specs/2026-12-24-panel-nesting-and-origin-pills-design.md`: the
`Working changes` row pinned above the graph is there only while it has something to say,
the selection moves to HEAD's commit at four moments and no others, nothing moves under a
menu, and `Amend last commit…` is on the menu of the commit HEAD points at. It takes about
twenty-five minutes. Tick each box when you see what it describes. If something looks
different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- VoiceOver (Cmd+F5) for section 5.
- Two small repositories made for this session. Copy these lines into Terminal as they
  are. They set the repositories' own `user.name` and `user.email`, so your global Git
  settings are not used or changed.

  ```sh
  rm -rf /tmp/mg16-row && mkdir -p /tmp/mg16-row && cd /tmp/mg16-row
  git init -q -b main clean && cd clean
  git config user.name "Smoke Test" && git config user.email "smoke@example.com"
  for i in 1 2 3; do echo "$i" > f.txt && git add f.txt && git commit -qm "commit $i"; done
  git switch -qc feature && echo f > g.txt && git add g.txt && git commit -qm "feature work" && git switch -q main
  cd .. && git init -q -b main empty
  ```

## 1. When the row is there

- [ ] Open `/tmp/mg16-row/clean`. Once the window has read the repository, there is no
      `Working changes` row above the graph: the graph's first row sits right under the
      heading line (`BRANCH / TAG`, `GRAPH`, …). HEAD's commit (the row with the `main` pill,
      `commit 3`) is selected and its details are on the right. The graph did not scroll.
- [ ] In Terminal: `echo x >> /tmp/mg16-row/clean/f.txt`. Within a second the row comes in
      (`Working changes  1 changed`) and the graph moves down by one row, once. HEAD's commit
      (the row with the `main` pill) stays selected.
- [ ] In Terminal: `git -C /tmp/mg16-row/clean checkout -- f.txt`. The row goes and HEAD's
      commit (the row with the `main` pill) is still selected.
- [ ] Click `← Working changes` above the details (or press Cmd+K, `Commit…`). The row is
      back, pressed, reading `No changes`, and the right side shows the working changes.
      Click any commit in the graph: the row goes.
- [ ] Open `/tmp/mg16-row/empty` (a repository with no commits). The row is there with
      `No changes`, and the working changes are on the right. Nothing is selected.

## 2. The selection moves by itself only at four moments

- [ ] In `clean`, click `← Working changes`. In Terminal: `echo y > /tmp/mg16-row/clean/h.txt`.
      The row reads `1 untracked`; the working changes stay on the right.
- [ ] In Terminal: `rm /tmp/mg16-row/clean/h.txt`. The selection moves to HEAD's commit (the
      row with the `main` pill; its details on the right) and the row goes. The graph did not
      scroll.
- [ ] Click `← Working changes`. Tick `Amend last commit` in the commit box: the summary
      fills with `commit 3`. Change it to `commit three` and press `Amend`. The new HEAD
      commit (`commit three`) becomes the selection and the row goes.
- [ ] In Terminal: `echo 4 > /tmp/mg16-row/clean/f.txt`. In the commit box, stage `f.txt` and
      commit it with the message `commit 4`. The tree is clean afterwards: `commit 4` (now the
      row with the `main` pill) is selected and the row goes.
- [ ] In Terminal: `cd /tmp/mg16-row/clean && git checkout -q --detach HEAD~1`, then close
      the tab and open the repository again. The detached commit is selected, and the row is
      not shown. Put it back: `git checkout -q main`.
- [ ] Start a merge that stops: in Terminal,
      `cd /tmp/mg16-row/clean && git switch -qc side HEAD~1 && echo side > f.txt && git commit -qam side && git switch -q main && echo main > f.txt && git commit -qam "main side" && git merge --no-edit side`
      (both sides change `f.txt`, so it stops with a conflict). The row shows `Merge in progress · 1 conflicted`, and the
      selection does not move while the merge is in progress. `git merge --abort` ends it:
      the tree is clean again, HEAD's commit is selected if nothing was, and the row goes.
- [ ] Click HEAD's commit (the row with the `main` pill, `main side`) so it is selected, the
      tree clean. In Terminal: `git -C /tmp/mg16-row/clean reset -q --hard HEAD~1`. The row
      does not appear; the commit `main` now points at (`commit 4`, the row with the `main`
      pill) is selected, its details on the right.
- [ ] With `commit 4` selected, in Terminal:
      `cd /tmp/mg16-row/clean && echo w >> f.txt && git reset -q --soft HEAD~1`. The row is
      shown (`1 staged · 1 changed`), no commit is selected, and the working changes are on
      the right. Put it back: `git reset -q --hard ORIG_HEAD`.

## 3. Nothing moves under a menu, a hover or a focused entry

- [ ] With the row not shown, hover over graph rows and over the heading line: the row
      never appears.
- [ ] Right-click `commit 2` in the graph and move through its entries with the arrow keys.
      The row does not appear. On `Cherry-pick …` and `Revert …`, the sentence of what would
      happen is shown in the heading line, over the column titles, in the accent colour, cut
      with `…` when the window is narrow; the heading line's height does not change. Escape:
      the sentence goes and the column titles are back.
- [ ] With that menu open, in Terminal: `echo z >> /tmp/mg16-row/clean/f.txt`. The row does
      not appear while the menu is open. Press Escape: the row comes in, once.
- [ ] Run in Terminal, to flip the status many times:
      `cd /tmp/mg16-row/clean && for i in $(seq 20); do echo $i >> f.txt; sleep 0.2; git checkout -- f.txt; sleep 0.2; done`
      while a commit's menu is open and you do nothing. The layout does not move under the
      menu. Close it once the loop has ended: the row lands once (gone, the tree is clean),
      and the selection is on HEAD's commit.

## 4. A drag, the keyboard and Amend from the commit menu

- [ ] With the row not shown, drag `feature` from the left panel toward the graph. As the
      drag starts, the row comes in (`Drop feature here to choose what to do with main`) and
      the graph moves down one row, once. Drop it on the row: the drop menu opens there and
      the row stays while it is open. Press Escape: the row goes.
- [ ] With the row not shown, click the graph's first row (whichever commit it is) and press
      Up: nothing changes; the focus and the selection stay on that row. Make a file change
      so the row is shown, click the graph's first row again and press Up: the row gets the
      focus and is pressed.
- [ ] Right-click the commit HEAD points at (`main`'s tip). The menu starts with
      `Amend last commit…`. Right-click any other commit: it does not have it.
- [ ] Choose `Amend last commit…` from HEAD's commit's menu. The right side shows the
      working changes with `Amend last commit` ticked and the summary filled with the last
      commit's message; the row is there.
- [ ] Press Cmd+K and type `amend`: there is exactly one `Amend last commit…`, whether or
      not HEAD's commit is selected.

## 5. VoiceOver

- [ ] With the row not shown, open a commit's menu and move onto `Cherry-pick …`: VoiceOver
      says the sentence (from the polite live region) though the row is not on screen.
- [ ] With the row shown, VoiceOver names it `Working changes: …` as before, and reads
      `Amend last commit…` as a menu item on HEAD's commit's menu.

When done: `rm -rf /tmp/mg16-row`.

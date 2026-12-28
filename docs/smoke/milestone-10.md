# Milestone 10 smoke check: the working row, the ghost and dragging onto the row

This checks what only the real window shows of the row pinned above the graph, of the
ghost (what a merge, rebase, cherry-pick, revert or reset would do, shown before it is
chosen) and of dragging a branch, tag or commit onto the row: the row's words, its keys,
each kind of ghost with its sentence and marks, VoiceOver, every kind of drag, the presses
that must stay clicks, a drag while the graph is replaced, the dark theme, the smallest
window and the four launch gates. It takes about an hour. Tick each box when you see what
it describes. If something looks different, write down what you saw next to the step.

Each step is one thing to do and one thing to see. Nobody has seen this feature in a real
window before this check, so write down anything that looks wrong, even if the step does
not ask about it.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- The large fixture for sections 6 and 10: in the project folder, `npm run fixtures` (it
  builds `target/fixtures/history`, 100,000 commits). Do not change anything in it.
- A mouse with a wheel for section 6, step 15. Without one, write "no mouse" next to it.
- VoiceOver (Cmd+F5) for section 4.
- Scroll bars that are always shown, for section 6: in **System Settings → Appearance**,
  set **Show scroll bars** to **Always**. Write down what it was, to put it back at the end.
- A small repository made for this session, with a bare `origin` and a second clone that
  has pushed a branch `ghost` has not fetched yet. Copy these lines into Terminal as they
  are. They set the repositories' own `user.name`, `user.email` and merge settings, so
  your global Git settings are not used or changed.

  ```sh
  mkdir -p ~/Desktop/perseus-smoke-10 && cd ~/Desktop/perseus-smoke-10

  git init -q --bare -b main origin.git
  git init -q -b main ghost && cd ghost
  git config user.name "Smoke Me" && git config user.email me@example.com
  git config merge.ff true && git config merge.verifySignatures false
  git remote add origin ../origin.git
  echo one > a.txt && git add a.txt && git commit -qm "Start"
  git commit -q --allow-empty -m "Base"
  git branch old
  git switch -q -c side
  git commit -q --allow-empty -m "Side 1"
  git commit -q --allow-empty -m "Side 2"
  git tag v-side
  git switch -q -c clash old
  echo clash > a.txt && git commit -qam "Clash"
  git switch -q main
  echo main > a.txt && git commit -qam "Main 1"
  git commit -q --allow-empty -m "Main 2"
  git commit -q --allow-empty -m "Main 3"
  git switch -q -c ahead
  git commit -q --allow-empty -m "Ahead 1"
  git commit -q --allow-empty -m "Ahead 2"
  git switch -q main
  git push -q -u origin main
  cd ..

  git clone -q origin.git elsewhere && cd elsewhere
  git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Ann elsewhere"
  git push -q origin HEAD:fresh
  cd ..
  ```

  In `ghost`, `main` is checked out at Main 3. `ahead` is main plus two commits. `side`
  (and the tag `v-side` on its last commit) split from main at Base. `old` is at Base,
  which main contains. `clash` changes `a.txt` as Main 1 does, so merging it stops on a
  conflict. Keep a Terminal open in `~/Desktop/perseus-smoke-10/ghost` for the `git`
  commands below.

Words used below: the **working row** is the row just above the graph's first commit,
starting with a small ring and `Working changes`. A **pill** is a reference label drawn in
the graph before a commit's summary (`HEAD`, `main`, `origin/main`, `v-side`, …). The
**accent colour** is the colour of the selected scope chip.

## 1. The working row's words

Open `ghost` in GitPerseus. Leave the graph at **All**.

1. [ ] Look at the working row: it reads `Working changes` and, in a muted colour,
   `No changes`. Its ring stands right above the dots of the graph's first column.
2. [ ] Compare the working row's height with a commit row's height: they are the same
   (24 px).
3. [ ] In Terminal run
   `echo b > b.txt && git add b.txt && echo more >> a.txt && echo n > new.txt && mkdir newdir && echo n > newdir/f.txt`.
   Within a second the row reads `1 staged · 1 changed · 2 untracked` (the folder
   `newdir` counts once).
4. [ ] In Terminal run `git reset -q --hard && git clean -qfd`. The row reads `No changes`
   again.
5. [ ] In Terminal run `git merge clash` (it stops: "CONFLICT … a.txt"). The row reads
   `Merge in progress · 1 conflicted`.
6. [ ] In Terminal run `git merge --abort`. The row reads `No changes`.

## 2. Choosing the row, and its keys

1. [ ] Click the commit row Main 2 in the graph. The right pane shows Main 2's details,
   and the working row is no longer tinted.
2. [ ] Click the working row. The right pane shows the working changes, and the working
   row has the selection tint.
3. [ ] Click Main 2 again, then click **← Working changes** at the top of the right pane.
   The right pane shows the working changes, and the working row has the selection tint.
4. [ ] Click the first commit row of the graph (the topmost one), then press **Up**. The
   focus ring is on the working row, it has the selection tint, and the right pane shows
   the working changes.
5. [ ] With the focus still on the working row, press **Down**. The focus ring is on the
   graph. Press **Down** again: the first commit row in view is selected.
6. [ ] Click the working row: the click gives it the focus. Press **Shift+Tab** once: the
   focus leaves the row upwards (the search field or a chip has it). Press **Tab** once:
   the focus ring is on the working row again. Press **Tab** once more: the focus ring is
   on the graph.
7. [ ] Make the window short enough that the graph scrolls, then scroll the graph down
   with the wheel or the trackpad. The working row stays where it is, above the graph;
   only the commits move. Scroll back to the top.
8. [ ] Click the working row, then press **Down**. The focus ring is on the graph.

## 3. Each kind of ghost, from the right-click menus

For each step: right-click what the step names, then move the pointer onto the menu item
it names, without clicking. Then read the working row and look at the graph. Press
**Esc** after each step. Nothing in this section runs a Git command.

1. [ ] **Fast-forward merge.** Right-click `ahead` in the branch list (under Local), point
   at **Merge ahead into main**. The row reads, in the accent colour,
   `Merge: main would move forward 2 commits to ahead, with no merge commit.` In the graph,
   on the row Ahead 2, a dashed pill `main` in the accent colour stands before that row's
   own `ahead` pill.
2. [ ] Press **Esc**. The menu closes, the row reads `No changes`, and the dashed pill is
   gone.
3. [ ] **A merge commit.** Right-click `side` in the branch list, point at **Merge side
   into main**. The row reads
   `Merge: a new merge commit would join side into main, bringing in 2 commits.` In the
   graph: a dashed ring around the dot of Main 3 and one around the dot of Side 2, each
   with a dashed line coming from the top left of the graph; the working row's ring is
   dashed in the accent colour too. Press **Esc**: all of it is gone.
4. [ ] **Already contained.** Right-click `old` in the branch list, point at **Merge old
   into main**. The row reads `Merge: main already contains old. Nothing would change.`
   The graph shows no dashed mark. Press **Esc**.
5. [ ] **Rebase copies.** Right-click `side`, point at **Rebase main onto side**. The row
   reads `Rebase: up to 3 commits of main would be copied onto side.` On the row Side 2, a
   dashed pill `main +3` stands before `side` and `v-side`. Press **Esc**.
6. [ ] **Cherry-pick of a commit from another branch.** Right-click the commit row Side 1
   in the graph, point at **Cherry-pick …** (the first item). The row reads
   `Cherry-pick: a copy of … would be added on top of main.`, where `…` is the same 7
   characters as in the item. A dashed ring is around Main 3's dot, with a dashed line
   from the top left; the working row's ring is dashed. Press **Esc**.
7. [ ] **Cherry-pick of a commit below HEAD.** Right-click the commit row Main 1, point at
   **Cherry-pick …**. The row reads
   `Cherry-pick: main already contains …, so there may be nothing to copy.` No dashed
   mark. Press **Esc**.
8. [ ] **Reset with commits leaving.** Right-click the commit row Main 1, point at
   **Reset main here: mixed**. The row reads
   `Reset: main would move back to …; 2 commits would leave it.` On the row Main 1, a
   dashed pill `main` stands before its summary. Press **Esc**.
9. [ ] **Moving between items.** Right-click `side`, point at **Merge side into main**,
   then move the pointer down onto **Rebase main onto side**. Only one item is highlighted
   at a time, and the row's sentence changes from the merge's to the rebase's.
10. [ ] Still in that menu, move the pointer onto **New branch from side…** (an item with
    no ghost). The row reads `No changes` and the dashed pill is gone. Press **Esc**.
11. [ ] **A renamed annotated tag.** In Terminal run
    `git tag -a v1 -m v1 ahead && git tag renamed v1 && git tag -d v1` (main is behind
    the tag). Right-click `renamed` under **Tags**, point at **Merge renamed into main**.
    The row reads `Merge: no preview for this one.` Press **Esc**, then in Terminal run
    `git tag -d renamed`.

## 4. The ghost from the keyboard, and VoiceOver

1. [ ] Right-click `side` in the branch list and press **Esc**: the menu closes and the
   focus is on the line `side`. With `side` focused, press **Shift+F10**. Its menu opens
   below the line with the first item focused. Press **Down** until **Merge side into
   main** is focused: the row reads the merge commit sentence of section 3, step 3, and
   the rings are drawn.
2. [ ] Press **Esc**. The menu closes, and the row and the graph are as before (no
   sentence, no dashed mark).
3. [ ] Click the commit row Main 1, then press **Shift+F10**. The commit menu opens with
   **Cherry-pick …** focused, and the row reads the sentence of section 3, step 7. Press
   **Esc**.
4. [ ] Turn VoiceOver on (Cmd+F5). Right-click `side` in the branch list and press
   **Esc**, so the line `side` is focused. Press **Shift+F10**, and press **Down** until
   **Merge side into main** is focused. VoiceOver says the item's name, and after it the
   sentence `Merge: a new merge commit would join side into main, bringing in 2 commits.`
5. [ ] Press **Esc** and turn VoiceOver off.
6. [ ] **The pointer under a menu opened from the keyboard.** Right-click `side` and press
   **Esc**, so the line `side` is focused. Rest the pointer just below the line `side`,
   where the menu will open, and do not touch the mouse or trackpad. Press **Shift+F10**.
   The first item has the focus and keeps it, though the pointer is over another item.
   Move the pointer a little: the item under it takes the focus. Press **Esc**.

## 5. Dragging onto the working row

Every drag here starts with the pointer held down on what the step names. Keep the button
held until the step says to let go.

1. [ ] **A branch from the list.** Press on `ahead` in the branch list and move the
   pointer slowly down and to the right, holding the button. After a few pixels a small
   chip reading `ahead` appears beside the pointer and follows it as you move.
2. [ ] Still holding, move the pointer over the graph (not over the working row). The
   working row reads `Drop ahead here to choose what to do with main`.
3. [ ] Still holding, move the pointer onto the working row. The row gets an outline in
   the accent colour, and reads
   `Merge: main would move forward 2 commits to ahead, with no merge commit.`; the dashed
   `main` pill is on the row Ahead 2.
4. [ ] Let go on the working row. A menu opens at the pointer, named `ahead and main` (its
   items: **Merge ahead into main**, **Rebase main onto ahead**), with the first item
   focused. The chip is gone and the sentence stays.
5. [ ] In Terminal run `git log --oneline -1`. It prints Main 3: the drop ran nothing.
6. [ ] Press **Esc**. The menu closes, the row reads `No changes`, and no dashed mark is
   left.
7. [ ] **A commit from the graph.** Press on the summary text of the row Side 1 and drag
   onto the working row. The chip reads Side 1's 7 characters and `Side 1`. Over the row
   it reads the cherry-pick sentence of section 3, step 6. Let go: a menu named `… and
   main` opens with **Cherry-pick …**, **Revert …**, and the three **Reset main here**
   items. Press **Esc**.
8. [ ] **A branch pill from the graph.** Press on the `side` pill in the row Side 2 and
   drag onto the working row. The chip reads `side` (not the commit). Let go: the menu is
   named `side and main`. Press **Esc**.
9. [ ] **A tag pill from the graph.** Press on the `v-side` pill in the row Side 2 and drag
   onto the working row. The chip reads `v-side`. Let go: the menu is named
   `v-side and main` (**Merge v-side into main**, **Rebase main onto v-side**). Press
   **Esc**.
10. [ ] **The current branch's pill.** Press on the `main` pill in the row Main 3 and drag
    a little. The chip reads `main`: the current branch's pill drags its name. The working
    row neither invites the drop nor takes it. Press **Esc** to end the drag.
11. [ ] **Choosing from the drop menu.** Drag the commit row Main 3 (press on its summary)
    onto the working row and let go. In the menu, click **Reset main here: hard…** once.
    A confirmation dialog opens: the single click was enough, it was not eaten. Click
    **Cancel**; nothing ran.
12. [ ] **Ending elsewhere.** Drag `ahead` from the branch list over the graph and let go
    there. No menu opens, nothing is selected in the graph, the row reads `No changes`.
13. [ ] **Escape.** Drag `ahead` onto the working row and, still holding, press **Esc**.
    The chip goes, the outline and the sentence go. Then let go on the row: no menu opens.
14. [ ] **Another app during a drag.** Drag `ahead` onto the working row and, still
    holding, press **Cmd+Tab** to another app. Let go of the button there, then come back to
    GitPerseus with **Cmd+Tab**. There is no chip, no outline, no sentence and no menu. Click
    the commit row Main 2: it is selected, as a click always does.
15. [ ] **Letting go outside the window.** Drag `ahead` onto the working row, then move the
    pointer out of GitPerseus's window, still holding, and let go there. Come back into the
    window: no chip, no outline, no sentence, no menu. Click the commit row Main 2: it is
    selected.
16. [ ] **No click after a drag.** Drag `ahead` down the branch list itself and let go on
    the tag line `v-side`. No menu opens, the graph does not jump to Side 2, and the
    selected row in the graph does not change. (A tag and a remote branch take no drop; a
    local branch's line and pill now do, and open a menu: milestone 11, section 20.)
17. [ ] **A commit dropped on a commit.** Click the commit row Main 2, then drag the commit
    row Side 1 (press on its summary) and let go on the commit row Main 1, away from its
    pills. No menu opens and the selection does not change: Main 2 is still selected. (A
    commit row takes no drop; a local branch's pill on it does.)
18. [ ] **No text selected.** Drag `ahead` from the branch list across the right pane and
    the bottom panel, and let go there. No text anywhere in the window is highlighted.
19. [ ] **A merge commit.** In Terminal run
    `git switch -q -c joined ahead && git merge -q --no-edit side && git switch -q main`.
    Drag the new commit row "Merge branch 'side' into joined" (press on its summary) onto
    the working row and hold. The sentence starts with `Reset:`, not `Cherry-pick:`. Let
    go, press **Esc**, then in Terminal run `git branch -D joined`.

## 6. Presses that stay what they were

1. [ ] Click a commit row of the graph without moving the pointer. It is selected, as
   before.
2. [ ] Press on a commit row, move the pointer by one or two pixels only, and let go. The
   row is selected and no chip appeared.
3. [ ] Click the working row, then press on a commit row and let go without moving: the
   row is selected. Press **Down**: the selection moves to the next row (the press gave
   the graph the focus).
4. [ ] Click `side` in the branch list without moving. The graph selects Side 2 and
   scrolls to it, as before.
5. [ ] Right-click `ahead` in the branch list and drag the pointer while the right button
   is held. No chip appears; the menu is open. Press **Esc**.
6. [ ] Hold **Cmd** and press on `ahead`, then drag. No chip appears.
7. [ ] Press on `main` in the branch list (the current branch) and drag. The chip reads
   `main`, and the working row does not invite the drop. Press **Esc** and let go.
8. [ ] Open `target/fixtures/history` in a second tab and wait for the graph. Press on the
   graph's scrollbar thumb (the rightmost strip of the graph) and drag it down. The graph
   scrolls and no chip appears.
9. [ ] In **System Settings → Appearance**, set **Show scroll bars** to **When scrolling**.
   In the fixture's tab, scroll the graph a little, then press on the scrollbar thumb that
   appears and drag it. The graph scrolls and no chip appears. Set **Show scroll bars**
   back to **Always**.
10. [ ] Still in the fixture's tab, press on a commit row and drag it a little, so the chip
    appears; press **Esc**. Then scroll the graph with the wheel or trackpad: it scrolls as
    before.
11. [ ] **Holding a drag above the graph.** Scroll the fixture's graph several screens
    down. Drag a commit row up onto the working row and hold it there, still, for three
    seconds. The graph does not move. Let go and press **Esc**.
12. [ ] **The branch list's scrollbar.** In the fixture's tab, press on the branch list's
    scrollbar thumb and drag it down. The list scrolls and no chip appears.
13. [ ] **Holding a drag below the branch list.** Drag a branch from the fixture's list
    down past the list's bottom edge and hold it there, still, for three seconds. The list
    does not scroll by itself. Press **Esc** and let go.
14. [ ] **A ghost and another tab.** Go to `ghost`'s tab. Right-click `side`, point at
    **Merge side into main** (the sentence shows), then click the fixture's tab, then click
    `ghost`'s tab again. Neither tab's working row shows a sentence, and no dashed mark is
    left in either graph.
15. [ ] **The wheel during a drag** (a mouse). Go to the fixture's tab. Press on a commit
    row and hold the button; drag until the chip shows. Still holding, roll the wheel over
    the graph. The graph scrolls; the chip stays at the pointer. Press **Esc**, let go, and
    close the fixture's tab.

## 7. A drag while a fetch replaces the graph

1. [ ] In Terminal (in `ghost`) run `sleep 8 && git fetch -q`. At once click GitPerseus's
   window, press on `ahead` in the branch list and drag over the graph, holding the button
   for ten seconds while moving a little. While you hold it, the graph gains the branch
   `origin/fresh` with Ann elsewhere (the graph was replaced). The chip still reads
   `ahead`.
2. [ ] Still holding, move onto the working row and let go. The menu is named
   `ahead and main` and its first item is **Merge ahead into main**. Press **Esc**.
3. [ ] **A drop while GitPerseus fetches.** In Terminal run
   `git config remote.origin.uploadpack "sleep 10; git-upload-pack"` (each fetch from
   `origin` now takes ten seconds). Click **Fetch** in GitPerseus's toolbar, then at once drag
   `ahead` onto the working row and let go. The menu opens with every item disabled, and
   the row shows no sentence. Press **Esc**: the menu closes.
4. [ ] When the fetch has ended, in Terminal run
   `git config --unset remote.origin.uploadpack`.

## 8. The dark theme

1. [ ] In **Settings** (⚙) choose **Dark** and close Settings. Right-click `side`, point at
   **Merge side into main**: the sentence, the dashed rings and lines and the working
   row's dashed ring can all be seen clearly. Press **Esc**.
2. [ ] Drag `ahead` onto the working row and hold it there: the chip can be read, and the
   outline around the row can be seen. Let go and press **Esc**.
3. [ ] Right-click `side`, point at **Rebase main onto side**: the dashed `main +3` pill
   can be read against the dark background. Press **Esc**. Choose the theme you had in
   Settings.

## 9. The smallest window

1. [ ] Drag the window's corner to make it as small as it goes. The working row is still
   there, one row tall, above the graph, and its text is cut with an ellipsis rather than
   wrapped.
2. [ ] Right-click `side`, point at **Merge side into main**: the sentence is cut with an
   ellipsis on one line; the row is not taller. Press **Esc**.
3. [ ] Drag `ahead` onto the working row near the window's right edge and let go. The menu
   opens whole, inside the window. Press **Esc** and make the window large again.

## 10. The launch gates

Quit GitPerseus (Cmd+Q) and close every other app you can, so the machine is quiet. In
Terminal, in the project folder, run each script below once and write its last lines next
to its box. Each prints every run and says whether it passed.

1. [ ] `scripts/measure-launch.sh`: it passes (median launch under 1,000 ms).
2. [ ] `scripts/measure-memory.sh`: it passes (idle memory under 250 MB).
3. [ ] `scripts/measure-scroll.sh`: it passes (0 blank rows, at least 95% of frames on
   time, first rows and the 2,000-line diff within their limits).
4. [ ] `scripts/measure-stage.sh`: it passes (stage visible under 100 ms).

When done: put **Show scroll bars** back as it was in **System Settings → Appearance**,
quit GitPerseus and delete `~/Desktop/perseus-smoke-10`.

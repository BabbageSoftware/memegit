# Milestone 11 smoke check: the new look

This checks what only the real window shows of the restyle: the cool slate theme, the one
toolbar, the left panel with its filter, the graph in columns with its heading line, the
right panel over the two-field commit box, and what the review of the whole restyle
settled (bars that meet across the panes, one divider colour, one focus mark, the graph
column's least width, the light theme's colours). It also checks what the owner asked for
after seeing it: a file's diff opening over the graph (section 18), the hover card for the
branch column (19), dropping on a branch (20), adding a remote (21), double-clicking a
branch (22), the highlighted current branch and the arrow cursor (18 and 22), the
tab strip's drawn icons (12), a right-click that knows where it lands (23), the active
remote (24), a merge that makes a merge commit by default (25), and notifications in the
corner, the status bar and an inbox (26). It takes about a hundred and forty minutes. Tick
each box when you see what it describes. If something looks different, write down what you
saw next to the step.

Each step is one thing to do and one thing to see. Sections 1 to 26 are in the dark theme
(section 26 ends with its own look at the light theme); section 27 repeats the ones named
there in the light theme. Section 28 is the gates.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- The large fixture for section 28: in the project folder, `npm run fixtures` (it builds
  `target/fixtures/history`). Do not change anything in it.
- A window 1440 x 900 for most sections, and 1280 x 800 for section 10. To set it, drag
  the window's corner; the size does not need to be exact to the pixel.
- VoiceOver (Cmd+F5) for section 14, for section 21, step 2, and for section 26, step 10.
- For section 21: a network connection and an empty repository on GitHub that you can
  push to (create it on github.com with no README before you start).
- **System Settings → Appearance → Show scroll bars**: write down what it is now, to put
  it back at the end. Section 6 changes it.
- A small repository made for this session, with a bare `origin` that will reject a push.
  Copy these lines into Terminal as they are. They set the repositories' own `user.name`
  and `user.email`, so your global Git settings are not used or changed.

  ```sh
  mkdir -p ~/Desktop/perseus-smoke-11 && cd ~/Desktop/perseus-smoke-11

  git init -q --bare -b main origin.git
  git init -q -b main look && cd look
  git config user.name "Smoke Me" && git config user.email me@example.com
  git remote add origin ../origin.git
  echo one > a.txt && git add a.txt && git commit -qm "Start"
  git commit -q --allow-empty -m "Second"
  git commit -q --allow-empty -m "Third"
  git branch typo-for-play-gy
  git tag v1
  git push -q -u origin main
  cd ..

  git clone -q origin.git elsewhere && cd elsewhere
  git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Ann's commit"
  git push -q origin main
  cd ../look
  ```

  In `look`, `main` is checked out at Third and the history is a straight line (one lane).
  `typo-for-play-gy` and the tag `v1` are on Third too. `origin` has a commit `look` has
  not fetched, so a push of `main` from `look` is rejected. Keep a Terminal open in
  `~/Desktop/perseus-smoke-11/look`.

Words used below: the **first bars** are the thin bars at the top of the three panes: the
filter on the left, the search above the graph, and the line `… on main` on the right.
The **second bars** are the bars under them: the left panel's section headings
(`LOCAL`, …), the graph's **heading line** (`BRANCH / TAG`, `GRAPH`, `COMMIT MESSAGE`,
`AUTHOR`, `DATE`) and the right panel's `UNSTAGED` heading. A **pill** is a reference
label drawn in the graph's branch column (`✓ main`, `v1`, …).

Before section 1: open **Settings** (⚙), choose **Dark**, close Settings, and open `look`.
In Terminal run `echo two >> a.txt`, so the right panel has an `UNSTAGED` heading.

## 1. Bars across the panes

1. [ ] Look along the top of the three panes. The filter bar, the search bar and the line
   `1 changed file on main` are the same height, on the same colour, and the line under
   them runs straight across both pane dividers.
2. [ ] Look along the second bars. The bottom line of the `LOCAL` heading, of the heading
   line and of the `UNSTAGED` heading is one straight line across both pane dividers.
3. [ ] Look at the filter field and the search field. They are the same kind of field:
   the same height, the same colour, the same corners, the same placeholder colour.

## 2. The heading line

1. [ ] With `look`'s straight history, read the heading line. `GRAPH` is whole, not
   `G…`, and each commit row shows a short coloured band from its dot to the bar.
2. [ ] Drag the window's corner to make it as small as it goes. `AUTHOR` and `DATE` are
   gone from the heading line and from the rows, and `COMMIT MESSAGE` is still there,
   whole or cut with an ellipsis, never gone. Make the window 1440 x 900 again.
3. [ ] Scroll to the bottom of the graph. The line under the last commit starts where the
   commit messages start, not at the left edge.

## 3. The ring on lane 0

1. [ ] Click the divider in the heading line (between `BRANCH / TAG` and `GRAPH`) and drag
   it as far left as it goes, then as far right as it goes. At both ends the working row's
   ring stands exactly above the first column of dots.
2. [ ] Press on `typo-for-play-gy` in the branch list and drag it onto the working row,
   holding the button. The dashed ghost line starts under the ring. Press **Esc** and let
   go.

## 4. Pills

1. [ ] Look at the row Third. The letters `g`, `y` and `p` of `typo-for-play-gy` do not
   touch the pill's edge, and neither do those of `✓ main`.
2. [ ] Look at the tick of `✓ main`. It is a clean tick, not a box or a question mark.

## 5. Selection against bands

1. [ ] Click the row Second. It reads as selected: a grey tint across the whole row, not
   a wider band in the first lane's colour.

## 6. Classic scrollbars

1. [ ] In **System Settings → Appearance**, set **Show scroll bars** to **Always**. Open
   the large fixture in a second tab and wait for the graph. `AUTHOR` stands over the
   authors and `DATE` over the dates, not about 15 px to their right.
2. [ ] Close the fixture's tab. Set **Show scroll bars** back to what you wrote down.

## 7. Focus

If Tab skips buttons, turn on **System Settings → Keyboard → Keyboard navigation** first.

1. [ ] Click the tab strip's `look` tab, then press **Tab** repeatedly until the focus
   reaches the status bar. Every stop shows a mark you can find at arm's length.
2. [ ] Tab to the filter, the search field, the commit's **Summary** and its
   **Description**. Each shows the same accent outline.
3. [ ] Tab to the divider between the left panel and the graph, then to the one between
   the graph and the right panel. Each fills its whole 5 px grab strip with the accent.
4. [ ] Look at the heading line's divider at rest: a thin line, like the pane dividers.
   Move the pointer over it: it fills 5 px with the accent.

## 8. Sticky headings

1. [ ] In Terminal run
   `for i in $(seq 1 40); do echo x > u$i.txt; echo y > s$i.txt; done && git add s*.txt`.
   Scroll the right panel's lists. `UNSTAGED` stays at the top, then `STAGED` covers it,
   with no line showing through and no flicker.

## 9. Focus under a heading

1. [ ] In those lists, click a file line near the bottom of `STAGED`, then press
   **Shift+Tab** repeatedly. Each focused line stops below the heading, never under it.

## 10. The right panel with a diff open

1. [ ] Make the window 1280 x 800. Click a file line in `UNSTAGED`, so its diff opens in
   the centre, over the graph. Count the file lines you can see in the right panel: write the
   number down (more than three is the aim). Make the window 1440 x 900 again.
2. [ ] In Terminal run `git reset -q && git clean -qf && git checkout -q a.txt && echo two >> a.txt`.

## 11. Kind letters

1. [ ] Move the pointer over the line `a.txt` in `UNSTAGED`. Its letter `M` stays easy to
   read on the hovered line.

## 12. Icons at size

1. [ ] Look at **Pull** beside **Stash** and **Push** beside **Pop** in the toolbar,
   covering their captions with a finger. Write down whether you can tell them apart, and
   whether the tab's icon reads as a repository.
2. [ ] Look at the right end of the tab strip. The palette's button shows a drawn
   magnifying glass, then `⌘K` in a small box; the settings button beside it shows a
   drawn six-toothed gear, not a sun or a text glyph. The two icons are the same size.

## 13. The toolbar's left, and the active tab

1. [ ] Look at the toolbar's left. The repository's name `look` is larger and bolder than
   its caption `repository`, and the chevron stands on the line of the names, not above
   it.
2. [ ] Look at the active tab over the toolbar. It is the toolbar's colour, joining it.

## 14. The filter

1. [ ] Type `ma` in the filter. The field keeps square corners like the search field and
   shows a clear button. Press **Esc**: the field empties.
2. [ ] Turn VoiceOver on (Cmd+F5). Click the filter and type `zzz`. VoiceOver says
   `No reference matches.` Press **Esc** and turn VoiceOver off.

## 15. Paste

1. [ ] In Terminal run `printf 'Fix the login\n\nThe token expired\ntoo early.\n' | pbcopy`.
   Click the empty **Summary** field and press **Cmd+V**. **Summary** holds
   `Fix the login` and **Description** holds the two other lines.
2. [ ] Empty both fields. Copy one word, paste it into **Summary**: only Summary changes.

## 16. A failure notice

1. [ ] Click **Push** in the toolbar. The push is rejected (`origin` has Ann's commit),
   and the notice's message is in red, not in the accent's cyan, above an accent
   `Show in operation log` link.

## 17. Tab switch

1. [ ] Open `elsewhere` in a second tab. Click between the two tabs a few times, watching
   the right panel's top line, the first row's pills and the heading line's captions. The
   top line says `… on main` from the first frame; the first row shows `✓ main` from the
   first frame; nothing jumps.

## 18. A file opens in the main panel

Go back to `look`'s tab. Close any diff that is open.

1. [ ] Click the commit `Start` in the graph, then its file `a.txt` in the right panel.
   The diff covers the whole centre: the search bar, the heading line, the working row
   and the graph. Its bar, as tall as the search bar was, shows `a.txt`, then
   `Compared with an empty tree: this is the first commit`, and `×` at the right. The
   right panel stays as it was, with `a.txt` marked. The bottom strip does not change.
2. [ ] Click the `×`. The graph is back as it was, `Start` still selected, nothing
   reloaded or jumped. Focus is on the `a.txt` line in the right panel.
3. [ ] Click `a.txt` again, click inside the diff, and press **Esc**. The diff closes
   the same way, focus on the `a.txt` line.
4. [ ] Click the working row, then the line `a.txt` in `UNSTAGED`. Its diff opens in the
   centre, headed `a.txt` and `Not staged: the working tree compared with the index`.
   Close it with **Esc** as in step 3.
5. [ ] Open the diff of `a.txt` again. Press **Cmd+K**, type `Search commits` and press
   **Return**. The diff closes and the cursor is in the search field above the graph.
6. [ ] Look at the bottom strip: it has two buttons, **Terminal** and **Operation log**,
   and no **Diff**. Unless you chose one of them in this tab, neither is pressed and
   nothing shows above the strip.
7. [ ] **The cursor.** Click the working row first, so the commit's **Summary** and
   **Description** show, then click **Terminal** in the bottom strip. Move the pointer over
   each of these and watch the cursor: a toolbar button, the caption under it, a branch
   line under `LOCAL`, a commit row in the graph, a pill, a tab; then open the diff of
   `a.txt` again and move it over the diff's text. Each shows the arrow, never a hand or a
   text cursor, even over text. Over the filter, the commit's **Summary** and
   **Description**, the palette's field (open it with **Cmd+K**, then close it with
   **Esc**) and the terminal it shows the text cursor. Over a pane divider and the heading line's
   divider it shows the resize cursor. Close the diff, and click **Terminal** again.

## 19. Hovering the branch column

Close any diff that is open. Use the mouse for this section; the keyboard does not show
the card.

1. [ ] Drag the divider in the heading line (between `BRANCH / TAG` and `GRAPH`) as far
   left as it goes. On the row Third, `✓ main` is cut with `…` and a `+N` follows it. Rest
   the pointer on that pill and keep it still. After a moment too short to count, a card
   appears over the row: `✓ main` first, where the cut pill was, then one pill per line
   for every other label of Third (`origin/main`, `typo-for-play-gy`, `v1`), each whole,
   each in the colour and shape its pill has in the row. There is no `HEAD` pill.
2. [ ] Rest the pointer on the `+N` of Third instead. The same card appears.
3. [ ] Drag the divider as far right as it goes, so every label of Third fits. Rest the
   pointer on its pills, then on the row Second's branch column (no labels). No card
   appears. Drag the divider back to the far left.
4. [ ] Show Third's card, then move the pointer down onto the card's last pill, slowly.
   The card stays. Move it off the card to the right, onto the commit message. The card
   goes at once.
5. [ ] Show Third's card again. Press on `typo-for-play-gy` in the card and drag it onto
   the working row, holding the button. The card goes as the drag starts; the chip says
   `typo-for-play-gy`, and the working row offers that branch's actions, as when you drag
   its pill from the row. Press **Esc** and let go.
6. [ ] Show Third's card again and turn the wheel (or scroll with two fingers) without
   moving the pointer off it. The graph scrolls and the card goes. Show it again and press
   any key: it goes. Show it again and right-click it: the commit's menu opens at the
   pointer and the card goes. Press **Esc**.
7. [ ] Show Third's card, then click the commit `Start` in the graph and its file `a.txt`
   in the right panel. The diff covers the centre and no card shows over it. Close the
   diff with **Esc**.
8. [ ] Drag the divider back to where it was at the start of this section.

## 20. Dropping on a branch

Close any diff that is open. In Terminal, in `look`, run these lines as they are. They
make `topic` one commit past `main`, `target` at Third, and `changed`, whose `a.txt`
differs from `main`'s.

```sh
git checkout -q a.txt
git switch -q -c topic && git commit -q --allow-empty -m "Topic 1" && git switch -q main
git branch target
git switch -q -c changed && echo changed > a.txt && git commit -qam "Changed" && git switch -q main
```

Drag the divider in the heading line (between `BRANCH / TAG` and `GRAPH`) as far right as
it goes, so every pill of Third shows.

1. [ ] **In the graph.** Press on the `topic` pill (row Topic 1) and drag it onto the
   `target` pill (row Third), holding the button. An accent ring goes round the `target`
   pill and no other; the chip reads `topic → target`; the working row shows its
   invitation, not a merge sentence, and no dashed mark is drawn. Move onto the `v1` pill: the ring goes and the chip reads
   `topic`. Press **Esc** and let go.
2. [ ] **In the left panel.** Press on `topic` under `LOCAL` and drag it onto `target`
   under `LOCAL`. The `target` line gets the accent outline and the selection tint, and
   the chip reads `topic → target`. Move onto `v1` under `TAGS`: the mark goes and the chip
   reads `topic`. Press **Esc** and let go.
3. [ ] Drag `topic` onto `target` in the left panel again and let go there. A menu opens
   at the pointer, named `topic and target`, with three items:
   **Switch to target, then merge topic into it**,
   **Switch to target, then rebase it onto topic** and
   **Switch to target, then merge main into it**. Rest the pointer on the first: its
   tooltip reads `Two steps: the switch and the action. Each can be undone on its own.`
   In Terminal, `git branch --show-current` prints `main`: the drop ran nothing.
4. [ ] Choose **Switch to target, then merge topic into it**. The status bar's receipt
   ends on the merge; the operation log lists both steps, the switch to `target` first,
   then the merge of `topic`. `git branch --show-current` prints `target`;
   `git log --oneline -1` prints `Merge branch 'topic' into target`.
5. [ ] Press **Cmd+Z** and confirm the undo. `git log --oneline -1 target` prints `Third`
   again. Press **Cmd+Z** again and confirm. `git branch --show-current` prints `main`.
6. [ ] **A switch that is refused.** In Terminal run `echo dirty >> a.txt`. Drag `topic`
   onto `changed` in the left panel and choose
   **Switch to changed, then merge topic into it**. A notice says the switch was refused
   (your changes to `a.txt` are in the way). `git branch --show-current` prints `main`
   and `git log --oneline -1 changed` prints `Changed`: nothing else ran. Run
   `git checkout -q a.txt`.
7. [ ] **The current branch.** Press on `main` under `LOCAL` (the current branch) and
   drag. The chip reads `main`; over the working row nothing is outlined and no invitation
   shows. Drag onto `target` and let go: the menu is named `main and target`, its first
   item **Switch to target, then merge main into it**. Press **Esc**.
8. [ ] **A tag and a remote branch take no drop.** Drag `topic` onto `v1` under `TAGS` and
   let go: no menu opens. Do the same onto `origin/main` under `REMOTE`: no menu opens.
9. [ ] **The current branch's pill.** Drag the `topic` pill onto the `✓ main` pill and
   hold. The ring goes round `✓ main`, and the working row reads the merge sentence with
   its dashed marks, as when held over the working row. Let go: the menu is named
   `topic and main` (**Merge topic into main**, **Rebase main onto topic**) and the
   sentence stays. Press **Esc**.
10. [ ] **Merging the current branch into the target.** In Terminal run
    `git commit -q --allow-empty -m "Main 1"`, so `main` is one commit past `target`. Drag
    `topic` onto `target` in the left panel and let go: three items, the third
    **Switch to target, then merge main into it**. Choose it. The status bar's receipt
    ends on the merge; the operation log lists both steps, the switch to `target` first,
    then the merge of `main`. `git branch --show-current` prints `target`;
    `git log --oneline -1` prints `Merge branch 'main' into target`;
    `git log --oneline -1 topic` still prints `Topic 1`. Press **Cmd+Z** twice, confirming each undo: `git branch --show-current`
    prints `main`. Drag `main` itself onto `target` and let go: two items, no third.
    Press **Esc**. In Terminal run `git switch -q --detach main`, drag `topic` onto
    `target` and let go: two items, no third. Press **Esc**, then run `git switch -q main`.
    Check that `git log --oneline -1` prints `Main 1` (if it prints anything else, stop
    and write down what it printed); only then run `git reset -q --hard HEAD~1`.

Drag the divider back to where it was. In Terminal run
`git branch -q -D topic target changed && echo two >> a.txt`.

## 21. Adding a remote

You need an empty repository on GitHub that you can push to (create one on github.com
with no README; below it is `OWNER/REPO`, put your own names in its place). In Terminal:

```sh
cd ~/Desktop/perseus-smoke-11
git init -q -b main fresh && cd fresh
git config user.name "Smoke Me" && git config user.email me@example.com
git commit -q --allow-empty -m "First"
```

Open `fresh` in GitPerseus (**Open…**).

1. [ ] `Fetch`, `Pull` and `Push` in the toolbar are dimmed. Hold the pointer on each:
   its tip says `Add a remote first: the plus beside REMOTE`. Clicking does nothing.
2. [ ] The `REMOTE` heading shows a `+` just before its count `0`, and the heading is as
   tall as `LOCAL`'s. Click the heading itself: the section folds and unfolds as before.
   With VoiceOver on, Tab from `REMOTE` goes to the `+`, read as `Add remote, button`.
3. [ ] Click `+`. A dialog `Add a remote` opens: `Name` holds `origin`, the cursor is in
   `GitHub address`, and the line under it reads `Only GitHub addresses for now:
   https://github.com/… or git@github.com:…`. `Add remote` is dimmed.
4. [ ] Type `https://gitlab.com/o/r`: after a moment the line turns red and says why,
   starting `This address cannot be added:`. `Add remote` stays dimmed.
5. [ ] Replace it with `https://ghp_secret@github.com/OWNER/REPO`: the line turns red with
   a sentence starting `This address cannot be added:` that says why. `Add remote` stays
   dimmed.
6. [ ] Replace it with `https://github.com/OWNER/REPO.git`: the line reads `OWNER/REPO on
   GitHub` in grey, and `Add remote` is no longer dimmed.
7. [ ] Click `Add remote`. The dialog closes. Under `REMOTE` a line reads `origin`, then
   `no branches yet` in grey and the `active` chip; the heading's count is still `0`. The status bar's receipt
   reads `git remote add -- origin https://github.com/OWNER/REPO.git`. `Fetch`, `Pull`
   and `Push` are no longer dimmed.
8. [ ] Open the operation log (**Operation log** in the bottom strip): the `git remote add` entry
   shows the address without any token.
9. [ ] Press **Undo** in the toolbar (confirm if it asks). The `origin` line goes, and `Fetch`, `Pull` and
   `Push` are dimmed again.
10. [ ] Open the palette (⌘K), type `add a remote` and press **Enter** on `Add a remote…`:
    the same dialog opens. Add `https://github.com/OWNER/REPO.git` again as `origin`.
11. [ ] Open the dialog once more, type `origin` as the name and the same address,
    then click `Add remote`. Under `Name` the dialog says that a remote named "origin"
    already exists; it stays open, and no notice appears. Click `Cancel`.
12. [ ] In Terminal, in `fresh`, run `git push -q -u origin main`. In the window the
    `origin` line no longer says `no branches yet`, and `origin/main` is listed under it
    (count `1`).
    Press **Undo** in the toolbar: the undo dialog says
    `The remote origin has branches now (origin/main); removing the remote would delete them.`
    and offers only **Close**. Click it: `origin` and `origin/main` are still there
    (`git remote -v` in Terminal still lists `origin`).
13. [ ] In Terminal run `git commit -q --allow-empty -m "Second"`, then press **Push** in
    the window. When it has finished, `git log --oneline -1 origin/main` prints `Second`.
    **Undo** in the toolbar is dimmed, and its tip reads
    `Everything before the push is published; undo stops here.`

Close `fresh`'s tab. You may delete the GitHub repository afterwards.

## 22. Double-clicking a branch

Go back to `look`'s tab and close any diff that is open. In Terminal, in `look`, run these
lines as they are. They make `origin/solo`, a remote branch with no local branch, and
`other`, whose `a.txt` differs from `main`'s.

```sh
git checkout -q a.txt
git push -q origin main:solo
git switch -q -c other && echo other > a.txt && git commit -qam "Other" && git switch -q main
```

Drag the divider in the heading line (between `BRANCH / TAG` and `GRAPH`) as far right as
it goes, so every pill of Third shows.

1. [ ] **In the left panel.** Double-click `typo-for-play-gy` under `LOCAL`. The graph
   shows Third, as one click does, and the switch runs once: one receipt, and
   `typo-for-play-gy` carries the `HEAD` mark. In Terminal, `git branch --show-current`
   prints `typo-for-play-gy`.
2. [ ] **In the graph.** Double-click the `main` pill on the row Third. Third is selected,
   as one click does, and the switch runs once: the pill reads `✓ main` again, and
   `git branch --show-current` prints `main`.
3. [ ] **A remote branch with no local one.** Double-click `origin/solo` under `REMOTE`. A
   local `solo` appears under `LOCAL` with the `HEAD` mark. In Terminal,
   `git rev-parse --abbrev-ref solo@{upstream}` prints `origin/solo`. Run
   `git switch -q main && git branch -q -D solo`.
4. [ ] **The current branch.** Double-click `main` under `LOCAL`, then the `✓ main` pill.
   Nothing runs: no receipt, no notice, and `git branch --show-current` prints `main`.
5. [ ] **Changes in the way.** In Terminal run `echo dirty >> a.txt`. Double-click `other`
   under `LOCAL`. A notice says the switch was refused (your changes to `a.txt` are in the
   way), and `git branch --show-current` prints `main`: nothing else changed. Run
   `git checkout -q a.txt`.
6. [ ] **A tag does nothing.** Double-click `v1` under `TAGS`, then the `v1` pill in the
   graph. Nothing runs: no receipt, no notice, and `git status` starts `On branch main`
   (HEAD is not detached).
7. [ ] **In the hover card.** Drag the divider as far left as it goes and show Third's card
   (section 19, step 1). Double-click `typo-for-play-gy` in the card. The card goes and the
   switch runs once, as in step 1. Run `git switch -q main`.
8. [ ] **The current branch's line.** Look at `main` under `LOCAL`. Its whole line, the
   `⋯` button's column included, has an accent tint and a thin accent bar on its left
   edge; its name is bold and keeps the `HEAD` mark; nothing in the list moved. No other
   line has them. Move the pointer over `main`: the line turns the hover grey and the bar
   stays. Press on `v1` under `TAGS` and drag it onto `main`, holding the button: `main`
   shows the drop outline on a grey fill, not the tint. Press **Esc** and let go. In
   Terminal run `git switch -q --detach HEAD`: no line under `LOCAL` is tinted (the
   `detached at …` line is not a branch). Run `git switch -q main`: `main` is tinted
   again.
9. [ ] **A short drag, then a click.** Press on `typo-for-play-gy` under `LOCAL`, drag it
   a short way (just until the chip appears), let go, and at once click it once. Nothing
   switches: no receipt, no notice, and `git branch --show-current` prints `main`. Drag
   the divider in the heading line as far right as it goes and do the same with the
   `typo-for-play-gy` pill in the graph: nothing switches either.

Drag the divider back to where it was. In Terminal run
`git branch -q -D other && git push -q origin --delete solo && echo two >> a.txt`.

## 23. Right-clicking

The browser's own menu (with `Reload` and `Inspect Element`) never shows anywhere. A
right-click on a thing that has a menu opens that menu where the pointer is; anywhere else
it does nothing. Text fields and the terminal keep the system's Cut, Copy and Paste menu.
Click Third in the graph so it is selected, and drag the divider in the heading line as far
right as it goes, so every pill of Third shows.

1. [ ] **A line in the left panel.** Click the `⋯` at the end of `typo-for-play-gy`'s line
   under `LOCAL` and note its entries; press **Esc**. Right-click the line's name. The same
   menu opens with its top-left corner at the pointer. Nothing else happened: the graph
   did not jump and Third is still selected. Press **Esc**. Right-click the `⋯` itself:
   the same menu, at the pointer. Press **Esc**.
2. [ ] **The other kinds of line.** Right-click `origin/main` under `REMOTE`, then `v1`
   under `TAGS`: each opens its own menu at the pointer (press **Esc** after each). In
   Terminal run `git stash -q`. Right-click the stash's line under `STASHES`: its menu
   (`Apply stash 0`, …) opens at the pointer. Press **Esc** and run `git stash pop -q`.
3. [ ] **A pill in the graph.** Right-click the `typo-for-play-gy` pill on Third. The menu
   of step 1 opens at the pointer, with the same entries. Press **Esc**. Right-click the
   `✓ main` pill: `main`'s menu. Press **Esc**. Right-click the `v1` pill: `v1`'s menu.
   Press **Esc**.
4. [ ] **A row in the graph.** Right-click Third's message, then the space between its
   last pill and the graph's lines: each time the commit's menu (`Cherry-pick`, …) opens
   at the pointer. Press **Esc**. Third is still the selected row: no right-click in this
   section has changed the selection.
5. [ ] **The hover card.** Drag the divider as far left as it goes and show Third's card
   (section 19, step 1). Right-click `typo-for-play-gy` in the card: the card goes and
   that branch's menu opens at the pointer. Press **Esc**. Show the card again and
   right-click the card beside its pills: the commit's menu. Press **Esc**.
6. [ ] **Nothing to click.** Right-click each of these in turn. Each time nothing at all
   opens and nothing changes (no selection, no jump, no card, no drag): the `+N` count on
   Third, the space below the graph's last row, the right edge of the graph where its
   scrollbar is drawn, the working changes row above the graph, the `LOCAL` heading, the
   heading line (`BRANCH / TAG`), an empty part of the toolbar, the status bar, an empty
   part of the tab strip, the right panel's `UNSTAGED` heading, a file's name in the right
   panel, and the diff (click `a.txt` under `UNSTAGED` to open it, right-click its text,
   then close it with **Esc**).
7. [ ] **An entry of a menu.** Right-click `main` under `LOCAL`. Right-click the entry
   `Rename main…` in its menu: nothing runs (no dialog opens) and the menu stays as it
   was. Press **Esc**.
8. [ ] **Text fields.** Right-click in the left panel's `Filter` field, in `Search
   commits`, and in the commit box's summary: each time the system's menu with `Cut`,
   `Copy` and `Paste` opens, with no `Reload` and no `Inspect Element`. Press **Esc**
   after each.
9. [ ] **The terminal.** Show the terminal (bottom panel), click in it and run
   `echo smoke`. Drag over the `smoke` it printed to select it and right-click it: the
   system's menu with `Copy` and `Paste`. Choose `Copy`. Right-click at the prompt and
   choose `Paste`: `smoke` is typed at the prompt. Press **Ctrl-U** to clear it and hide
   the terminal.
10. [ ] **A menu already open.** Right-click `typo-for-play-gy` under `LOCAL`. With its
    menu open, right-click Third's message in the graph: the first menu goes and the
    commit's opens at the pointer. Only one menu is on screen at any moment. Right-click
    the `LOCAL` heading: the menu goes and nothing opens.
11. [ ] **A Control-click.** Hold **Control** and click `typo-for-play-gy` under `LOCAL`:
    its menu opens at the pointer, as a right-click does, and the graph does not jump.
    Press **Esc**. Control-click Second's message in the graph: the commit's menu for
    Second opens, and Third stays selected. Press **Esc**. Control-click the tab of
    another open repository (open one from the toolbar if `look` is the only tab):
    nothing happens and `look` stays the active tab. Control-click in the `Filter` field:
    the system's Cut, Copy and Paste menu. Press **Esc**. Then Control-click
    `typo-for-play-gy` under `LOCAL` and at once click it once without Control (its menu
    closes): nothing switches (no receipt, and `git branch --show-current` prints `main`).
    Do the same with a two-finger click (a true right-click) in place of the Control-click:
    nothing switches either.
12. [ ] **The keyboard, as before.** Click `typo-for-play-gy` under `LOCAL` and press
    **Shift+F10**: its menu opens under the line. Press **Esc**. Click Third in the graph
    and press **Shift+F10**: the commit's menu opens under the row. Press **Esc**.
13. [ ] **A quick click on an entry.** Right-click `typo-for-play-gy` under `LOCAL` and at
    once, without moving the pointer, click the menu's first entry (`Switch to
    typo-for-play-gy`): the entry runs (one receipt, and `git branch --show-current` prints
    `typo-for-play-gy`). Run `git switch -q main`.

Drag the divider in the heading line back to where it was.

## 24. The active remote

In Terminal run these lines as they are. They make `act`, with two remotes: `origin`, where
`main` is pushed and which `main` tracks, and `fork`, empty. `act-elsewhere` stands for
someone else pushing to `fork`.

```sh
cd ~/Desktop/perseus-smoke-11
git init -q --bare -b main act-origin.git
git init -q --bare -b main act-fork.git
git init -q -b main act && cd act
git config user.name "Smoke Me" && git config user.email me@example.com
git remote add origin ../act-origin.git
git remote add fork ../act-fork.git
git commit -q --allow-empty -m "One"
git push -q -u origin main
```

Open `act` in GitPerseus (**Open…**). Keep a Terminal open in `~/Desktop/perseus-smoke-11/act`.

1. [ ] **A line per remote.** Under `REMOTE` the lines read, in this order: `fork` with
   `no branches yet` in grey; `origin` with an `active` chip at its right (accent letters in
   a thin accent outline, the size of the `HEAD` chip); `origin/main`, indented one step more
   than `origin`. The heading's count is `1`. The `origin` line has no tint and no bar
   (only `main` under `LOCAL` has them). Move the pointer over the `origin` line: it turns
   the hover grey and `active` stays easy to read.
2. [ ] **The tips.** Hold the pointer on `Fetch`, `Pull` and `Push` in turn. They read
   `Fetch origin and remove remote branches that are gone from it`,
   `Pull main from origin into the current branch, as your Git settings say (merge or rebase)`
   and `Push main to origin/main`.
3. [ ] **The active one's menu.** Right-click the `origin` line: a menu opens at the pointer
   with one entry, `Make origin the active remote`, dimmed; hold the pointer on it: its tip
   reads `origin is the active remote`. Press **Esc**. Double-click the `origin` line:
   nothing runs (no receipt, no notice).
4. [ ] **Choosing another.** Click the `⋯` at the end of the `fork` line and choose
   `Make fork the active remote`. The `active` chip moves to the `fork` line, and the status
   bar's receipt reads `git config --local --replace-all -- perseus.activeRemote fork`. In
   Terminal, `git config --get perseus.activeRemote` prints `fork`. The tips now read
   `Fetch fork and remove remote branches that are gone from it`,
   `Pull main from fork into the current branch, as your Git settings say (merge or rebase)`
   and `Push main to fork/main; its upstream stays origin/main`.
5. [ ] **Undo.** Press **Undo** in the toolbar (confirm if it asks). The chip is back on
   `origin`, and `git config --get perseus.activeRemote` prints nothing.
6. [ ] **From the palette.** Open the palette (⌘K), type `active remote` and press **Enter**
   on `Set the active remote…`. The list reads `fork`, then `origin`, which is dimmed; with
   `origin` highlighted, its right side says `origin is the active remote`. Choose `fork`:
   the palette closes and the chip is on `fork` again.
7. [ ] **Push goes to the active remote.** Press **Push**. When it has finished, in
   Terminal `git --git-dir=../act-fork.git log --oneline -1 main` prints `One`, and
   `git rev-parse --abbrev-ref main@{upstream}` still prints `origin/main`. Under `REMOTE`
   the `fork` line no longer says `no branches yet`, and `fork/main` is listed under it.
8. [ ] **Fetch fetches the active remote only.** In Terminal run these lines: someone else
   adds a commit to `fork` and a branch to `origin`.

   ```sh
   git clone -q ../act-fork.git ../act-elsewhere && cd ../act-elsewhere
   git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Fork's commit"
   git push -q origin main && git push -q ../act-origin.git main:from-elsewhere
   cd ../act
   ```

   Press **Fetch**. The graph shows `Fork's commit` with the `fork/main` pill. Nothing named
   `origin/from-elsewhere` appears under `REMOTE`, and in Terminal
   `git rev-parse --verify -q origin/from-elsewhere` prints nothing.
9. [ ] **Fetch all remotes.** In the palette (⌘K) type `fetch all` and press **Enter** on
   `Fetch all remotes`. `origin/from-elsewhere` appears under the `origin` line.
10. [ ] **Pull from the active remote.** Press **Pull**. When it has finished,
    `git log --oneline -1 main` prints `Fork's commit`, and
    `git rev-parse --abbrev-ref main@{upstream}` still prints `origin/main`.
11. [ ] **Back to origin by a double-click.** Double-click the `origin` line. The chip moves
    to `origin` and the receipt reads
    `git config --local --replace-all -- perseus.activeRemote origin`. Press **Push**. When it
    has finished, `git --git-dir=../act-origin.git log --oneline -1 main` prints
    `Fork's commit`.
12. [ ] **The filter.** Type `main` in the left panel's `Filter`. Under `REMOTE`: `fork`,
    then `fork/main` under it; `origin` with its chip, then `origin/main` under it.
    `origin/from-elsewhere` is not shown. Press **Esc** in the field.
13. [ ] **The palette names where they go.** Open the palette (⌘K) with an empty input and
    move to the `Fetch`, `Pull` and `Push` rows in turn, holding the pointer on each row's
    command: the tooltips read
    `git -c protocol.ext.allow=never -c protocol.fd.allow=never fetch --prune --progress -- origin`,
    `git -c protocol.ext.allow=never -c protocol.fd.allow=never pull --progress` and
    `git -c protocol.ext.allow=never -c protocol.fd.allow=never push --progress --porcelain --no-follow-tags -- origin refs/heads/main:refs/heads/main`;
    none holds `<remote>` or `<refspec>`. Press **Esc**. Double-click the `fork` line and
    open the palette again: the three read `… fetch --prune --progress -- fork`,
    `… pull --progress -- fork refs/heads/main` and
    `… push --progress --porcelain --no-follow-tags -- fork refs/heads/main:refs/heads/main`.
    Press **Esc**, and double-click the `origin` line.
14. [ ] **A branch with no upstream.** In Terminal run `git switch -q -c topic`. The tips of
    `Push` and `Pull` read `Push topic to origin and make the remote branch its upstream` and
    `Pull topic from origin into the current branch, as your Git settings say (merge or rebase)`.
    In the palette (⌘K) the `Push` row's command ends
    `--set-upstream -- origin refs/heads/topic:refs/heads/topic`; press **Esc**. Press
    **Push**. When it has finished, `git rev-parse --abbrev-ref topic@{upstream}` prints
    `origin/topic`, and `Push`'s tip reads `Push topic to origin/topic`. In Terminal run
    `git switch -q main`.
15. [ ] **A remote's line without the right button.** Hold **Control** and click the `fork`
    line: its menu opens at the pointer with `Make fork the active remote`, and the chip
    stays on `origin`. Press **Esc**. Now with the keyboard only: press **Tab** until the
    `⋯` at the end of the `fork` line has the focus ring (its tip reads
    `Actions for remote fork`), press **Enter**: the same menu opens. Press **Esc**: it
    closes and the focus is back on that `⋯`.
16. [ ] **A force push after the active remote changed.** In Terminal run
    `git commit -q --amend --allow-empty -m "Rewritten"`, then press **Push**: a notice says
    the push was refused because `origin/main has commits that this branch does not have`,
    with a `Force push…` button; press **Cancel** on the confirmation that opens by itself.
    Double-click the `fork` line: the chip moves to `fork` and
    the notice loses its `Force push…` button (the notice itself stays until you press its
    ×; press it). Press **Push** again: a new notice names `fork/main`, and the dialog asks
    `Force push main to fork/main?` by itself. Leave it open, and in
    Terminal run `git config perseus.activeRemote origin`: the dialog closes by itself and
    the chip is on `origin`. Nothing was pushed:
    `git --git-dir=../act-origin.git log --oneline -1 main` and
    `git --git-dir=../act-fork.git log --oneline -1 main` both print `Fork's commit`. In
    Terminal run `git reset -q --hard origin/main`, and dismiss any notice left.

Close `act`'s tab. In Terminal run these lines: `act-new` has no commits and one remote,
`upstream`.

```sh
cd ~/Desktop/perseus-smoke-11
git init -q -b main act-new && cd act-new
git remote add upstream ../act-origin.git
```

Open `act-new` in GitPerseus (**Open…**).

17. [ ] **Pull into a branch with no commits.** Under `REMOTE`, `upstream` carries the
    `active` chip. `Pull`'s tip reads
    `Pull main from upstream into the current branch, as your Git settings say (merge or rebase)`.
    Press **Pull**. When it has finished, the graph shows `Fork's commit` on `main`; in
    Terminal `git log --oneline -1` prints `Fork's commit`, and
    `git config --get branch.main.remote` prints nothing.
18. [ ] **Adding a remote leaves the chip where it is.** Press the plus beside `REMOTE`, add
    the name `fork` with the address `https://github.com/octocat/Hello-World.git`. The `fork`
    line appears above `upstream`, and the `active` chip stays on `upstream`; in Terminal
    `git config --get perseus.activeRemote` prints `upstream`. Press **Undo** in the toolbar
    (if it asks first, its dialog lists `Removes the remote fork.` and
    `upstream stays the active remote.`; confirm). The `fork` line is gone, the chip is on
    `upstream`, and
    `git config --get perseus.activeRemote` prints nothing.

Close `act-new`'s tab.

## 25. A merge makes a merge commit

In Terminal run these lines as they are. They make `ff`, where `feature` is one commit past
`main`, so Git could simply move `main` forward to it.

```sh
cd ~/Desktop/perseus-smoke-11
git init -q -b main ff && cd ff
git config user.name "Smoke Me" && git config user.email me@example.com
git commit -q --allow-empty -m "Base"
git switch -q -c feature && git commit -q --allow-empty -m "Feature 1" && git switch -q main
```

Open `ff` in GitPerseus (**Open…**). Keep a Terminal open in `~/Desktop/perseus-smoke-11/ff`.

1. [ ] **Off by default.** Open **Settings** (⚙): **Fast-forward merges when possible** is
   not ticked, and under it reads
   `Off: a merge always makes a merge commit, so the merged branch stays visible in the history. On: when the current branch has nothing of its own, it just moves forward.`
   Close Settings.
2. [ ] Right-click `feature` under `LOCAL` and rest the pointer on **Merge feature into
   main**. The working row reads
   `Merge: a new merge commit would join feature into main, bringing in 1 commit.`
   Press **Esc**. Press **Cmd+K**, type `merge into` and press **Enter**: the `feature`
   row's command reads `git merge --no-ff --no-edit --end-of-options <branch>`. Press
   **Esc** twice.
3. [ ] Right-click `feature` again and choose **Merge feature into main**. In Terminal,
   `git log --oneline -1` prints `Merge branch 'feature'`, and
   `git rev-list --parents -n 1 HEAD | wc -w` prints `3` (the commit and its two parents).
4. [ ] Press **Cmd+Z** and confirm the undo. `git log --oneline -1` prints `Base`, and
   `git log --oneline -1 feature` prints `Feature 1`.
5. [ ] **On.** In **Settings** tick **Fast-forward merges when possible** and close
   Settings. Rest the pointer on **Merge feature into main** in `feature`'s menu: the row
   reads `Merge: main would move forward 1 commit to feature, with no merge commit.` In
   the palette (**Cmd+K**, `merge into`, **Enter**) the `feature` row's command reads
   `git merge --ff --no-edit --end-of-options <branch>`. Press **Esc** twice.
6. [ ] Choose **Merge feature into main**. `git log --oneline -1` prints `Feature 1`: no
   merge commit. Press **Cmd+Z** and confirm: `git log --oneline -1` prints `Base`.
7. [ ] **It is kept.** Quit GitPerseus (Cmd+Q) and start it again. In **Settings**,
   **Fast-forward merges when possible** is still ticked. Untick it, close Settings, and
   close `ff`'s tab.

## 26. Notifications

Notifications no longer appear as a band at the top of the window. A notification raises a
card in the bottom-right corner, the status bar's right end shows the newest failure, and
the bell in the top-right corner opens an inbox of every notification of this session.

In Terminal run these lines: `notes` has an `origin` that will reject its push.

```sh
cd ~/Desktop/perseus-smoke-11
git init -q --bare -b main note-origin.git
git init -q -b main notes && cd notes
git config user.name "Smoke Me" && git config user.email me@example.com
git remote add origin ../note-origin.git
echo one > n.txt && git add n.txt && git commit -qm "Start" && git push -q -u origin main
cd .. && git clone -q note-origin.git note-other && cd note-other
git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Ann's note"
git push -q origin main
cd ../notes && git commit -q --allow-empty -m "Mine"
```

Open `notes` in GitPerseus (**Open…**). The bell (a drawn bell, between `⌘K` and ⚙) has no
count on it.

1. [ ] **A failure, in the corner.** Look at the top of the graph's first row, then press
   **Push**. The push is rejected. Nothing appears at the top of the window and the first
   row has not moved. A card appears in the bottom-right corner, just above the status
   bar, floating over the window: a red cross in a ring, the message in red naming `notes`
   and `main`, Git's output in grey (at most three lines, with `Show more` when there is
   more; `Show more` shows all of it and becomes `Show less`), an accent
   `Show in operation log`, a `Force push…` button, and a small × at the top right whose
   tip reads `Dismiss`. The bell now carries `1`. The force confirmation also opens by
   itself; press **Cancel** on it here and at each **Push** below.
2. [ ] **The status bar.** At the same moment the right end of the status bar showed the
   failure: the cross mark and the message in red, and its background flashed red once,
   briefly, with the text still readable. It does not keep flashing.
3. [ ] **The same failure again.** Press **Push** again. There is still one card, now with
   `×2` beside its message, and the status bar flashes once more. The bell still says `1`.
4. [ ] **Dismissed, and opened from the status bar.** Press the card's ×: the card goes,
   and nothing else in the window moves. Click the failure in the status bar: the same card
   opens upward from it, with the same buttons. Press **Esc**: it closes, and the focus
   ring is on the status bar's failure. Click it again, then click in the graph: it closes.
5. [ ] **Information leaves by itself.** In Terminal run `echo two >> n.txt`. In the right
   panel stage `n.txt`, then press ⌘Z and confirm if asked. A card `Undone: …` appears
   above the corner, with a cyan dot in a ring instead of the cross, and goes by itself
   after about six seconds. Do it again (stage, ⌘Z) and keep the pointer on the new card:
   it stays while the pointer is on it, and goes about six seconds after the pointer leaves.
6. [ ] **The inbox.** Click the bell. A panel opens under it, over the graph's top right,
   titled `Notifications`, with a `Clear all` button. It lists every notification of this
   session, newest first: the `Undone: …` lines and the refused push, each with its time
   (hours and minutes, as `16:26`); the refused push also names `notes` and still offers
   `Force push…` and `Show in operation log`. The count on the bell has gone. Press
   **Esc**: the panel closes and the focus ring is on the bell. Open it again and click in
   the graph: it closes.
7. [ ] **Removing and clearing.** Open the inbox. Press the × of one `Undone: …` line: that
   line goes (it does not come back as a card). Press `Clear all`: the panel says
   `No notifications.`. Click the bell to close it.
8. [ ] **The palette.** Press ⌘K, type `notif`, and choose `Show notifications`: the inbox
   opens. Press **Esc**.
9. [ ] **With a dialog open.** Press **Push**: a card appears, and the confirmation opens by
   itself and the window behind it dims. The card stays in
   the bottom-right corner, above the dimming, not dimmed. Click the card's ×: the card
   goes and the confirmation still has the focus (press **Tab**: the focus moves between
   the dialog's own buttons). Press **Cancel**.
10. [ ] **VoiceOver.** Turn VoiceOver on (Cmd+F5). Press **Push**: VoiceOver reads the
    refusal once. Move to the bell with VoiceOver: it is read as `Notifications, 1 unread`
    (or the number there is). Open the inbox and the status bar's card: VoiceOver reads
    them when you move through them, and does not announce the failure again by itself.
    Press **Push** once more, so a live error card shows with Git's output cut, and press
    `Show more` on that card: note whether VoiceOver reads the whole card again. Turn
    VoiceOver off.
11. [ ] **Reduced motion.** Open the inbox once (so the failure is read) and close it. Turn
    on **System Settings → Accessibility → Display → Reduce motion**. Press **Push**: the
    status bar shows the cross and the red message without any flash. Turn
    **Reduce motion** off again.
12. [ ] **The light theme.** In **Settings** (⚙) choose **Light** and close Settings. Press
    **Push**: the card's red message, grey output and cyan links are easy to read on it, and
    so is the status bar's flash. Open the inbox: its lines and the count on the bell
    (before opening) are easy to read. Choose **Dark** again in Settings.

Close `notes`'s tab.

## 27. The light theme

In **Settings** (⚙) choose **Light** and close Settings. Go to `look`'s tab.

1. [ ] Repeat section 1 (bars across the panes).
2. [ ] Repeat section 5 (selection against bands).
3. [ ] Repeat section 7 (focus).
4. [ ] Repeat section 19, steps 1 and 8 (the hover card): its pills are as easy to read
   as the row's.
5. [ ] Repeat section 11 (kind letters). Also move the pointer over an added file's line:
   its `A` stays easy to read.
6. [ ] Click the working row. Its sentence (or `No changes`) is easy to read on the
   selected row.
7. [ ] Repeat section 22, step 8 (the current branch's line): `main` and its bold name
   are as easy to read on the tint as the other lines.
8. [ ] Open `act` again and look at the chip on `origin`'s line (close its tab after): the
   `active` chip is as easy to read as the `HEAD` chip, on the line and on a hovered line.
9. [ ] The ring and the mark of a drop. Drag the divider in the heading line as far right
   as it goes. Press on the `v1` pill and drag it onto the `typo-for-play-gy` pill,
   holding the button: the accent ring round it is easy to see. Move onto
   `typo-for-play-gy` under `LOCAL`: its outline and tint are easy to see. Press **Esc**,
   let go, and drag the divider back.

Choose the theme you had in Settings.

## 28. The gates

Quit GitPerseus (Cmd+Q) and close every other app you can, so the machine is quiet. In
Terminal, in the project folder, run each script below once and write its last lines next
to its box. Each prints every run and says whether it passed.

1. [ ] `scripts/measure-stage.sh`: it passes (stage visible under 100 ms).
2. [ ] `scripts/measure-scroll.sh`: it passes (0 blank rows, at least 95% of frames on
   time, first rows and the 2,000-line diff within their limits).
3. [ ] `scripts/measure-launch.sh`: it passes (median launch under 1,000 ms).
4. [ ] `scripts/measure-memory.sh`: it passes (idle memory under 250 MB).

When done: put **Show scroll bars** back as it was in **System Settings → Appearance**,
quit GitPerseus and delete `~/Desktop/perseus-smoke-11`.

# Milestone 15 smoke check: selection

This checks what only the real window shows of selection: text that selects only where it is
typed or copied, a run of commits in the graph made by Shift+click, by a drag and from the
keyboard, a run kept while the graph is read again, the run's menu, cherry-picking, squashing
and dropping a run, and dragging a commit or a run to a branch. It takes about an hour. Tick
each box when you see what it describes. If something looks different, write down what you
saw next to the step.

Each step is one thing to do and one thing to see. Do the sections in order: each starts
from where the one before it left the repository.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build`. Start
  `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock, not from a terminal.
  Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- VoiceOver (Cmd+F5) for the steps that name it.
- Your own Git identity (`user.name`, `user.email`): what GitPerseus commits in this walk (the
  cherry-picked commits, the rebased ones) follows your Git settings, as any commit you make in
  the app does.
- Repositories made for this session, in a folder of their own. Copy these lines into
  Terminal as they are. They stop without touching anything if `~/sel-smoke` exists already
  (remove it first, or move it away). They run in a subshell, so nothing they set stays in
  your shell. They also make `~/sel-smoke/g`, a `git` that commits as "Smoke Test" with no
  signing and no hooks: the terminal lines of this list use it, so their commits do not
  depend on your global settings. Nothing is pushed anywhere.

  ```sh
  if [ -e ~/sel-smoke ]; then echo "~/sel-smoke exists: remove it first"; else (
  mkdir ~/sel-smoke && cd ~/sel-smoke &&
  printf '#!/bin/sh\nexec git -c user.name="Smoke Test" -c user.email=smoke@example.invalid -c commit.gpgsign=false -c tag.gpgsign=false -c core.hooksPath=/dev/null "$@"\n' > g &&
  chmod +x g &&
  ./g init -q -b main second && ./g -C second commit -q --allow-empty -m one &&
  ./g init -q -b main repo && cd repo &&
  on() { export GIT_AUTHOR_DATE="2026-12-$1T12:00:00Z" GIT_COMMITTER_DATE="2026-12-$1T12:00:00Z"; } &&
  put() { printf "$2" > "$1" && ../g add "$1" && ../g commit -qm "$3"; } &&
  on 01 && put notes.txt 'line 1\nstate: start\nline 3\n' First &&
  on 02 && put second.txt 'second\n' Second &&
  on 03 && put third.txt 'third\n' Third && ../g branch topic &&
  on 04 && ../g switch -q topic && put same.txt 'same\n' "Topic one" &&
  on 05 && ../g switch -q main && put fourth.txt 'fourth\n' Fourth &&
  on 06 && ../g switch -q topic && put topic2.txt 'topic 2\n' "Topic two" &&
  on 07 && ../g switch -q main && put fifth.txt 'fifth\n' Fifth &&
  on 08 && ../g switch -q topic && put notes.txt 'line 1\nstate: topic\nline 3\n' "Topic three" &&
  on 09 && ../g switch -q main && put sixth.txt 'sixth\n' Sixth && ../g branch side &&
  on 10 && ../g switch -q topic && put topic4.txt 'topic 4\n' "Topic four" &&
  on 11 && ../g switch -q side && put side.txt 'side\n' Side &&
  on 12 && ../g switch -q main && ../g merge -q --no-ff --no-edit side && ../g branch -q -d side &&
  on 13 && printf 'same\n' > same.txt && ../g add same.txt && put notes.txt 'line 1\nstate: main\nline 3\n' Eighth &&
  ../g switch -q --orphan long && i=1 &&
  while [ $i -le 250 ]; do
    GIT_COMMITTER_DATE="$((1793491200 + i * 60)) +0000" GIT_AUTHOR_DATE="$((1793491200 + i * 60)) +0000" ../g commit -q --allow-empty -m "Long $i" || break
    i=$((i + 1))
  done && [ $i -gt 250 ] &&
  ../g switch -q main &&
  echo "ready: ~/sel-smoke/repo and ~/sel-smoke/second" ); fi
  ```

  `repo` is on `main`, with nothing uncommitted. Its graph, newest row first (the rows are
  dated so that `main`'s and `topic`'s interleave):

  ```
  Eighth                 main
  Merge branch 'side'    main (a merge: its second parent is Side)
  Side
  Topic four             topic
  Sixth                  main
  Topic three            topic
  Fifth                  main
  Topic two              topic
  Fourth                 main
  Topic one              topic
  Third                  main (topic starts here)
  Second                 main
  First                  main
  Long 250               long (250 commits on one line, no shared history)
  …
  Long 1
  ```

  `main` holds 8 commits along its first parents: `First` to `Eighth`. `topic` holds `Topic
  one` to `Topic four` on `Third`. `Topic one` adds `same.txt` with the content `Eighth` gives
  it too, so its change is already on `main`. `Topic three` and `Eighth` change the same line
  of `notes.txt` differently, so `Topic three` conflicts on `main`. `second` is a repository
  with one commit, to open in another tab.

- When you are done: `rm -rf ~/sel-smoke`.

## 1. Text

1. [ ] Open `~/sel-smoke/repo`. Press in an empty part of the toolbar and drag across its
   captions; press in an empty part of the tab bar and drag across the tab's title; press in the
   empty space below the left panel's lists and drag up across the names and `LOCAL`. Nothing
   highlights, and the pointer stays an arrow over all of it.
2. [ ] Click `Eighth` in the graph. In the details panel, drag across the names in its list of
   files. Nothing highlights.
3. [ ] Drag across the chips `All`, `Current branch` and `Mine` above the graph: no text
   highlights. Double-click the word `All`: nothing highlights.
4. [ ] With `Eighth` still selected (the focus in the graph), press ⌘A. Nothing in the window
   highlights.
5. [ ] With the focus still in the graph, choose Edit > Select All in the menu bar (the Edit
   menu is the one Tauri gives every app). Nothing in the window highlights.
6. [ ] Press `← Working changes` above the details. Click in `Summary` and type `hello
   world`. The caret moves with Left and Right; Shift+Left selects a letter; a double click
   selects `world`; a drag selects part of it. ⌘A selects only the field's text. Delete it.
7. [ ] Do the same in `Description`: typing, the caret and selecting work as in step 6. Delete
   what you typed.
8. [ ] Click in the search box (`Search messages, authors, ids`) and type `Topic`. A drag
   selects part of it, ⌘A selects only its text. Delete it.
9. [ ] Press the plus beside `REMOTE` (`Add remote`). Drag across the labels `Name` and `GitHub
   address`: nothing highlights. In `Name`, typing, the caret and selecting work as in step 6.
10. [ ] In `GitHub address` type `http://github.com/a/b` and wait a moment (the address is
    checked once typing stops). Under the field, in the danger colour: `This address cannot be added: GitHub addresses use https://, not http://.` Drag
    across it: the text highlights. Press Cancel.
11. [ ] Click `Eighth`, then `notes.txt` in its list of files: its diff opens. Drag across two
    of its lines: they highlight. Press ⌘A: the diff's text highlights, and nothing outside the
    diff does. Press ⌘C. Press Escape to close the diff.
12. [ ] Press `Terminal` in the toolbar. In the terminal run `pbpaste`: it prints the diff's
    text you copied. Run `echo hello` and drag across `hello`: it highlights.
13. [ ] Click `Eighth`. The details show `Eighth`, the line `Smoke Test <smoke@example.invalid>
    · ` and the date, then the full 40-character id followed by ` ← ` and the 7 characters of
    its parent. In the terminal, `~/sel-smoke/g -C ~/sel-smoke/repo rev-parse main` prints the
    same 40 characters. Drag across the message, the author line and the id: each highlights.
14. [ ] Triple-click the id line and press ⌘C. In the terminal run `pbpaste`. It prints one
    line: the 40 characters of the id, ` ← ` and the 7 characters of the parent (the id and its
    parents are one line of text). If WebKit's triple click took something else, write down
    what it printed.
15. [ ] In a terminal: `touch ~/sel-smoke/repo/.git/index.lock`. Double-click `topic` under
    `LOCAL`. An error notice: `Git could not lock the index: the file index.lock exists.
    Another Git process may be running in this repository; if none is, delete index.lock and
    try again.`, with Git's output under it (`fatal: Unable to create …`). (This message was
    read in the code, not yet seen: if the notice says something else, write it down.) Drag across Git's
    output: it highlights; ⌘C copies it. Then `rm ~/sel-smoke/repo/.git/index.lock`.
16. [ ] Double-click `topic` under `LOCAL` again: you are on `topic`. Press ⌘Z: the undo
    dialog `Undo: Switch to topic` lists its commands. Drag across them: they highlight. Press
    `Undo`: you are on `main` again.
17. [ ] Open `Operation log` in the bottom panel. Click the newest `git switch` line: it opens.
    Its first line is `$ ` and the command, then Git's output. Drag across both: they
    highlight. The line you clicked (the command in the row itself) does not highlight.

## 2. A run by Shift+click

1. [ ] Click `Third`, then Shift+click `First`. `Third`, `Second` and `First` are drawn as
   selected. The details show `3 commits selected` and the three, newest first, each with its
   7-character id, its summary, `Smoke Test` and the date. No diff.
2. [ ] Shift+click `Third` (the commit you started from): only `Third` is selected; the details
   show its own details again.
3. [ ] With `Third` selected, Shift+click `Topic two` (above it, on `topic`). `Topic two`,
   `Topic one` and `Third` are selected; `Fourth`, between them, is not.
4. [ ] Click `Sixth`, then Shift+click `Fourth`. `Sixth`, `Fifth` and `Fourth` are selected;
   `Topic three` and `Topic two`, between them, are drawn as not selected.
5. [ ] Click `Sixth`, then Shift+click `Topic three` (just below it, on the other line). Nothing
   more is selected: `Sixth` stays selected alone.
6. [ ] Click `Fourth`, then Shift+click `Topic three` (above it, on the other line). `Fifth`
   and `Fourth` are selected: the run goes up `Fourth`'s own line as far as that row.
7. [ ] Click `Eighth`, then Shift+click `Fifth`. `Eighth`, `Merge branch 'side'`, `Sixth` and
   `Fifth` are selected (`4 commits selected`); `Side`, `Topic four` and `Topic three` are not.

## 3. A run by drag

1. [ ] Click `Eighth`. Press on `Sixth` (not selected) and move down slowly to `Fourth`. As the
   pointer enters each row the run follows it, row by row: first `Sixth` and `Fifth`, then
   `Fourth` too. `Topic three` and `Topic two` stay unselected. The pointer stays an arrow and
   no text highlights. Let go: `3 commits selected`. Write down whether the run follows the
   pointer smoothly.
2. [ ] Press on `Fifth`, which is selected now, and move a little: that drags the run (a chip
   `3 commits` follows the pointer). With the button still held, press Escape: the chip goes.
   Let go: nothing is dropped, and the run is still selected.
3. [ ] Click `Eighth`. Press on `Topic three` and move up to `Topic four`, then back down to
   `Topic two`: the run follows both ways (`Topic four` and `Topic three`, then `Topic three`
   and `Topic two`).
4. [ ] Click `Eighth`. Press on `Long 249` and move down to the graph's bottom edge, holding the
   button. The graph scrolls down by itself while the pointer is near the edge, faster the
   farther past it. The run grows as the rows pass. Write down whether the speed feels right.
5. [ ] Keep going until the run stops growing: the details show `200 commits selected` and `A
   selection holds at most 200 commits.` Move back up to the top edge: the graph scrolls up and
   the run shrinks. Let go.
6. [ ] Click `Eighth`. Press on `Sixth`, drag down to `Fifth`, then out of the window with the
   button held, then back to `Fourth`: the run follows the pointer again once it is back. Let
   go inside the window: the run stays.
7. [ ] Click `Eighth`. Press on `Sixth`, drag down to `Fourth`, then out of the window and let
   go there. Come back without pressing: the run `Sixth` to `Fourth` stays, and moving the
   pointer over the graph changes nothing. (If only `Sixth` is selected, the window did not get
   the release: write it down.)
8. [ ] Click `Eighth`. Press on `Sixth`, drag down to `Fourth`, and with the button still held
   press Escape. Only `Sixth` is selected. Let go: still only `Sixth`.
9. [ ] Click `Eighth`. Press on `Sixth`, drag down to `Fourth`, and with the button still held
   press ⌘Tab to another app. Let go, and come back to GitPerseus: only `Sixth` is selected, and
   moving the pointer over the graph selects nothing.

## 4. Keys

Turn VoiceOver on for this section.

1. [ ] Click `Sixth`. Press Shift+Down: `Sixth` and `Fifth` are selected (`Topic three` is not).
   VoiceOver says `2 commits selected`.
2. [ ] Shift+Down: `Fourth` joins (`3 commits selected`). Shift+Up: back to `Sixth` and
   `Fifth`. Shift+Up: `Sixth` alone; VoiceOver says `Sixth`.
3. [ ] Shift+Up: `Merge branch 'side'` and `Sixth`. Shift+Up: `Eighth` joins (`3 commits
   selected`). Shift+Up again: nothing changes (`Eighth` is the newest).
4. [ ] Press Escape: `Sixth` alone; VoiceOver says `Sixth`.
5. [ ] Hold Shift and press Down five times as fast as you can: `Sixth` to `First` are selected
   (`6 commits selected`): every press counted.
6. [ ] Click `First`, press Shift+Down: nothing changes (`First` has no parent; `Long 250`
   below it is another line).
7. [ ] Click `Long 250` and hold Shift+Down. The run grows one commit at a time and the graph
   scrolls so that its far end stays in view. Let go.
8. [ ] Scroll back up, click `Long 250`, scroll to the bottom and Shift+click `Long 1`.
   VoiceOver says `200 commits selected. A selection holds at most 200 commits.` Turn
   VoiceOver off.

## 5. Kept

1. [ ] Click `Long 120`, then Shift+click `Long 100`: `21 commits selected`. In a terminal,
   make a commit on `topic` without switching to it: `~/sel-smoke/g -C ~/sel-smoke/repo
   update-ref refs/heads/topic "$(~/sel-smoke/g -C ~/sel-smoke/repo commit-tree -p topic -m
   Elsewhere 'topic^{tree}')"`. The graph is read again: a row `Elsewhere` is now at the top,
   and the run is still `Long 120` to `Long 100`, drawn on those rows and no other.
2. [ ] Take the commit back: `~/sel-smoke/g -C ~/sel-smoke/repo branch -f topic topic~1`. The
   row `Elsewhere` goes; the run stays.
3. [ ] In the terminal type `sleep 5; ~/sel-smoke/g -C ~/sel-smoke/repo update-ref
   refs/heads/topic "$(~/sel-smoke/g -C ~/sel-smoke/repo commit-tree -p topic -m Elsewhere
   'topic^{tree}')"` and press Return. Within the five seconds, press on `Long 150` in the
   graph and drag down slowly, holding the button past the five seconds. When the commit
   lands, the run keeps following the pointer, and no row outside it is drawn as selected. Let
   go: the run stays.
4. [ ] Take the commit back: `~/sel-smoke/g -C ~/sel-smoke/repo branch -f topic topic~1`.
5. [ ] Click `Sixth`, then Shift+click `Fourth`. Choose `Current branch` above the graph: the
   `topic` rows go, and `Sixth`, `Fifth` and `Fourth` stay selected. Choose `All`: they are
   still selected.
6. [ ] Open `~/sel-smoke/second` in another tab, then go back to the `repo` tab: only `Sixth`
   is selected, with its own details.

## 6. The menu

1. [ ] Click `Sixth`, then Shift+click `Fourth`. Right-click `Fifth`. The menu holds
   `Cherry-pick 3 commits`, a separator, `Squash 3 commits…`, `Drop 3 commits…`, `Rebase
   interactively from here…`, a separator, `Copy 3 commit ids`. All are enabled. Press Escape.
2. [ ] Press Shift+F10: the same menu opens below `Fourth`'s row. Press Escape.
3. [ ] Press ⌘K and type `commits`: among what the palette lists are the run's entries
   (`Cherry-pick 3 commits`, `Squash 3 commits…`, `Drop 3 commits…`, `Copy 3 commit ids`).
   Press Escape.
4. [ ] Right-click `Fifth` and choose `Copy 3 commit ids`. In GitPerseus's terminal press ⌘V: three
   lines of 40 characters appear at the prompt. Press Ctrl+C. Run `~/sel-smoke/g -C
   ~/sel-smoke/repo log --format=%H -3 main~2`: the same three ids, in the same order (`Sixth`
   first).
5. [ ] Right-click `Topic three` (outside the run): the run goes, `Topic three` alone is
   selected, and its own menu opens (`Cherry-pick` and its 7 characters first). Press Escape.
6. [ ] Click `Eighth`, then Shift+click `Sixth` (the merge is in the run). Right-click it:
   `Cherry-pick 3 commits` is greyed out with the tip `These commits include a merge.`;
   `Squash 3 commits…`, `Drop 3 commits…` and `Rebase interactively from here…` are greyed out
   with the tip `These commits include a merge. GitPerseus does not rebase merges interactively.`;
   `Copy 3 commit ids` is enabled. Press Escape.
7. [ ] In a terminal: `~/sel-smoke/g -C ~/sel-smoke/repo switch -q topic`. Click `Topic four`,
   then Shift+click `Topic three`, and right-click it: `Drop 2 commits…` is greyed out with the
   tip `These are the newest commits of topic. Reset topic to the commit below them instead.`;
   the other entries are enabled. Press Escape.
8. [ ] Click `Topic three`, then Shift+click `Topic two`, and right-click it: `Drop 2 commits…`
   is enabled. Press Escape.
9. [ ] In a terminal: `~/sel-smoke/g -C ~/sel-smoke/repo switch -q --detach`. Right-click the
   run: `Squash 2 commits…`, `Drop 2 commits…` and `Rebase interactively from here…` are
   greyed out with the tip `HEAD is not on a branch. Switch to a branch to rebase its commits
   interactively.`; `Cherry-pick 2 commits` is enabled. Press Escape. Then
   `~/sel-smoke/g -C ~/sel-smoke/repo switch -q main`.

## 7. Cherry-pick a run

1. [ ] Double-click `topic`'s name in the graph: you are on `topic`. Click `Sixth`, then
   Shift+click `Fourth`, right-click, and choose `Cherry-pick 3 commits`. The left end of the status bar says
   `Cherry-picking 3 commits`. One receipt; in `Operation log`, one timeline row `Cherry-pick
   3 commits`. `topic` now has `Sixth`, `Fifth` and `Fourth` on top of `Topic four`.
2. [ ] Press ⌘Z: the undo dialog says `Undo: Cherry-pick 3 commits`. Press `Undo`: all three
   are gone from `topic`, and the notice says `Undone: Cherry-pick 3 commits`.
3. [ ] Double-click `main`'s name in the graph: you are on `main`. Click `Topic four`, then
   Shift+click `Topic two` (`Topic four`, `Topic three`, `Topic two`), and choose `Cherry-pick 3
   commits`. `Topic two` lands, then `Topic three` conflicts. The banner: `The cherry-pick
   stopped. 1 conflicted file left: resolve each one in the working changes, then continue.
   Sides: “Current branch” and “Incoming change”.`, with `Continue` (greyed out, tip `Resolve 1
   conflicted file first`), `Skip` and `Abort`.
4. [ ] Open `notes.txt` from the working changes, and choose `Side by side` in the conflict
   editor's bar. In the pane of either side, drag across a line: it highlights. Click in that
   pane and press ⌘A: nothing highlights (known, not done: the design records it).
5. [ ] Press `◂ Take` beside the block in the right pane (`Incoming change`), then `Save and
   mark resolved`. `Continue` is enabled. (Taking the left pane's side would leave `Topic
   three` with no change, and Git would stop again at it as empty.)
6. [ ] Press `Continue`: `Topic four` lands after `Topic three`, and the banner goes. `main`
   has `Topic four`, `Topic three` and `Topic two` on top of `Eighth`.
7. [ ] Press ⌘Z: the undo dialog says `Undo: Cherry-pick 3 commits`. Press `Undo`: `main` is
   at `Eighth` again (`~/sel-smoke/g -C ~/sel-smoke/repo log --oneline -1 main` prints
   `Eighth`), with nothing in progress.
8. [ ] Click `Topic two`, then Shift+click `Topic one`, and choose `Cherry-pick 2 commits`. An
   error notice that begins `git cherry-pick failed: ` with Git's own words and ends `The
   cherry-pick is still in progress: continue or abort it.` (read in the code; Git's words in
   the middle depend on its version: write down what they are); Git's output under it says the
   cherry-pick is now empty. The banner: `The cherry-pick stopped. Nothing is conflicted. Git
   may have stopped because the commit became empty or a hook failed: Continue to commit what
   is staged, Skip to leave out the commit it stopped at, or Abort to end the cherry-pick.`
9. [ ] Press `Skip`. The confirmation `Skip this commit of the cherry-pick?`; press `Skip
   commit`. `Topic two` lands on `main`, and the banner goes.
10. [ ] Press ⌘Z: `Undo: Cherry-pick 2 commits` (the Skip joined the cherry-pick's own step, so
    one undo takes `Topic two` back too). Press `Undo`: `main` is at `Eighth` again.

## 8. Squash and drop

1. [ ] Double-click `topic`'s name in the graph: you are on `topic`. Click `Topic three`, then
   Shift+click `Topic two`, right-click, and choose `Squash 2 commits…`. The dialog `Rebase 3
   commits of topic` opens: `Topic four` is `Pick`, `Topic three` is `Squash`, `Topic two` is
   `Pick`. Under `Topic two` its field holds the joined message: `Topic two`, a blank line,
   `Topic three`. At the bottom: `Result: 2 commits.`
2. [ ] Press `Rebase`. One receipt; the timeline row `Rebase 3 commits of topic interactively`.
   `topic` is now `Topic four`, `Topic two`, `Topic one` on `Third`; `Topic two`'s details show
   the joined message.
3. [ ] Press ⌘Z: `Undo: Rebase 3 commits of topic interactively`. Press `Undo`: `Topic three` is
   back.
4. [ ] Click `Topic three`, then Shift+click `Topic two`, and choose `Drop 2 commits…`. The
   dialog: `Topic three` and `Topic two` are `Drop` and struck through, `Topic four` is `Pick`;
   `Result: 1 commit.` Press `Rebase`: `topic` is `Topic four`, `Topic one` on `Third`.
5. [ ] Press ⌘Z and `Undo`: `Topic three` and `Topic two` are back.
6. [ ] Click `Fifth`, then Shift+click `Fourth` (commits of `main`, not of `topic`), and choose
   `Squash 2 commits…`. The dialog `Rebase interactively` opens with `That commit is not on the
   current branch.` in place of the list. Press Cancel.
7. [ ] Click `Fourth`, then Shift+click `Third` (`Third` is on `topic`, `Fourth` is not), and
   choose `Drop 2 commits…`. The dialog `Rebase interactively` opens with `These commits are
   not all on the current branch.` in place of the list. Press Cancel.
8. [ ] Double-click `main`'s name in the graph: you are on `main`.

## 9. Drag

1. [ ] Click `Sixth`. Press on it again and drag it onto `topic`'s name on `Topic four`'s row.
   The chip shows `Sixth`'s 7 characters and `Sixth`; over the name it shows the 7 characters,
   ` → ` and `topic`. Let go:
   the menu holds `Switch to topic, then cherry-pick` and `Switch to topic, then revert`, each
   with `Sixth`'s 7 characters. Press Escape.
2. [ ] Click `Topic two`, then Shift+click `Topic one`. Press on `Topic two` and drag the run
   onto `main`'s name on `Eighth`'s row: the chip says `2 commits → main`. Let go: the menu
   holds `Cherry-pick 2 commits`. Press Escape.
3. [ ] Click `Sixth`, then Shift+click `Fourth`. Press on `Fifth` and drag the run onto
   `topic`'s name: `3 commits → topic`. Let go: the menu holds `Switch to topic, then
   cherry-pick 3 commits`. Choose it: two receipts, `Switch to topic` and `Cherry-pick 3
   commits`; you are on `topic`, with `Sixth`, `Fifth` and `Fourth` on top of `Topic four`.
4. [ ] Press ⌘Z and `Undo` (`Undo: Cherry-pick 3 commits`), then ⌘Z and `Undo` again (`Undo:
   Switch to topic`): you are on `main`, and `topic` ends at `Topic four`.
5. [ ] Click `Eighth`. Press on `Topic two` (not selected) and drag it onto `topic`'s name: no
   chip follows the pointer; the rows are selected as you pass (`Topic four`, `Topic three`,
   `Topic two`). Let go: no menu opens.

## 10. Gates

- [ ] `npm run check` exits 0.
- [ ] `cargo bench -p perseus-core --bench graph -- --gate` reports every gate `PASS`, the two
  `run 50000 to 52000 (slowest call)` and `run 52000 to 50000 (slowest call)` among them.
- [ ] With the screen unlocked, `scripts/measure-scroll.sh` passes (0 blank rows, at least 95%
  of frames on time, first rows and the 2,000-line diff within their limits). The script opens
  its own fixture and scrolls it by itself, so no run can be selected during it: scrolling with
  a run selected is section 3, steps 4 and 5, and section 4, step 7.

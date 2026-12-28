# Milestone 9 smoke check: the graph's scope chips (All, Current branch, Mine)

This checks what only the real window shows of the scope chips above the graph: their
look in both themes and at the smallest window, what each scope shows against what Git
says, the keyboard, the focus rings and VoiceOver, Mine without `user.email`, a branch
clicked outside the scope, the speed on a large repository, a rebase, tabs and restarts,
the palette, Mine's lines, and the search words on a cut history. It takes about fifty
minutes. Tick each
box when you see what it describes. If something looks different, write down what you saw
next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- The large fixture for section 6: in the project folder, `npm run fixtures` (it builds
  `target/fixtures/history`, 100,000 commits). Do not change anything in it.
- VoiceOver (Cmd+F5) for section 3.
- Three small repositories made for this session. Copy these lines into Terminal as they
  are. They set the repositories' own `user.name` and `user.email`, so your global Git
  settings are not used or changed.

  ```sh
  mkdir -p ~/Desktop/perseus-smoke-9 && cd ~/Desktop/perseus-smoke-9

  # work: a branch with an upstream, ahead 1 and behind 1, other branches and authors.
  git init -q --bare -b main origin.git
  git init -q -b main work && cd work
  git config user.name "Smoke Me" && git config user.email me@example.com
  git remote add origin ../origin.git
  echo one > a.txt && git add a.txt && git commit -qm "Start"
  git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Ann on main"
  git push -q -u origin main
  git switch -q -c other HEAD~1
  git -c user.name=Bob -c user.email=bob@example.com commit -q --allow-empty -m "Bob on other"
  git switch -q -c feat main
  git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Ann on feat"
  git -c user.email=ME@Example.COM commit -q --allow-empty -m "Me on feat, upper-case e-mail"
  git tag v-feat
  git switch -q main
  echo remote > a.txt && git commit -qam "Remote work" && git push -q && git reset -q --hard HEAD~1
  echo local > a.txt && git commit -qam "Local work"
  cd ..

  # long: 151 commits by Bot on main, and an old commit on a branch HEAD does not reach.
  git init -q -b main long && cd long
  git config user.name "Smoke Me" && git config user.email me@example.com
  git switch -q --orphan old-line
  GIT_AUTHOR_DATE=2000-01-01T00:00:00 GIT_COMMITTER_DATE=2000-01-01T00:00:00 \
    git -c user.name=Bot -c user.email=bot@example.com commit -q --allow-empty -m "Ancient"
  git tag ancient
  git switch -q --orphan main
  for i in $(seq 1 151); do
    git -c user.name=Bot -c user.email=bot@example.com commit -q --allow-empty -m "Filler $i"
  done
  cd ..

  # mine: two of your commits that are parent and child (a drawn line), someone else's
  # commit between two of yours (a gap), then 120 more of yours (a cut history at 100).
  git init -q -b main mine && cd mine
  git config user.name "Smoke Me" && git config user.email me@example.com
  git commit -q --allow-empty -m "Mine 1"
  git commit -q --allow-empty -m "Mine 2"
  git -c user.name=Ann -c user.email=ann@example.com commit -q --allow-empty -m "Ann between"
  git commit -q --allow-empty -m "Mine 3"
  for i in $(seq 1 120); do git commit -q --allow-empty -m "Mine filler $i"; done
  cd ..
  ```

  In `work`, `main` is checked out and is 1 ahead of and 1 behind `origin/main`. Do not
  make a stash in either repository: `git log --all` below would then list it, and the
  graph does not.
- Before you start, open **Settings** (⚙) and write down the number in **Commits loaded
  per repository**. The limit is one setting for every repository and is saved; this
  check changes it, and you put it back at the end.

## 1. The chips' look

1. [ ] Open `work`. Above the graph, at the left of the bar and before the search field,
   are three chips: **All**, **Current branch**, **Mine**, in that order. **All** is
   chosen.
2. [ ] In **Settings** (⚙) choose **Light**. Close Settings. The chosen chip has a filled
   background, a heavier border and heavier text than the other two; the other two have
   a thin border and muted text. All three texts can be read.
3. [ ] Choose **Dark** in Settings and look again: the same marks, all three texts can be
   read, and the chosen chip's border is visible against the bar.
4. [ ] Without colour: in **System Settings → Accessibility → Display**, turn on
   **Use greyscale** (or squint at the bar). The chosen chip can still be told from the
   others by its filled background, heavier border and heavier text alone. Turn greyscale
   off again.
5. [ ] The bar at the smallest window. Click **Current branch**, type `work` in the search
   field and wait for the count ("2 matches in this branch"). Drag the window's corner to
   make it as small as it goes. The three chips, the search field and the count are all
   whole and usable: every chip's text can be read and clicked, you can click in the
   field and see what you type, and the count is not cut off. Nothing overlaps. Press
   **Esc** in the field, click **All**, and make the window large again.

## 2. Each scope against Git

Open a Terminal in `~/Desktop/perseus-smoke-9/work` for the `git` commands. Set the
limit to `1000` in Settings first if it is not. `work` is far below it, so "limited to the
newest N" changes nothing in steps 1 to 4; steps 5 to 7 check the limit.

1. [ ] **All** shows seven commits: Start, Ann on main, Bob on other, Ann on feat, Me on
   feat (upper-case e-mail), Remote work, Local work, and the labels `main`, `origin/main`,
   `feat`, `other` and `v-feat` on their commits. It matches
   `git log --oneline --all` (the same commits; the order may differ for commits made in
   the same second).
2. [ ] Click **Current branch**. The chip becomes the chosen one and the graph shows
   exactly: Local work, Remote work, Ann on main, Start; the line from Local work and the
   line from Remote work both join at Ann on main (ahead 1, behind 1). Bob on other and
   both feat commits are gone. It matches `git log --oneline HEAD @{upstream}`.
3. [ ] Click **Mine**. The graph shows exactly these four, in any order among commits
   made in the same second: Local work, Remote work, Me on feat (upper-case e-mail),
   Start. Me on feat is there although its e-mail is
   `ME@Example.COM`: case is ignored. It matches
   `git log --oneline --all -i --author=me@example.com`. No line joins two rows that are
   not parent and child: Me on feat is not joined to Start (Ann on feat is between them
   and is not shown).
4. [ ] Click **All**: the seven commits are back.
5. [ ] The limit. Open `long` in a second tab. In **Settings → Commits loaded per
   repository** type `100`, press **Enter**, and close Settings. In **All** the graph shows Filler 151 down to Filler 52 and,
   under the last row, "Showing the newest 100 commits. Change the limit in Settings." It
   matches `git log --oneline -n 100 --all` run in `long` (Ancient is not among them).
   Click **Current branch**: the same rows, and under the last row "Showing the newest
   100 commits of this branch. Change the limit in Settings."
6. [ ] **Mine with none of your commits among the newest N.** Still in `long` at a limit
   of 100, click **Mine**. The graph has no rows, and says "None of the newest 100
   commits are yours. Git knows you as me@example.com." Click **All**.
7. [ ] Mine with no commits of yours and the history not cut: in **Settings** set the
   limit back to `1000` and press **Enter**, then click **Mine** in `long`: "No commits
   here are yours. Git knows you as me@example.com." Click **All**, and set the limit to
   `100` again for section 5.

## 3. Keyboard and VoiceOver

1. [ ] In `work`, with **All** chosen, click in the graph, then press **Shift+Tab** (or
   **Tab**) until the focus ring is on the chips: it lands on **All**, the chosen chip,
   not on each chip in turn.
2. [ ] Press **Right**: focus and the choice move to **Current branch** and the graph
   changes to it. **Right** again: **Mine**. **Right** again: back to **All** (it wraps).
   **Left** goes the other way. **Down** and **Up** do the same as **Right** and **Left**.
3. [ ] Turn VoiceOver on (Cmd+F5) and Tab to the chips: VoiceOver says "Commits shown,
   radio group" and the chosen chip's name with "selected" (or "checked"), for example
   "All, selected, radio button, 1 of 3". Press **Right**: it reads the newly chosen chip
   as selected. Turn VoiceOver off.
4. [ ] The focus rings, by keyboard only, in **Light** and then in **Dark** (Settings ⚙).
   Tab to the chips: the chosen chip shows a ring of the accent colour that stands apart
   from its own border, with a gap between them, so the ring can be seen. Press **Right**
   to move to each other chip in turn: each shows the same ring while it has the focus.
   Then press **Tab** until the graph has the focus: a ring of the accent colour runs
   along the inside of the graph's area. Click a row with the pointer: no ring appears on
   the graph from the click alone.
5. [ ] VoiceOver and Mine with no rows. Go to `long` (any limit). Turn VoiceOver on, Tab
   to the chips and press **Right** until **Mine** is chosen: after the chip, VoiceOver
   says the graph's sentence ("None of the newest … commits are yours. Git knows you as
   me@example.com." or "No commits here are yours. …"). Press **Left** to **All**, then
   **Right** to **Mine** again: it says the sentence again. Turn VoiceOver off.

## 4. Mine without `user.email`

1. [ ] In the `work` Terminal run `git config user.email ""` (an empty value in the
   repository hides your global one). In GitPerseus close the `work` tab (its ×) and open
   `work` again. **Mine** is dimmed; hovering it shows the tooltip "Set user.email in
   Git to see your commits."; clicking it changes nothing. With VoiceOver on (Cmd+F5),
   move the VoiceOver cursor (Ctrl+Option+Right) onto **Mine**: after its name it reads
   "Set user.email in Git to see your commits." Turn VoiceOver off.
2. [ ] With the focus on **All**, press **Right** twice: the choice goes to **Current
   branch**, then wraps to **All**, skipping **Mine**.
3. [ ] Open the palette (**Cmd+K**) and type `graph`: "Graph: show my commits" is greyed.
   Move to it with the arrow keys or the pointer: when it is the active row, the reason
   "Set user.email in Git to see your commits." is shown at the right of the row. Press
   **Esc**.
4. [ ] Run `git config user.email me@example.com`, close the tab and open `work` again:
   **Mine** can be chosen.

## 5. A branch or tag clicked outside the scope

1. [ ] In `work`, click **Current branch**. In the branch list at the left, click
   `other` (under Local). The chosen chip changes to **All** by itself, the graph shows
   all seven commits, Bob on other is selected and in view, and a notice says "Showing all
   commits to show this one." (it leaves by itself after 6 seconds and waits in the inbox
   under the bell). It happens once: the chip stays on **All**.
2. [ ] Click **Current branch** again, then click `main` in the branch list: the scope
   stays **Current branch** and no notice appears (Local work is in it).
3. [ ] **A tag far older than the limit, while in Current branch.** Go to the `long` tab
   (the limit is 100 since section 2, step 7). Click **Current branch**. In the branch list click
   the tag `ancient` (under Tags). The chosen chip changes to **All**, then a notice says
   "That commit is older than the newest 100 commits loaded. Raise the limit in Settings
   to show it." (it leaves by itself after 6 seconds and waits in the inbox under the
   bell). No commit is selected. Wait ten seconds: nothing else changes, the chip
   stays on **All**, and no second notice appears.
4. [ ] Do the same with the branch `old-line` (under Local): click **Current branch**,
   then `old-line`: the same, once.

## 6. Speed on a large repository

1. [ ] Open `target/fixtures/history` (in the project folder). In **Settings** set the
   limit to `100000` and press **Enter**; wait for the graph to finish loading.
2. [ ] Click **Current branch**, then **All**, then **Mine** (if **Mine** is dimmed,
   use only the other two), then **All**, a second or two apart. Each change feels
   immediate: the old rows stay on screen until the new graph covers the view, and at no
   moment is the graph area blank.
3. [ ] Click the three chips quickly one after another, ending on **All**: the chip
   ends on **All** and the graph shows All's rows.
4. [ ] **All, Mine, All, quickly.** With **All** chosen, click **Mine** and then at once
   **All** again, before the **Mine** chip is shown as chosen (if **Mine** is dimmed, use
   **Current branch** instead). The chip ends on **All** and the graph shows All's rows;
   wait five seconds: it stays on **All**.
5. [ ] Set the limit back to `1000` in Settings and close the fixture's tab.

## 7. A rebase in Current branch

1. [ ] In `work`, click **Current branch** (Local work, Remote work, Ann on main, Start).
   In GitPerseus's terminal panel run `git rebase origin/main`: it stops on a conflict in
   `a.txt`. The graph now shows the history of `HEAD` alone: Remote work, Ann on main,
   Start; Local work is not shown, and the chip is still **Current branch**.
2. [ ] Run `git rebase --abort` in the terminal panel: the graph again shows Local work,
   Remote work, Ann on main, Start, with the two lines joining at Ann on main.

## 8. Tabs and restarts

1. [ ] Close the `long` tab. With `work` in **Current branch**, open `long` again: its
   tab starts in **All**. Click **Mine** in `long`. Switch to the `work` tab: still **Current
   branch**. Switch back: still **Mine**.
2. [ ] Quit GitPerseus (Cmd+Q) and start it again. Open both repositories if they are not
   open: each tab's chip is **All**.

## 9. The palette

1. [ ] In `work` with **All** chosen, open the palette (**Cmd+K**) and type `graph`: three
   rows, "Graph: show all commits", "Graph: show current branch", "Graph: show my
   commits". None shows a Git command on its right. "Graph: show all commits" is greyed;
   move to it with the arrow keys or the pointer: when it is the active row, the reason
   "Already shown." is shown at the right of the row.
2. [ ] Choose "Graph: show current branch": the palette closes, the chip changes to
   **Current branch**, and the graph changes as in section 2.
3. [ ] The commit heading. Open the palette and type `work`; wait a moment. The section
   over the matching commits (Local work, Remote work) is headed "Commits in this
   branch". Press **Esc**, click **Mine**, and do the same: "Your commits". Click **All**
   and do the same: "Commits".

## 10. Mine's lines, and the search words on a cut history

Open `mine` in a tab, with the limit at `1000`.

1. [ ] **A drawn line beside a gap.** Click **Mine** and scroll to the bottom. The last
   three rows are Mine 3, Mine 2, Mine 1; Ann between is not shown. A line joins Mine 2
   to Mine 1 (Mine 1 is Mine 2's parent). No line leaves Mine 3 downwards: its parent is
   Ann between, which is not shown, so there is a gap and Mine 3 is not joined to Mine 2.
   It matches `git log --oneline --graph -i --author=me@example.com` run in `mine`
   (the same commits).
2. [ ] **Not cut.** Still at `1000`: type `Mine` in the search field. In **All** the count
   is "123 matches"; in **Current branch** "123 matches in this branch"; in **Mine** "123
   matches in your commits". Open the palette (**Cmd+K**), type `Mine filler` and wait a
   moment, in each scope: the commit section is headed "Commits", "Commits in this
   branch", "Your commits". Press **Esc** each time.
3. [ ] **Cut.** In **Settings** set the limit to `100`, press **Enter**, close Settings.
   With `Mine` in the search field: in **All** the count is "100 matches in the newest 100
   commits"; in **Current branch** "100 matches in the newest 100 commits of this
   branch"; in **Mine** "100 matches in your commits among the newest 100". In the
   palette, with `Mine filler`, the heading is "Commits in the newest 100 commits",
   "Commits in the newest 100 commits of this branch", "Your commits among the newest
   100". Clear the search field, click **All**, and set the limit back to `1000`.

When done: in **Settings** put **Commits loaded per repository** back to the number you
wrote down, quit GitPerseus and delete `~/Desktop/perseus-smoke-9`.

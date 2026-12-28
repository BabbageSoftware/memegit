# Milestone 3 smoke check: working changes, staging and committing

About twenty-five minutes. Tick each box when you see what it describes. If
something looks different, write down what you saw next to the step.

You need:

- A Mac set to switch between Light and Dark in **System Settings → Appearance**.
- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; open it by
  double-clicking it in Finder.
- A small test repository, made by pasting these lines into Terminal (they create
  `perseus-smoke-3` on the Desktop; delete it afterwards):

```sh
mkdir -p ~/Desktop/perseus-smoke-3 && cd ~/Desktop/perseus-smoke-3 && git init -q
seq 1 20 > numbers.txt
printf 'first\nsecond' > no-newline.txt
printf 'keep me\n' > keep.txt
printf 'gone soon\n' > old-name.txt
git add . && git commit -qm "First commit"
# Unstaged changes of every kind.
sed -i '' -e 's/^3$/three/' -e 's/^15$/fifteen/' numbers.txt
printf 'first\nsecond changed' > no-newline.txt
rm keep.txt
printf 'brand new\n' > untracked.txt
mkdir -p new-folder && printf 'a\n' > new-folder/a.txt && printf 'b\n' > new-folder/b.txt
printf 'intent to add\nsecond line\n' > later.txt && git add -N later.txt
git mv old-name.txt new-name.txt
printf '<b>not bold</b>\n' > 'name with spaces.txt'
```

## The panel

- [ ] 1. Open `perseus-smoke-3` with **Open…**. With no commit selected in the
  graph, the right pane shows **Unstaged** and **Staged** lists with counts, and
  a commit message box at the bottom. Unstaged lists `keep.txt` (D),
  `later.txt` (A), `name with spaces.txt` (?), `new-folder/` (?),
  `no-newline.txt` (M), `numbers.txt` (M) and `untracked.txt` (?). Staged lists
  the rename as `old-name.txt → new-name.txt` (R).
- [ ] 2. Hover the A of `later.txt`: it says it was added with intent to add and
  none of its content is staged.
- [ ] 3. Click a commit in the graph: the right pane shows its details, with
  **← Working changes** at the top. Click that: the lists come back, and any
  message you had typed in the box is still there.
- [ ] 4. Switch Appearance to Dark and back: the panel, the dialog of step 13
  and the notices follow, in GitPerseus's own colours.

## Staging whole files

- [ ] 5. Click **+** on `untracked.txt`. Within a blink it moves to Staged; the
  counts change. Click **−** on it in Staged: it goes back to Unstaged.
- [ ] 6. Click **+** on `new-folder/`: Staged now lists `new-folder/a.txt` and
  `new-folder/b.txt`.
- [ ] 7. Click **−** on the rename in Staged: Unstaged now shows `old-name.txt`
  as deleted and `new-name.txt` as untracked; nothing is listed as staged for it.
  Stage both again with **Stage all**, then **Unstage all**: every file goes back.

## Staging lines

- [ ] 8. Click `numbers.txt`. Its diff opens in the centre, over the graph, headed
  `numbers.txt` and "Not staged". **Stage selected lines** is greyed out. Drag over the two lines of
  the first change (−3, +three) only, and press **Stage selected lines**. The
  button greys out briefly; then Staged lists `numbers.txt`, Unstaged still
  lists it, and the open diff now shows only the second change.
- [ ] 9. Line-staging twice in a row on one file: straight away select the
  remaining change (−15, +fifteen) and press **Stage selected lines** again. It
  works: `numbers.txt` leaves Unstaged.
- [ ] 10. Click `numbers.txt` in Staged: the diff is headed "Staged". Select the
  `+three` line only and press **Unstage selected lines**: Unstaged lists
  `numbers.txt` again, and the open Staged diff no longer shows `+three`.
- [ ] 10a. Whole hunks: unstage `numbers.txt` completely (**−** in Staged), then
  click it in Unstaged. Each change starts with a header line such as "Hunk 1 of 2 ·
  was lines 1–6, now lines 1–6", with a **Stage hunk** button at its right. Press
  **Stage hunk** on the second header: Staged lists `numbers.txt` and the open
  diff shows only the first change. Click `numbers.txt` in Staged: its header
  button reads **Unstage hunk**; press it and the file leaves Staged. While a
  staging runs, the header buttons are greyed out.
- [ ] 11. A file with no newline at the end: click `no-newline.txt` in
  Unstaged. The last lines are marked "no newline at end of file". Select the
  removed and added last lines and stage them: in a terminal,
  `git diff --cached no-newline.txt` shows the change and
  `\ No newline at end of file` exactly as Git would write it.
- [ ] 12. A file changed by another program between selecting and staging:
  click `numbers.txt` in Unstaged (unstage it first if needed) and select a
  changed line. Then, before pressing Stage, run
  `printf 'extra\n' >> ~/Desktop/perseus-smoke-3/numbers.txt` in Terminal and
  switch back to GitPerseus. Usually GitPerseus has noticed the change by then: the
  diff updates to show the `extra` line, your selection is cleared and
  **Stage selected lines** is greyed out. If your press beats that refresh, a
  notice says "The file changed. Refresh and select again." and the diff
  updates. Either way nothing was staged (Staged does not list `numbers.txt`
  for this), and selecting a line again and pressing Stage then works.

## Discarding

- [ ] 13. Click **↺** on `numbers.txt` in Unstaged. A dialog asks before
  discarding and says what is lost. It is marked "⚠ This cannot be undone.",
  and its **Discard** button is filled in the danger colour (crimson in Light,
  pink in Dark), unlike every other button. Focus is on **Cancel** (it has the
  focus ring). Press Return: the dialog closes and nothing changed. Click **↺**
  again and press Escape: same. Focus is back on the **↺** button each time.
- [ ] 13a. Click **↺** again and click **Discard** at once, within half a second
  of the dialog appearing: nothing happens (the button is not armed yet). Wait a
  moment and press Escape.
- [ ] 14. Click **↺** again, press Tab to move to **Discard**, press Return: the
  file's unstaged changes are gone (any staged lines stay staged).
- [ ] 15. Discard an intent-to-add file: click **↺** on `later.txt`. The dialog
  says discarding empties the file: its contents are lost, the empty file stays,
  still listed as added. Choose **Discard**. `later.txt` is still listed (A), and
  in Finder it is now an empty file — exactly what the dialog said.
- [ ] 16. Click **↺** on `untracked.txt` (unstage it first if it is staged): the
  dialog says it deletes the file from disk. Discard it: it is gone from the list
  and from Finder. Click **↺** on `keep.txt` (deleted): the dialog says it brings
  the file back; after **Discard** it is back on disk.
- [ ] 17. With the rename staged, run in Terminal
  `cd ~/Desktop/perseus-smoke-3 && rm new-name.txt && mkdir new-name.txt && touch new-name.txt/x`.
  Unstaged lists `new-name.txt` as deleted. Discard it: a notice explains that it
  is tracked as a file but is now a folder and that nothing was discarded; the
  folder and `x` are still there. Undo with `rm -r new-name.txt && git checkout -- new-name.txt`.

- [ ] 17a. Click **↺** on `untracked.txt` (re-create it with
  `printf 'x\n' > ~/Desktop/perseus-smoke-3/untracked.txt` if needed) and leave
  the dialog open. In Terminal run `rm ~/Desktop/perseus-smoke-3/untracked.txt`.
  Within a moment the dialog closes by itself, a notice says the file changed
  while you were deciding and nothing was discarded.

## Committing

- [ ] 18. With nothing staged, type a message: **Commit** stays greyed out. Stage
  one file: Commit becomes available. Clear the message, or type only spaces:
  it greys out again.
- [ ] 19. Type "Second commit" and press **Commit**. The staged list empties,
  the message box clears, and the graph shows the new commit on top.
- [ ] 20. Amend: tick **Amend last commit**. The message box fills with "Second
  commit" and the button reads **Amend**. Change the message to "Second commit,
  reworded" and press **Amend**: the graph's top commit now has the new message
  and there is still only one commit above "First commit".
- [ ] 21. A failed commit shows Git's output: in Terminal run
  `printf '#!/bin/sh\necho "<b>hook says no</b>"\necho second line\nexit 1\n' > ~/Desktop/perseus-smoke-3/.git/hooks/pre-commit && chmod +x ~/Desktop/perseus-smoke-3/.git/hooks/pre-commit`.
  Stage a file, type a message and press **Commit**. A notice appears with
  Git's output, `<b>hook says no</b>` shown as text (not bold) and
  `second line` on its own line. The message box keeps your message. Dismiss
  the notice with ×. Delete the hook afterwards
  (`rm ~/Desktop/perseus-smoke-3/.git/hooks/pre-commit`).
- [ ] 21a. Cancelling a local write: make a hook that waits, with
  `printf '#!/bin/sh\nsleep 60\n' > ~/Desktop/perseus-smoke-3/.git/hooks/pre-commit && chmod +x ~/Desktop/perseus-smoke-3/.git/hooks/pre-commit`.
  Stage a file, type a message and press **Commit**. The left end of the status
  bar shows "Committing" with a **Cancel** button; the other write buttons are
  greyed out. Press **Cancel**: it reads "Cancelling…", then within a few seconds
  the item goes, no failure notice appears, no commit was made (the graph's top
  commit is unchanged), the file is still staged and your message is still in
  the box. Delete the hook afterwards.

## Conflicts are shown

- [ ] 22. In Terminal, in `perseus-smoke-3`, commit everything, then run:
  `git switch -qc side && echo side > clash.txt && git add . && git commit -qm side && git switch -q - && echo main > clash.txt && git add . && git commit -qm main && git merge side`.
  A banner under the toolbar reads "The merge stopped. 1 conflicted file left:
  resolve each one in the working changes, then continue.", with **Continue**
  (greyed out), and **Abort**. The panel has a **Conflicted** list with
  `clash.txt`, with no stage or discard buttons on it. (Milestone 4 resolves
  conflicts.) Run `git merge --abort` afterwards: the banner goes.

## Starting from the Dock or Finder (the login shell's tools)

- [ ] 23. Pick a repository whose commit hook or signing setup needs a tool that
  is only on your login shell's PATH (for example a hook that runs a tool
  installed with Homebrew or a version manager, or `gpg` for signing). Quit
  GitPerseus. Start it from the Dock or by double-clicking `GitPerseus.app` in Finder
  — not from a terminal. Commit in that repository: the hook or signing runs and the
  commit succeeds.
- [ ] 24. Afterwards, in Terminal run
  `ps -axo pid,ppid,etime,command | grep "[_]perseus_env_"`. Nothing started
  since you opened GitPerseus is listed: no `_perseus_env_` process is left
  running.

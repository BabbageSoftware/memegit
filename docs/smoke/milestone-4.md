# Milestone 4 smoke check: branches, stash and conflicts

About forty minutes. Tick each box when you see what it describes. If something
looks different, write down what you saw next to the step.

You need:

- A Mac set to switch between Light and Dark in **System Settings → Appearance**.
- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; open it by
  double-clicking it in Finder.
- A test repository, made by pasting these lines into Terminal (they create
  `perseus-smoke-4` on the Desktop; delete it afterwards):

```sh
mkdir -p ~/Desktop/perseus-smoke-4 && cd ~/Desktop/perseus-smoke-4 && git init -q -b main
printf 'one\ntwo\nthree\n' > story.txt
printf 'keep\n' > notes.txt
printf 'shared\n' > gone-or-changed.txt
git add . && git commit -qm "Start"
# A branch that conflicts with main in story.txt.
git switch -qc feature
printf 'one\nTWO from feature\nthree\n' > story.txt && git commit -qam "Feature edits two"
# A branch with three commits; the second conflicts with main.
git switch -q main && git switch -qc stack
printf 'stack 1\n' > stack1.txt && git add . && git commit -qm "Stack 1"
printf 'one\nTWO from stack\nthree\n' > story.txt && git commit -qam "Stack 2 edits two"
printf 'stack 3\n' > stack3.txt && git add . && git commit -qm "Stack 3"
# A branch that deletes a file main will change (delete/modify conflict).
git switch -q main && git switch -qc remover
git rm -q gone-or-changed.txt && git commit -qm "Remove the shared file"
# A branch whose two commits both conflict with main in story.txt.
git switch -q main && git switch -qc twice
printf 'one\nTWO twice A\nthree\n' > story.txt && git commit -qam "Twice A"
printf 'one\nTWO twice B\nthree\n' > story.txt && git commit -qam "Twice B"
# A branch nobody merged.
git switch -q main && git switch -qc unmerged
printf 'only here\n' > unmerged.txt && git add . && git commit -qm "Only on unmerged"
# Back on main, which edits the same lines.
git switch -q main
printf 'one\nTWO from main\nthree\n' > story.txt
printf 'shared, changed on main\n' > gone-or-changed.txt
git commit -qam "Main edits two and the shared file"
```

For step 25 you also need a long history to rebase:

```sh
mkdir -p ~/Desktop/perseus-smoke-4-long && cd ~/Desktop/perseus-smoke-4-long && git init -q -b main
printf 'base\n' > base.txt && git add . && git commit -qm base
git switch -qc long
for i in $(seq 1 400); do printf '%s\n' "$i" > "f$i.txt"; git add "f$i.txt"; git commit -qm "Long $i"; done
git switch -q main && printf 'moved\n' > main.txt && git add . && git commit -qm "Main moves" && git switch -q long
```

Open `perseus-smoke-4` with **Open…**.

## Menus and the toolbar

- [ ] 1. Right-click `feature` under **Local**. A menu opens at the pointer with
  **Switch to feature**, **Merge feature into main**, **Rebase main onto
  feature**, **New branch from feature…**, **Rename feature…** and **Delete
  feature** (in the danger colour). The first item has focus.
- [ ] 2. Press Down and Up: focus moves through the items and wraps at the ends.
  Press Escape: the menu closes and focus is back on `feature`. With `feature`
  focused, press Shift+F10: the same menu opens below the line. Each line also
  has a **⋯** button at its right ("Actions for feature" to VoiceOver): clicking
  it opens the same menu under it. The focused menu item has a visible outline.
- [ ] 3. Right-click `main` (HEAD): only **New branch from main…** and
  **Rename main…**.
- [ ] 4. Right-click a commit row in the graph. The menu offers **Cherry-pick
  …**, **Revert …**, **Reset main here: soft**, **…: mixed**, **…: hard…**,
  **New branch here…** and **Check out …**, each with the commit's short id.
  Choose the graph row with the keyboard (Up/Down) and press the context-menu
  key: the menu opens under that row.
- [ ] 5. Click **Branch** in the toolbar. A dialog asks for a name, with **Switch
  to the new branch** ticked. Type `  try-it  ` (spaces around) and press Enter.
  The dialog closes, `try-it` (no spaces) appears under Local with the HEAD
  mark, and the header says `try-it`.
- [ ] 6. Click **Branch** again and type `bad..name`. Press Enter: a notice says
  it is not a valid branch name, and the dialog stays open. Press Escape.
- [ ] 7. Right-click `try-it` (now HEAD) → **Rename try-it…**: the field holds
  `try-it`. Rename it to `tried`. Then right-click `main` → **Switch to main**:
  `main` gets the HEAD mark and the header says `main`.

## Deleting

- [ ] 8. Right-click `tried` → **Delete tried**. It disappears from the list once
  the references are read again (no confirmation: it was merged).
- [ ] 9. Right-click `unmerged` → **Delete unmerged**. A confirmation explains
  that the branch is not fully merged and that force deleting leaves its commits
  on no branch. Its button is **Force delete**, in the danger colour; the
  dialog says it cannot be undone. Click **Cancel**: `unmerged` stays. Do it
  again and click **Force delete**: `unmerged` disappears.

## A merge that conflicts

- [ ] 10. Right-click `feature` → **Merge feature into main**. A banner appears
  above the panes: **The merge stopped.** 1 conflicted file left, sides
  “Current branch” and “Incoming change”, buttons **Continue** (disabled; its
  tooltip says to resolve 1 conflicted file first) and **Abort**. No **Skip**.
- [ ] 11. In the working changes, **Conflicted** lists `story.txt`. Click it: the
  conflict editor opens in the centre, over the graph, with the markers highlighted and a
  note saying which part is “Current branch” and which “Incoming change”.
- [ ] 12. Take a side: click **Take Current branch**. The file leaves the
  Conflicted list without a question (you had not edited it, and nothing changed
  it on disk); **Continue** becomes enabled. Click **Abort** →
  confirm **Abort the merge**. The banner goes, and a line says “The merge was
  aborted. HEAD is on main at …”. Dismiss it.
- [ ] 12a. Merge `feature` again and open `story.txt` in the editor. In Terminal,
  overwrite it: `printf 'resolved by hand\n' > ~/Desktop/perseus-smoke-4/story.txt`.
  Back in GitPerseus, before the editor reloads (or after; both are fine), click
  **Take Current branch**. If the editor still showed the old text, a
  confirmation says `story.txt` changed on disk and asks before replacing it;
  **Cancel** leaves the file as you wrote it. Abort the merge.
- [ ] 13. Merge `feature` again. Open `story.txt` in the editor and change the
  conflicted part to `TWO from both`, deleting the marker lines. “unsaved
  edits” appears. Click a commit in the graph, then **← Working changes**: the
  editor closed, and `story.txt` in the
  Conflicted list says “unsaved edits”. If another repository is open in a
  second tab, switch to it and back: still there. Open it again: your text is back with
  “Your unsaved edits are restored.”
- [ ] 14. Click **Save and mark resolved**. `story.txt` leaves the Conflicted list
  and shows as staged. **Continue** is enabled; click it. The banner goes and
  the graph shows the merge commit.

## Closing the editor with unsaved edits

- [ ] 15. Put `main` back before the merge: right-click “Main edits two and the
  shared file” → **Reset main here: hard…** → **Reset hard** (step 23 looks at
  this dialog closely). Merge `feature` again. Open `story.txt`, type something, then click **×** (Close
  editor). A confirmation asks to discard your unsaved edits; **Cancel** keeps
  the editor open with your text. Click **×** again and choose **Discard
  edits**: the editor closes; nothing was written (`story.txt` still has the
  markers when reopened). Leave the merge with **Abort**.
- [ ] 16. Open `story.txt` again during a merge and click **Save and mark
  resolved** without removing the markers. A confirmation warns that the file
  still has conflict markers; **Cancel** writes nothing. Abort the merge.

## A rebase of three commits

- [ ] 17. Right-click `stack` → **Switch to stack**. Right-click `main` →
  **Rebase stack onto main**. The banner says **The rebase stopped.** with sides
  “Branch being rebased onto” and “Your commit”, and offers **Continue**,
  **Skip** and **Abort**. The editor's note and take buttons use the same two
  names (**Take Branch being rebased onto**, **Take Your commit**).
- [ ] 18. Click **Skip** → the confirmation says the commit is left out with its
  resolution → confirm **Skip commit**. The rebase finishes (Stack 1 and Stack 3
  on top of main, no Stack 2).
- [ ] 19. Put `stack` back where it was: in Terminal run
  `git -C ~/Desktop/perseus-smoke-4 reset -q --hard ORIG_HEAD`, so Stack 1, 2
  and 3 are on `stack` again. Rebase onto `main` again; when it stops, click
  **Abort** → **Abort the rebase**. The line under the toolbar says HEAD is on
  `stack` at the same commit as before the rebase; the graph shows Stack 3 as
  the tip again.

- [ ] 19a. Right-click `twice` → **Switch to twice**, then right-click `main` →
  **Rebase twice onto main**. Open `story.txt`: the conflicting part shows
  `TWO twice A`. Type something into it (do not save). Click **Skip**: the
  confirmation names `story.txt` among the unsaved edits that are discarded.
  Confirm **Skip commit**. The rebase stops again on “Twice B”, in the same
  file: the editor is open afresh, shows `TWO twice B` in the conflict, and your
  typed text is gone (as the confirmation said). **Abort** the rebase.
- [ ] 19b. Merge `feature` into `main` again and open `story.txt`. Type a word, then
  press Cmd+Z: the word goes; Cmd+Shift+Z brings it back. Press Tab: focus leaves
  the editor for the next button (Tab never types a tab here). Undo back to the
  original text so “unsaved edits” disappears.
- [ ] 19c. With `story.txt` open and unedited, run in Terminal
  `cd ~/Desktop/perseus-smoke-4 && printf 'changed outside\n' >> story.txt`: the
  editor shows the new last line by itself. Now type something in the editor and
  run the same command again: your text stays, the header says “changed on
  disk” and a note explains it. Click **Save**: a confirmation says the newer
  content on disk would be replaced; **Cancel** writes nothing. Abort the merge.

## A cherry-pick that becomes empty

- [ ] 20. Switch to `main`. Right-click the “Stack 1” commit → **Cherry-pick …**,
  and do it once more on the same commit. The second time the banner shows
  **The cherry-pick stopped.** with “Nothing is conflicted…” and **Continue**
  enabled, **Skip** and **Abort**. A notice shows Git's message. Click **Skip** →
  confirm: the banner goes.

## Stash

- [ ] 21. Edit `notes.txt` in a text editor. Click **Stash**: a dialog asks for an
  optional message; type `notes edit` and press Enter. The working changes are
  empty and **Stashes** lists `notes edit`. Edit `notes.txt` again, differently,
  and commit it. Right-click the stash → **Apply stash 0**. No banner with
  Continue/Abort appears; instead the banner says **Applying a stash left
  conflicts.**, the stash was kept, and to resolve each file. The editor's sides
  are “Current branch” (your commit) and “Incoming change” (the stash). Resolve
  with **Take Current branch**.
- [ ] 22. Right-click the stash → **Drop stash 0…**. The confirmation names the
  stash's message and says its changes are lost. While it is open, run in
  Terminal: `cd ~/Desktop/perseus-smoke-4 && echo x >> notes.txt && git stash -q`.
  The confirmation closes by itself: the list changed under it, and nothing was
  dropped (the old stash is now at index 1). If you manage to confirm before the
  list is read again, the core refuses instead: a notice says “The stash list
  changed. Refresh and try again.” and nothing is dropped. Either way, both
  stashes are still listed.

## Hard reset

- [ ] 23. Make an unstaged edit to `notes.txt`. Right-click the “Start” commit →
  **Reset main here: hard…**. The confirmation names the commit (`…` and
  “Start”), says that all uncommitted changes in the working tree and the index
  are lost, and that untracked files are kept except those in the way of the
  commit's files, which Git overwrites or removes; the button is **Reset hard**. Cancel.
  (Soft and mixed reset ask nothing; they keep your changes.)

## A delete/modify conflict

- [ ] 24. On `main`, merge `remover`. `gone-or-changed.txt` is conflicted. Open
  it: the editor shows main's text with no markers; the note says that if one
  side deleted the file there are no markers and to take the side you want, and
  that taking a side deletes the file if that side deleted it. Click **Take
  Incoming change**: the file is deleted and its deletion staged. Continue.

## A long operation

- [ ] 25. Open `perseus-smoke-4-long` (on `long`). Right-click `main` → **Rebase
  long onto main**. While it runs, the left end of the status bar says “Rebasing onto
  main” with a small spinner and a **Cancel** button; **Branch**, **Stash**, every Stage/Unstage button
  and every menu item are disabled, their tooltips saying to wait for
  “Rebasing onto main” to finish. Clicking them does nothing. When it ends the
  status bar's running item goes and they are enabled again.
- [ ] 25a. Start the same rebase again (put `long` back first with
  `git -C ~/Desktop/perseus-smoke-4-long reset -q --hard ORIG_HEAD` if needed)
  and press **Cancel** at the left end of the status bar while it runs. It reads
  “Cancelling…”, then the running item goes without a failure notice. Git's own state
  decides what is left: either no rebase started, or a stopped rebase whose
  banner offers **Abort**.

## Withdrawing and the theme

- [ ] 26. Open `feature`'s menu, then in Terminal delete it (`git -C
  ~/Desktop/perseus-smoke-4 branch -D feature`). The menu closes by itself.
- [ ] 27. Switch the system between Light and Dark: menus, dialogs, the banner,
  the status bar's running item and the conflict editor follow, with destructive items in
  the danger colour in both.

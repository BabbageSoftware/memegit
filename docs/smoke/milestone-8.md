# Milestone 8 smoke check: undo (Cmd+Z), the timeline and the confirmations

This checks what only the real window shows of undo: where Cmd+Z goes (the page, a
text field, the editor, the terminal, the system's Edit menu), focus in the undo dialog,
what comes back on disk, the timeline in the operation log, the confirmations, and
VoiceOver. It takes about fifty minutes. Tick each box when you see what it describes.
If something looks different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- A small repository of your own with at least two commits, a second branch `feat` and
  a few tracked files. Make it in a folder for this session:
  `mkdir -p ~/Desktop/perseus-smoke-8`. Delete the folder at the end.
- VoiceOver (Cmd+F5) for section 7.

## 1. Where Cmd+Z goes

1. [ ] Open the small repository and stage one changed file. Click a commit in the
   graph so the graph has focus, press **Cmd+Z**: the undo dialog opens, headed
   "Undo: Stage <the file>", with focus on **Undo**. Press **Esc**: it closes and focus
   is back on the graph.
2. [ ] **The system's Edit menu does not swallow Cmd+Z outside text fields.** With
   focus on the graph, press **Cmd+Z**: the undo dialog opens (step 1) and the Edit
   menu in the menu bar does not flash. Then open the **Edit** menu with the mouse and
   look at its **Undo** item, and choose it with focus on the graph: write down what
   happens. **If Cmd+Z with focus on the graph does not open the dialog, or the menu
   bar's Edit menu flashes and nothing opens, stop here and report it: that is Task 8
   (routing the menu's Undo item).**
3. [ ] Click in the commit's Summary field, type `abc`, press **Cmd+Z**: the text field's
   own undo takes back what you typed, and no undo dialog opens.
4. [ ] Click in the commit search box, type `fix`, press **Cmd+Z**: the search box's
   own undo runs, and no undo dialog opens.
5. [ ] Start a merge of `feat` that conflicts (make one first if needed: change the
   same line on both branches), open the conflicted file in the conflict editor, type
   something, press **Cmd+Z**: the editor takes back the typing, and no undo dialog
   opens. Abort the merge afterwards.
6. [ ] Show the terminal (bottom panel), click in it, type `echo hi` (do not press
   Return), press **Cmd+Z**: no undo dialog opens and nothing of GitPerseus's changes.
   Clear the line.
7. [ ] With focus on the graph, press **Cmd+Shift+Z**: nothing opens and nothing
   changes.
8. [ ] Hold **Cmd+Z** down for a second with focus on the graph: one dialog opens and
   stays open (it does not flicker). Press **Esc**.
9. [ ] Open **Settings** (⚙) and press **Cmd+Z**: nothing opens behind it. Close
   Settings. Open the palette (**Cmd+K**) and press **Cmd+Z** in its input: the input's
   own undo runs, and no undo dialog opens.

## 2. Undoing

1. [ ] Discard, then undo. Make three changes: edit a tracked file, add an untracked
   file `new.txt`, and add an untracked folder `notes/` with two files in it. Discard
   them in the working changes in this order (three confirmations): first the edited
   file, then `new.txt`, then `notes/`. Each confirmation says "You can undo this with
   ⌘Z." and its text says the changes are "removed", not "lost". Then, with focus on
   the graph, press **Cmd+Z**: the dialog names what it puts back (the newest discard,
   `notes/`) and lists the commands it runs in a mono font. Press **Enter**: the folder
   is back with both files (check in Finder). Press **Cmd+Z**, **Enter** twice more:
   `new.txt`, then the edit, are back, byte for byte. A notice says "Undone: Discard …"
   each time (it leaves by itself after 6 seconds and waits in the inbox under the bell).
2. [ ] Commit, then undo. Stage a change, write the message `smoke: undo me`, commit.
   Leave the message box empty, press **Cmd+Z** with focus on the graph: the dialog
   says "Moves main back to …; the changes stay staged." and that the message goes back
   to the commit box. Press **Enter**: the commit is gone from the graph, the change is
   still staged, and the message box holds `smoke: undo me`.
3. [ ] Commit again, then type `my words` in the message box and undo the commit
   (focus on the graph, **Cmd+Z**, **Enter**): the box still says `my words`.
4. [ ] Press **Cmd+Z** and, while the dialog shows, press **Enter** twice quickly: the
   undo runs once (the operation log shows one "Undo: …" step, not two).
5. [ ] A refusal: commit something in GitPerseus, then in GitPerseus's terminal panel run
   `git switch feat`. Back in GitPerseus press **Cmd+Z**: the dialog
   says "You are on feat now; this step was made on main." and has only **Close**, which
   has focus. Close it and switch back to `main` in the terminal.
6. [ ] Open a second repository in a new tab and stage a file there. Press **Cmd+Z**:
   the dialog names that tab's step. Press **Esc**, switch back to the first tab, press
   **Cmd+Z**: the dialog names the first tab's newest step, not the other tab's.

7. [ ] An undo that stops half-way, then is finished. Add an untracked folder `notes/`
   holding `one/a.txt` and `two/b.txt`, and discard `notes/`. In GitPerseus's terminal
   panel run `mkdir -p notes/two && chmod a-w notes/two`. Press **Cmd+Z**, **Enter**: an
   error says "The undo stopped half-way: … Could not write "notes/two/b.txt" back.
   Press ⌘Z to finish it." `notes/one/a.txt` is back; `notes/two/b.txt` is not. The
   operation log shows the step as "partly undone" with a **Finish undo** button. Run
   `chmod u+w notes/two` in the terminal panel. Change a tracked file and stage it (a
   newer step); the discard's row still says "partly undone" and has no button. Press
   **Cmd+Z**: the dialog is headed "Undo: Stage <the file>", the newer step. Press
   **Enter**: the file is unstaged. Press **Cmd+Z** again: the dialog is headed "Finish
   undo: Discard notes/". Press **Enter**: both files are back, byte for byte, and the
   row says "undone".
8. [ ] A hard reset over a folder where a tracked file was. In the terminal panel,
   replace a tracked file `x.txt` with a folder: `rm x.txt && mkdir x.txt && echo keep >
   x.txt/inside.txt`. Right-click an older commit, **Reset main here: hard…**, confirm:
   an error says ""x.txt" is tracked as a file but is now a folder; a hard reset would
   delete the files inside it. Move them away first. Nothing was changed." The folder
   and `inside.txt` are still there. The operation log shows the reset's row with the
   word "Failed". Remove the folder and restore the file: `rm -r x.txt && git checkout
   x.txt`.
9. [ ] An operation finished in the terminal panel. Start a merge of `feat` that
   conflicts. In the terminal panel resolve it there: edit the file, `git add` it, run
   `git commit --no-edit`. Without doing anything else in GitPerseus, open the operation
   log: the merge step no longer says "in progress"; it says "ended by another
   program: cannot be undone". Press **Cmd+Z** with focus on the graph: "Nothing to
   undo in this repository." (or the step before the merge, if one can be undone).
10. [ ] Closing a tab with a write running. In a second tab start something that takes
    a while (a push or fetch to a slow remote, or a discard of a large folder), and
    close that tab while it runs: the confirmation names it ("… is cancelled" or "…
    has not finished; its result will not be shown"). Choose **Close tab**. No error
    notice about the closed repository appears afterwards. In the first tab press
    **Cmd+Z**: its newest step can still be undone as before.

## 3. The palette

1. [ ] Open the palette and type `undo`: the row reads "Undo: <newest step>…" and shows
   on its right, in a mono font, the first command the undo runs. **Enter** opens the
   same undo dialog.
2. [ ] In a repository where nothing can be undone (open a fresh `git init` folder),
   the row reads "Undo…", greyed, and hovering it says "Nothing to undo in this
   repository."

## 4. The operation log (timeline)

1. [ ] Open the operation log: it shows the active repository's steps, newest first,
   each with its title, time, duration and state. The newest step that can be undone
   has an **Undo** button that names its step; pressing it opens the same dialog.
2. [ ] Undo a step: its row is struck through and says "undone".
3. [ ] Rows below the newest undoable one say why they wait ("undo the step above
   first").

## 5. A rebase that stops

1. [ ] Rebase `feat` onto `main` in GitPerseus so that it stops on a conflict. The
   operation log shows the rebase step as "in progress". Press **Cmd+Z** with focus on
   the graph: the dialog says "A rebase is in progress. Abort it to go back to where it
   started, or finish it." with only **Close**. Abort the rebase.

## 6. Confirmations

1. [ ] Right-click an older commit, **Reset main here: hard…**: the confirmation's top
   line says "You can undo this with ⌘Z." in the muted colour (no ⚠), and the **Reset
   hard** button is still red. Cancel.
2. [ ] Discard a changed file: the confirmation says "You can undo this with ⌘Z." and
   its text no longer ends with "This cannot be undone." Cancel.
3. [ ] Right-click a stash (make one first), **Drop stash 0…**: "You can undo this with
   ⌘Z." Cancel.
4. [ ] Start a merge that conflicts and press **Abort** in the banner: the
   confirmation still says "⚠ This cannot be undone." Cancel, then abort it for real.
5. [ ] Too large. Add an untracked file bigger than 256 MB (in the terminal panel:
   `mkfile 300m big.bin`) and press its discard button: the confirmation's top line
   says "⚠ This cannot be undone: the changes are too large to keep a copy (… MB)." and
   the text says its changes are "lost". Cancel, and delete `big.bin`.
6. [ ] Too many files. Add an untracked folder of more than 5,000 small files (in the
   terminal panel: `mkdir many && for i in $(seq 1 5001); do echo $i > many/$i.txt;
   done`) and discard `many/`: the confirmation says "⚠ This cannot be undone: the
   changes are too many files to keep a copy (5001 files)." Confirm: the folder is
   gone, and the operation log's row for it says "cannot be undone: too many files to
   keep a copy (5001 files)".

## 7. VoiceOver

1. [ ] With VoiceOver on, press **Cmd+Z** with focus on the graph: VoiceOver reads the
   dialog's heading ("Undo: …") and then **Undo**. Move through the dialog with
   VoiceOver's keys: each line is read as text, and the commands are read as a list
   called "Commands".
2. [ ] Press **Enter**: VoiceOver says "Undone: …".
3. [ ] In the operation log, VoiceOver reads each step's state as text ("undone", "in
   progress", "undo the step above first"), not as a colour only.
4. [ ] On a hard reset confirmation, VoiceOver reads "You can undo this with ⌘Z." as
   the dialog's description.

When done: quit GitPerseus and delete `~/Desktop/perseus-smoke-8`.

# Milestone 19 smoke check: the running indicator and blocked actions

This checks, in the real window, that what runs is shown in one place, at the left end of the
status bar, with **Cancel**, and that while an action that changes a repository runs, every other
such action in that repository is blocked, visibly and with the reason. It takes about twenty
minutes. Tick each box when you see what it describes. If something looks different, write down
what you saw next to the step.

Everything here happens in `/tmp/mg19`, which the steps make and delete. Nothing here contacts a
network host except the fetch of step 3, which goes to a local bare repository.

You need:

- memegit built: in the project folder, `npm ci && npm run tauri build` (see `README.md`).
- Two test repositories, one with a slow hook so a write takes a few seconds:

  ```sh
  rm -rf /tmp/mg19 && mkdir -p /tmp/mg19 && cd /tmp/mg19
  git init -q --bare remote.git
  git init -q -b main work && cd work
  git commit -q --allow-empty -m one && git branch feat && git remote add origin ../remote.git
  git push -q -u origin main
  printf '#!/bin/sh\nsleep 5\n' > .git/hooks/reference-transaction
  chmod +x .git/hooks/reference-transaction
  cd .. && git init -q -b main other && git -C other commit -q --allow-empty -m one
  ```

Open `/tmp/mg19/work` and `/tmp/mg19/other` in memegit, each in its own tab.

## 1. Nothing at the top, one item at the bottom left

1. [ ] In `work`, double-click `feat` under `LOCAL`. For about five seconds the left end of the
   status bar shows a small turning ring, `Switching to feat`, and **Cancel**. The branch name
   that the status bar shows moves to the right meanwhile; the result on the right does not move,
   and the bar's height does not change.
2. [ ] Nothing appears under the toolbar, nothing along the top edge of the window, and no box in
   the bottom-right corner while it runs.
3. [ ] When it ends the item goes, and the branch name moves back.
4. [ ] With System Settings → Accessibility → Display → Reduce motion on, run it again: the ring
   stands still.

## 2. Blocked while it runs

Start `Switch to main` (double-click `main`) and, during its five seconds, try each of these:

1. [ ] The toolbar: **Fetch**, **Pull**, **Push**, **Branch** and **Stash** are dimmed; hovering
   one says `Wait for “Switching to main” to finish`. Clicking does nothing.
2. [ ] Right-click `feat`: every item that would change the repository is greyed out with that
   tip; `Copy` items stay live.
3. [ ] Press Cmd+K: rows that would write are greyed out with the reason; navigation rows work.
   Close the palette.
4. [ ] Press Cmd+Z: no undo dialog opens; a short information card says
   `Wait for “Switching to main” to finish.` (no red cross).
5. [ ] Double-click `feat`: nothing switches; the same information card is raised again (its
   count goes up), no error.
6. [ ] Drag `feat` onto the working row: the drop menu opens with every item greyed out and the
   same tip; nothing runs.
7. [ ] In the working changes, the Stage, Unstage and Discard buttons and **Commit** are dimmed,
   their tip the reason. The operation log's **Undo** button is dimmed too.
8. [ ] Switch to the `other` tab: its toolbar is live (another repository is not blocked), and
   the status bar's left end shows `Switching to main` from `work`, with its **Cancel**. Switch
   back.
9. [ ] When the switch ends, every one of these works again; nothing that was tried meanwhile
   runs by itself afterwards.

## 3. A dialog open while a write starts, and Cancel above dialogs

1. [ ] Click **Push** (the hook makes the push's remote-tracking update take five seconds), and
   at once right-click `feat` → `New branch…`. While the push runs the dialog says
   `Wait for “Pushing main” to finish.`, **Create branch** is dimmed, Enter does nothing, and
   the name field still takes typing. Type `topic`. When the push ends, the line goes and
   **Create branch** works with what you typed.
2. [ ] Start a fetch again and open any dialog while it runs: the left end of the status bar is
   not dimmed by the dialog's shade, its **Cancel** works with the mouse, and the focus stays in
   the dialog's field. No part of the dialog lies over the status bar.
3. [ ] Cancel a fetch: the item says `Fetching work: cancelled.` for about five seconds, then goes;
   no error card.

## 4. Several runs

1. [ ] Copy the hook into `other`:
   `cp /tmp/mg19/work/.git/hooks/reference-transaction /tmp/mg19/other/.git/hooks/` and run
   `git -C /tmp/mg19/other branch b`. In `work`, double-click `feat`; at once switch to the
   `other` tab and double-click `b`. The status bar shows `Switching to b` first and a `+1`
   button. Press `+1`: a small list opens upward with `work`'s `Switching to feat` and its
   **Cancel**. Escape closes it; so does a click elsewhere. Its **Cancel** stops `work`'s run
   only.
2. [ ] Clone `/tmp/mg19/remote.git` into `/tmp/mg19/clone` with no tab active (close the tabs
   first): the clone shows at the left end of the status bar with its phase and **Cancel**.
3. [ ] Clone `https://user:secret@example.invalid/x.git` (it fails): an information card says
   once that the address held a password that was not used and is not saved.

## 5. Light and dark, narrow

1. [ ] Switch Appearance between Light and Dark while something runs: the item, its ring and its
   **Cancel** follow and stay readable.
2. [ ] Make the window as narrow as it goes: a long label is cut with `…`; hovering it shows the
   whole text. A context menu opened at the very bottom of the window stays above the status bar.

Afterwards: `rm -rf /tmp/mg19`.

# Milestone 19 smoke check: the running indicator and blocked actions

This checks, in the real window, that what runs is shown in one place, at the left end of the
status bar, with **Cancel**, and that while an action that changes a repository runs, every other
such action in that repository is blocked, visibly and with the reason. It takes about twenty
minutes. Tick each box when you see what it describes. If something looks different, write down
what you saw next to the step.

Everything here happens in `/tmp/mg19`, which the steps make and delete. Every fetch and push goes
to a bare repository in that folder. Step 4.3 makes Git look up the name `example.invalid`, which
is reserved never to exist: the lookup fails and nothing is sent. Nothing else contacts a network
host.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see `README.md`).
- Git 2.35 or newer, as GitPerseus needs (`git --version`). The `reference-transaction` hook below
  runs on every Git from 2.28.
- Test repositories whose hooks make each write take a few seconds:

  ```sh
  rm -rf /tmp/mg19 && mkdir -p /tmp/mg19 && cd /tmp/mg19
  git init -q --bare remote.git
  git init -q -b main work && cd work
  git commit -q --allow-empty -m one && git branch feat && git remote add origin ../remote.git
  git push -q -u origin main
  # Every switch waits 5 s: Git runs post-checkout after every switch and checkout.
  printf '#!/bin/sh\nsleep 5\n' > .git/hooks/post-checkout
  # Every branch update waits 8 s: a commit, a fetch that brings something, a push's remote-tracking update.
  printf '#!/bin/sh\n[ "$1" = prepared ] && sleep 8\nexit 0\n' > .git/hooks/reference-transaction
  chmod +x .git/hooks/post-checkout .git/hooks/reference-transaction
  cd .. && git clone -q remote.git side
  git init -q -b main other && git -C other commit -q --allow-empty -m one && git -C other branch b
  cp work/.git/hooks/post-checkout other/.git/hooks/
  ```

  `side` is a second clone of `remote.git`: the steps push commits from it, so a fetch in `work`
  has something to bring.

Open `/tmp/mg19/work` and `/tmp/mg19/other` in GitPerseus, each in its own tab.

## 1. Nothing at the top, one item at the bottom left

1. [ ] In `work`, double-click `feat` under `LOCAL`. For five seconds or more the left end of the
   status bar shows a small turning ring, `Switching to feat`, and **Cancel**. The branch name
   that the status bar shows moves to the right meanwhile; the result on the right does not move,
   and the bar's height does not change.
2. [ ] Nothing appears under the toolbar, nothing along the top edge of the window, and no box in
   the bottom-right corner while it runs.
3. [ ] When it ends the item goes, and the branch name moves back.
4. [ ] With System Settings → Accessibility → Display → Reduce motion on, run it again: the ring
   stands still.

## 2. Blocked while it runs

Double-click `main` to switch to it and, while it runs, try each of these. Each switch lasts
five seconds or more; start another switch (to `feat`, then back) whenever the item goes.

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

1. [ ] In a terminal, make a commit to push:
   `git -C /tmp/mg19/work commit -q --allow-empty --no-verify -m two` (it takes about eight
   seconds, because of the hook). In GitPerseus, click **Push**, and at once right-click `feat` →
   `New branch…`. The push holds for about eight seconds, while it updates `origin/main`. Meanwhile
   the dialog says `Wait for “Pushing work” to finish.`, **Create branch** is dimmed, Enter does
   nothing, and the name field still takes typing. Type `topic`. When the push ends, that line
   goes and **Create branch** works with what you typed. Close the dialog without creating.
2. [ ] Give the fetch something to bring:
   `git -C /tmp/mg19/side pull -q && git -C /tmp/mg19/side commit -q --allow-empty -m three && git -C /tmp/mg19/side push -q`.
   Click **Fetch**, and at once right-click `feat` → `New branch…`. While the fetch runs (about
   eight seconds), the left end of the status bar is not dimmed by the dialog's shade. Its
   **Cancel** works with the mouse, but do not press it yet: hover it and see the pointer stay the
   default arrow. The focus stays in the dialog's field. No part of the dialog lies over the
   status bar. Close the dialog once the fetch has ended.
3. [ ] Run the terminal line of step 2 again with `-m four` in place of `-m three`. Click
   **Fetch**, then press **Cancel** at the left end of the status bar within eight seconds. It
   reads `Cancelling…`, then `Fetching work: cancelled.` shows for about five seconds and goes. No
   error card appears.

## 4. Several runs

1. [ ] In `work`, double-click `feat` (or `main`, whichever is not current). At once switch to
   the `other` tab and double-click `b`. The status bar shows `Switching to b` first and a `+1`
   button. Press `+1`: a small list opens upward with `work`'s `Switching to feat` and its
   **Cancel**. Escape closes it; so does a click elsewhere. Open it again, then press Cmd+K: with
   the palette open, the first Escape closes the list and the palette stays; the second closes
   the palette. Its **Cancel** stops `work`'s run
   only.
2. [ ] Clone `/tmp/mg19/remote.git` into `/tmp/mg19/clone` with no tab active (close the tabs
   first): the clone shows at the left end of the status bar with its phase and **Cancel**.
3. [ ] Clone `https://user:secret@example.invalid/x.git` (it fails): an information card says
   once that the address held a password that was not used and is not saved.

## 5. Light and dark, narrow

1. [ ] Switch Appearance between Light and Dark while something runs: the item, its ring and its
   **Cancel** follow and stay readable.
2. [ ] Make the window as narrow and as low as it goes. Run a fetch of a remote with a long name:
   `git -C /tmp/mg19/work remote add a-remote-whose-name-is-far-too-long-for-the-status-bar ../remote.git`,
   then choose `Fetch a-remote-whose-name-…` on that remote's menu. The label is cut with `…`, but
   the phase after it stays whole: `· Starting…`, or Git's phase and percentage, for example
   `· Receiving objects 42%`. Hovering
   the label shows the whole text.
3. [ ] Right-click a branch at the very bottom of the references panel: the menu stays above the
   status bar. If the menu is taller than the window, it scrolls inside, and its last item never
   lies under the running indicator.

Afterwards: `rm -rf /tmp/mg19`.

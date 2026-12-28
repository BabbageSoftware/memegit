# Milestone 14 smoke check: resolving conflicts block by block and side by side

This checks the conflict editor's block actions, its count and arrows, undo in the editor,
the side-by-side view, a file deleted on one side and a binary file, in a merge and in a
rebase, in the real window. It takes about twenty-five minutes. Tick each box when you see
what it describes. If something looks different, write down what you saw next to the step.

Each step is one thing to do and one thing to see. Nothing here contacts a network.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). Start `target/release/bundle/macos/GitPerseus.app` from Finder or the Dock,
  not from a terminal. Revert `src-tauri/Cargo.toml` afterwards if the build changed it.
- A throwaway repository made for this session, in a folder of its own. Copy these lines
  into Terminal as they are. They set the repository's own `user.name` and `user.email`, so
  your global Git settings are not used or changed.

  ```sh
  mkdir -p ~/perseus-smoke-14 && cd ~/perseus-smoke-14
  git init -q -b main app && cd app
  git config user.name "Smoke Test" && git config user.email "smoke@example.invalid"
  printf 'one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\neleven\ntwelve\nthirteen\n' > conflict.ts
  echo "keep me" > gone.txt
  printf 'base\0bin' > logo.bin
  git add . && git commit -qm "Base"
  git switch -qc feature/login
  printf 'one\nTWO-incoming\nthree\nfour\nfive\nsix\nSEVEN-incoming\neight\nnine\nten\neleven\nTWELVE-incoming\nthirteen\n' > conflict.ts
  git rm -q gone.txt
  printf 'theirs\0bin' > logo.bin
  git commit -qam "Incoming"
  git switch -q main
  printf 'one\nTWO-current\nthree\nfour\nfive\nsix\nSEVEN-current\neight\nnine\nten\neleven\nTWELVE-current\nthirteen\n' > conflict.ts
  echo "changed on main" > gone.txt
  printf 'ours\0bin' > logo.bin
  git commit -qam "Current" && git tag current
  git merge feature/login   # stops with three conflicted files
  ```

  Open `~/perseus-smoke-14/app` in GitPerseus.

## 1. Block by block in a merge

- [ ] Choose `conflict.ts` in the working changes. The editor opens; its bar reads
      `3 of 3 conflicts left` with `↑` and `↓`, and `Text | Side by side` with `Text` chosen.
- [ ] Above each of the three blocks is one line:
      `Take current branch · Take incoming change · Take both · Take both, incoming first`.
- [ ] `Save and mark resolved` looks like a plain button while blocks are left.
- [ ] Press `↓`. The cursor goes to the first block's `<<<<<<<` line. Press F7: the second
      block. Press Shift+F7: the first again. Press `↑` on the first: the third (it wraps).
- [ ] Below the third block's `>>>>>>> feature/login` line, type a new line `>>>>>>> quoted`.
      The third block loses its line of actions (it now reads two ways), the bar reads
      `2 of 3 conflicts left` and then `Some conflict markers cannot be read as blocks.
      Resolve them by hand.` Press Cmd+Z until the line is gone: the block and its actions
      are back and the sentence goes.
- [ ] On the first block press `Take current branch`. Only that block becomes `TWO-current`;
      the lines around it are unchanged. The bar reads `2 of 3 conflicts left` and
      `unsaved edits`.
- [ ] On the second block press `Take both, incoming first`. It becomes `SEVEN-incoming` then
      `SEVEN-current`. The bar reads `1 of 3 conflicts left`.
- [ ] Press Cmd+Z once. Only the second block comes back, markers and all;
      `2 of 3 conflicts left`. Press Cmd+Shift+Z: it is taken again.
- [ ] On the third block press `Take both`: `TWELVE-current` then `TWELVE-incoming`. The bar
      reads `No conflicts left` and `Save and mark resolved` has the default button's accent.
- [ ] Press `Save and mark resolved`. No question about markers is asked; `conflict.ts`
      leaves the conflicted files. In Terminal, `cat conflict.ts` shows exactly what the
      editor showed.

## 2. Side by side

Start the merge again so `conflict.ts` is conflicted: in Terminal,
`git merge --abort && git merge feature/login`.

- [ ] Open `conflict.ts`. Type a word on the first line (`one`). Press `Side by side`.
      Two panes appear above the text, `Current branch` on the left and `Incoming change`
      on the right; the text below is headed `Result` and still has your word.
- [ ] In the left pane, the lines `TWO-current`, `SEVEN-current`, `TWELVE-current` are marked,
      each with `Take ▸`; in the right pane, the incoming lines with `◂ Take`.
- [ ] Click `SEVEN-incoming` in the right pane. The result and the left pane scroll to the
      second block (make the window short enough to see them scroll).
- [ ] Click in the result on the third block. Both upper panes scroll to their third block.
- [ ] Press `◂ Take` beside `SEVEN-incoming`. The result's second block becomes
      `SEVEN-incoming`; the bar reads `2 of 3 conflicts left`; the second block's marks and
      `Take` buttons leave both upper panes, whose text stays as it was.
- [ ] Press Cmd+Z in the result. The block is back, and so are its marks in the panes.
- [ ] Press Tab from the bar: focus reaches the `Text` and `Side by side` switch, the left
      pane, its `Take ▸` buttons, the right pane, its buttons, and the result. In a pane the
      arrow keys move a cursor but no key changes the text. Escape does nothing new.
- [ ] Press `Text`, then `Side by side` again. Your word and every edit are still there,
      and Cmd+Z still undoes them one by one.
- [ ] Close the editor (keep or discard the edits) and open `conflict.ts` again. The view is
      still `Side by side` (the choice is kept while the app runs).

## 3. A file deleted on one side, and a binary file

- [ ] Open `gone.txt`. With `Side by side` chosen, the left pane shows `changed on main` and
      the right pane says `Deleted on this side.`
- [ ] Open `logo.bin`. The editor says it cannot be edited here; `Side by side` is disabled,
      and pointing at it shows why (a binary file).
- [ ] Take a side for each file as before; the merge can then be continued with `Continue`.

## 4. A rebase

In Terminal: `git merge --abort 2>/dev/null; git reset -q --hard current && git switch -q feature/login && git rebase main`
(the rebase stops with `conflict.ts`, `gone.txt` and `logo.bin` conflicted).

- [ ] Open `conflict.ts`. Each block's line reads `Take branch being rebased onto ·
      Take your commit · Take both · Take both, your commit first`.
- [ ] In `Side by side` the left pane is headed `Branch being rebased onto` and the right
      `Your commit`.
- [ ] Take a block with `Take your commit`: it becomes the `-incoming` line (your commit's).
- [ ] Abort the rebase with the banner's `Abort` when done.

## 5. A merge tool (needs a real tool installed)

These steps open a real application, so they need one installed: `opendiff` (FileMerge),
which comes with Xcode, is the example. Check it is there: in Terminal, `xcrun --find
opendiff` prints a path. Name it as the merge tool of the smoke repository only (not your
global settings):

```sh
cd ~/perseus-smoke-14/app
git merge --abort 2>/dev/null; git rebase --abort 2>/dev/null
git switch -q main && git reset -q --hard current
git config merge.tool opendiff
git merge feature/login   # stops with three conflicted files
```

- [ ] Open `conflict.ts`. The bar has `Open in opendiff`, in the `Text` view and in the
      `Side by side` view.
- [ ] In a repository with no `merge.tool` (run `git config --unset merge.tool`, then open
      the file again), the button is not there. Set it again with
      `git config merge.tool opendiff` and open the file again.
- [ ] Type a word in the editor, then press `Open in opendiff`. A question asks
      `Open conflict.ts in opendiff without your unsaved edits?`. Press `Cancel`: nothing
      opens. Close the editor and discard the edits.
- [ ] Open `conflict.ts` again and press `Open in opendiff`. FileMerge opens the file. The
      bar shows `Waiting for opendiff…` and `Stop`; `Save`, the `Take` buttons and the
      other writes (Commit, Fetch, a branch switch) are disabled or say a change is
      running (hovering `Save` reads `Wait for “Editing conflict.ts in opendiff” to
      finish`). The app still scrolls, opens other files' diffs and the operation log.
- [ ] Press `Stop` (while it stops, `Stop` is disabled). The bar shows `Open in opendiff`
      again and the note reads
      `opendiff was stopped. conflict.ts is as opendiff left it, still conflicted.`;
      `conflict.ts` is still in the conflicted files. FileMerge's window may stay open
      (macOS started it, not GitPerseus); close it without saving. In Terminal, `ls` shows no
      `conflict_BACKUP_…`, `_BASE_`, `_LOCAL_`, `_REMOTE_` file and no `conflict.ts.orig`.
- [ ] Press `Open in opendiff` again. In FileMerge, choose a side for each difference,
      save (Cmd+S) and quit FileMerge. `conflict.ts` leaves the conflicted files and its
      editor closes; the app's notice reads
      `opendiff closed. Git marked conflict.ts resolved.` Open `conflict.ts` from the
      working changes: it holds what FileMerge saved. `ls` shows no backup
      or temporary file. The step list has `Merge tool: conflict.ts`; Cmd+Z puts the file
      back with its conflict.
- [ ] Press `Open in opendiff` once more and quit FileMerge without saving. The note reads
      `opendiff closed without resolving conflict.ts; it still has conflicts.` In
      Terminal, `echo x >> conflict.ts`: the editor shows the new text and the note is
      gone.
- [ ] opendiff's exit code is not trusted (`mergetool.opendiff.trustExitCode` is unset,
      Git's default for it), so Git stages whatever FileMerge saved, resolved or not,
      exactly as when `git mergetool` is typed: saving a file that still has conflict
      markers and quitting marks it resolved.
- [ ] With the editor open, run `git config merge.tool meld` in Terminal, then press
      `Open in opendiff`. Nothing opens; a notice reads `Your Git settings now name meld
      as the merge tool. Open the file in meld to use it.` and the button reads
      `Open in meld`. Run `git config merge.tool opendiff` and open the file again.
- [ ] Set a tool that cannot start: `git config merge.tool nosuchtool`, open the file again
      and press `Open in nosuchtool`. A notice reads `nosuchtool could not be started: Git
      has no merge tool of that name, and mergetool.nosuchtool.cmd is not set in your Git
      settings.` The operation log has no `git mergetool` entry (nothing ran). Back on
      opendiff, every `git mergetool` entry shows a note in place of the tool's output.
- [ ] Set the tool back (`git config merge.tool opendiff`), open the file again and press
      `Open in opendiff`. While the bar shows `Waiting for opendiff…`, quit GitPerseus
      (Cmd+Q). Start GitPerseus again: the repository takes writes at once (no lock is left),
      and `conflict.ts` is still conflicted. Known gap: `ls` may show the
      `conflict_BACKUP_…`, `_BASE_`, `_LOCAL_` and `_REMOTE_` copies `git mergetool` made,
      since the app quits before it can remove them; delete them. If GitPerseus crashes
      instead, FileMerge and `git mergetool` keep running, and Git stages the file when
      FileMerge is closed later, as when the command is typed.

When finished, delete `~/perseus-smoke-14`.

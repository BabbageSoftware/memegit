# Milestone 14 smoke check: interactive rebase

This checks what only the real window shows of the interactive rebase dialog: the two
ways in from the menus and the palette, each action, reordering by drag and by keys, the
messages reaching Git exactly as typed, a conflict in the middle with `Continue`, `Skip`
and `Abort`, undo, the refusals, the speed with 200 commits, and which of your own Git
settings the run overrides. It takes about forty minutes. Tick each box when you see what
it describes. If something looks different, write down what you saw next to the step.

You need:

- GitPerseus built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/GitPerseus.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- Three small repositories made for this session. Copy these lines into Terminal as they
  are. They set the repositories' own `user.name` and `user.email`, so your global Git
  settings are not used or changed.

  ```sh
  mkdir -p ~/Desktop/perseus-smoke-14 && cd ~/Desktop/perseus-smoke-14

  # tidy: main, and feature/login four commits ahead, two of them pushed.
  git init -q --bare -b main origin.git
  git init -q -b main tidy && cd tidy
  git config user.name "Smoke Me" && git config user.email me@example.com
  git remote add origin ../origin.git
  echo base > base.txt && git add base.txt && git commit -qm "Start"
  git push -q -u origin main
  git switch -q -c feature/login
  echo debug > debug.txt && git add debug.txt && git commit -qm "debug printing"
  echo form > form.txt && git add form.txt && git commit -qm "Add login form"
  git push -q -u origin feature/login
  echo wip >> form.txt && git commit -qam "wip"
  echo typo > typo.txt && git add typo.txt && git commit -qm "Fix the typo in the login error"
  git tag v1 main
  cd ..

  # clash: three commits on topic that touch one line, for a stop in the middle.
  git init -q -b main clash && cd clash
  git config user.name "Smoke Me" && git config user.email me@example.com
  echo one > a.txt && git add a.txt && git commit -qm "Start"
  git switch -q -c topic
  echo two > a.txt && git commit -qam "Two"
  echo other > b.txt && git add b.txt && git commit -qm "Other file"
  echo three > a.txt && git commit -qam "Three"
  cd ..

  # long: 250 commits on main, for the limit and the speed.
  git init -q -b main long && cd long
  git config user.name "Smoke Me" && git config user.email me@example.com
  for i in $(seq 1 250); do git commit -q --allow-empty -m "Commit $i"; done
  cd ..
  ```

Open `tidy`, `clash` and `long` in GitPerseus (File > Open, or drag each folder onto the
window).

## 1. The two ways in

- [ ] In `tidy`, right-click `debug printing` in the graph. The menu has
  `Rebase interactively from here…`. Choose it. A dialog opens titled
  `Rebase 4 commits of feature/login`, with `onto` and the short id of `Start` on the
  right.
- [ ] The four lines read, top to bottom: `Fix the typo in the login error`, `wip`,
  `Add login form`, `debug printing`, each with `Pick` and its short id.
- [ ] Under the list: `2 of these commits are already on origin/feature/login. Rewriting
  them means a force push.` Then `Result: 4 commits.` with `Cancel` and `Rebase`.
  `Rebase` is disabled; hovering it says nothing would change.
- [ ] Press Escape. The dialog closes without asking.
- [ ] In the branches panel, right-click `main`. The menu has
  `Rebase interactively onto main…`. Choose it. The same four lines show, `onto main` on
  the right, and `Rebase` is enabled at once. Cancel.
- [ ] Right-click `origin/main`, then the tag `v1`: each offers
  `Rebase interactively onto NAME…`.
- [ ] Cmd+K, type `interactively`. Two rows: `Rebase feature/login interactively from…`
  and `Rebase feature/login interactively onto…`. Choose the first: the commits of the
  branch are listed, newest first, as `short id subject`. Type `form`: only
  `Add login form` stays. Press Enter: the dialog opens from that commit, holding two
  lines. Cancel.
- [ ] Choose the second palette row: the branches, remote branches and tags are listed.
  Choose `main`: the dialog opens onto `main`. Cancel.
- [ ] Right-click the `Start` commit in `clash` after switching `clash` to a detached
  HEAD (`git -C ~/Desktop/perseus-smoke-14/clash switch -q --detach topic`):
  `Rebase interactively from here…` is disabled and says `HEAD is not on a branch.
  Switch to a branch to rebase its commits interactively.` Switch
  back: `git -C ~/Desktop/perseus-smoke-14/clash switch -q topic`.

## 2. The dialog's keys and looks

Open `Rebase interactively from here…` on `debug printing` in `tidy` again.

- [ ] The focus is on the first line (a ring shows it). Down and Up move the focus.
- [ ] With the focus on `wip`, press `s`: its action reads `Squash`. Under
  `Add login form` a field opens with the joined message, prefilled as
  `Add login form`, a blank line, `wip`. `Result: 3 commits.`
- [ ] Press `f`: `Fixup`. The field under `Add login form` closes (a fixup keeps only that
  commit's message). Press `p`: back to `Pick`.
- [ ] Press `d`: the line is struck through and stays. `Result: 3 commits.` Press `p`.
- [ ] Press `r` with the focus on `Add login form`: a field opens under it with its
  message. Click in the field and type `d`: the letter is typed; the action does not
  change.
- [ ] Press Escape. A confirmation asks to discard the typed messages. Choose Cancel in
  it: the dialog stays. Choose Discard the second time: it closes.
- [ ] Open it again. Alt+Down with the focus on the first line moves it below `wip`; the
  focus follows it. Alt+Up moves it back.
- [ ] Drag `debug printing` by its handle (⠿) to the top. A line shows where it will land;
  on release it is first. `Rebase` is enabled.
- [ ] The oldest line's action menu shows `Squash` and `Fixup` greyed out.
- [ ] Set every line to `Drop`: the line reads `Nothing would be left.` and `Rebase` is
  disabled.
- [ ] Press Enter anywhere in the list: nothing runs.
- [ ] Light and dark appearance (System Settings > Appearance): the struck-through lines,
  the fields and the warning line are readable in both.
- [ ] VoiceOver (Cmd+F5) reads each line as its short id, subject and action, and each
  field as `New message for …` or `Joined message for …`.

## 3. Each action, as Git sees it

In `tidy`, open `Rebase interactively from here…` on `debug printing` and set: `Fix the
typo…` `Fixup`, `wip` `Squash`, `Add login form` `Pick`, `debug printing` `Drop`. In the
joined field under `Add login form` type, replacing what is there:

```
Add the login form

# This line starts with a hash and stays.
Trailing spaces stay too.   
```

- [ ] Press `Rebase`. No editor window opens. The graph shows `feature/login` one commit
  ahead of `Start`, whose subject is `Add the login form`.
- [ ] In Terminal: `git -C ~/Desktop/perseus-smoke-14/tidy log -1 --format=%B | cat -A`
  shows the message byte for byte, the `#` line and the three trailing spaces included.
- [ ] `git -C ~/Desktop/perseus-smoke-14/tidy show --stat HEAD` lists `form.txt` and
  `typo.txt`, not `debug.txt`.
- [ ] The operation log (Cmd+Shift+L) has one entry, `Rebase 4 commits of feature/login
  interactively`; its command and output show no message text.
- [ ] Cmd+Z: the branch is back on `Fix the typo in the login error`, four commits ahead.
  `git log --oneline main..` in Terminal agrees.
- [ ] Reorder only (drag `debug printing` to the top) and `Rebase`. The four commits come
  back in the new order with their own messages. Cmd+Z.
- [ ] `Reword` `wip` to `More of the form` and `Rebase`: only that subject changed.
  Cmd+Z.
- [ ] `Rebase interactively onto main…` with nothing changed: `Rebase` runs and the
  branch is unchanged in content (it was already on `main`). Cmd+Z.

## 4. A stop in the middle

In `clash`, open `Rebase interactively from here…` on `Two` and drag `Three` below
`Two` (so `Three` is replayed first, on `Start`).

- [ ] Press `Rebase`. The conflict banner appears: `The rebase stopped.`, the conflicted
  file, and `Rebasing: commit 1 of 3.`
- [ ] Resolve `a.txt` by taking `Your commit` (so the commit keeps its change), stage it,
  press `Continue`. Either the next stop shows `Rebasing: commit 2 of 3.` (or 3 of 3), or
  the rebase finishes. No editor window opens at any point. (Taking `Branch being rebased
  onto` instead resolves to no change: Git then makes no commit there, and the commit
  goes.)
- [ ] Finish with `Continue` on each stop. `git -C ~/Desktop/perseus-smoke-14/clash log
  --format=%B topic` shows each message as it was, with no `# Conflicts` lines.
- [ ] Cmd+Z: the branch is back where it was.
- [ ] Again, set `Other file` to `Reword` with the message `Reworded while stopped`, keep
  the drag, and `Rebase`. On the stop press `Skip`, then `Continue` on any later stop.
  `Other file` carries the new message.
- [ ] Again, set `Other file` to `Squash` (it joins into `Two`, below it after the drag),
  keep the drag, and `Rebase`. Resolve and `Continue` the first stop; at the stop on
  `Two` the banner says `Rebasing: commit 2 of 3.` Press `Skip`: the confirmation adds
  `Skipping this commit also drops the commits squashed into it.` Skip it. The result has
  only `Three`; `b.txt` (from `Other file`) is not in it. Cmd+Z.
- [ ] Again with `Other file` squashed into `Two`. At the stop on `Two`, resolve `a.txt` by
  taking `Branch being rebased onto` (no change), mark it resolved, and press `Continue`.
  A question asks `Nothing is left of this commit. Continuing drops it and the commits
  squashed into it.` Cancel it: nothing ran, the banner still reads
  `Rebasing: commit 2 of 3.` Press `Continue` and confirm: the result has only `Three`;
  `b.txt` is not in it. Cmd+Z.
- [ ] Again with `Other file` squashed into `Two`. At the stop on `Two`, take
  `Your commit`, mark it resolved, type `By hand` in the commit box and press `Commit`.
  Then press `Continue`: nothing is asked. The result has `Three` and `By hand`, and
  `git -C ~/Desktop/perseus-smoke-14/clash show --stat HEAD` lists `b.txt` (the squashed
  commit folded into the one made by hand). Cmd+Z.
- [ ] At any stop, change a tracked file in Terminal without staging it
  (`echo x >> ~/Desktop/perseus-smoke-14/clash/a.txt` after resolving), then press
  `Continue`. Git refuses, and the app says
  `Stage your changes or discard them, then continue.`; the banner still shows the same
  step. Undo the change (`git -C ~/Desktop/perseus-smoke-14/clash checkout -- a.txt`) and
  `Continue`.
- [ ] Again, and on the first stop press `Abort`. The branch, the files and the graph are
  as before the rebase. `ls ~/Desktop/perseus-smoke-14/clash/.git` lists no
  `perseus-rebase` folder and no `rebase-merge` folder.

## 5. Refusals

- [ ] In `tidy`, change `base.txt` without committing, open `Rebase interactively onto
  main…`: the footer says `Commit or stash your changes first.` and `Rebase` is disabled.
  Undo the change. An untracked new file does not block it.
- [ ] Open the dialog, then in Terminal run
  `git -C ~/Desktop/perseus-smoke-14/tidy commit -q --allow-empty -m "Behind your back"`,
  then press `Rebase` in the dialog: the button reads `Rebasing…` for a moment, then the
  dialog itself says `The branch changed since you opened this. Open it again.`, stays
  open with the lines, actions and typed messages as they were, and nothing ran.
  While `Rebasing…` shows, nothing in the dialog can be changed and Cancel is disabled.
- [ ] In `long`, right-click `Commit 1`: the dialog says
  `That is more than 200 commits. GitPerseus rebases up to 200 interactively.` and offers no
  `Rebase`.
- [ ] Make a merge in `tidy` (`git -C ~/Desktop/perseus-smoke-14/tidy merge -q --no-ff
  --no-edit main` after a commit on `main`), then right-click the merge commit:
  `Rebase interactively from here…` is disabled with `These commits include a merge.
  GitPerseus does not rebase merges interactively.` Choosing it on a commit below the merge
  shows the same sentence in the dialog.
- [ ] While the `clash` rebase is stopped (section 4), opening the dialog from either
  menu shows `A rebase is in progress. Continue or abort it first.` and no `Rebase`.

## 6. Speed

- [ ] In `long`, right-click `Commit 51` (200 commits). The dialog opens in well under a
  second. Holding Alt+Down moves a line through the list without lag; holding Down moves
  the focus without lag; typing `s` and `p` on lines answers at once.

## 7. Your own Git settings

In `tidy`, set these in the repository only, then repeat section 3's first run:

```sh
cd ~/Desktop/perseus-smoke-14/tidy
git config rebase.autoSquash true
git config rebase.autoStash true
git config rebase.updateRefs true
git config rebase.missingCommitsCheck error
git config rebase.abbreviateCommands true
git config rebase.instructionFormat "%s %an"
git config core.commentChar ";"
git config commit.cleanup strip
git config core.editor false
git config sequence.editor false
git config rebase.rebaseMerges true
```

- [ ] The result is what the dialog showed, the `#` line and trailing spaces included,
  and no editor runs (`false` would fail the rebase if one did).
- [ ] What the run overrides, for that run only: `commit.cleanup` (verbatim, so the
  message is kept as typed), `rebase.updateRefs` (off: other branches pointing into the
  range are not moved, as the dialog did not show them), `rebase.autoSquash` and
  `rebase.autoStash` (off: `--no-autosquash`, `--no-autostash`), `rebase.rebaseMerges`
  (off: `--no-rebase-merges`), and the editors
  (`GIT_SEQUENCE_EDITOR` and `GIT_EDITOR` are the app's). The others are left as you set
  them. Remove the settings afterwards: `git config --remove-section rebase; git config
  --unset core.commentChar; git config --unset commit.cleanup; git config --unset
  core.editor; git config --unset sequence.editor`.
- [ ] A `commit-msg` hook that appends a line (`printf 'echo Signed >> "$1"\n' >
  .git/hooks/commit-msg && chmod +x .git/hooks/commit-msg`) runs for a reworded commit,
  as Git runs it: the message gains its line. Remove the hook afterwards.
- [ ] A `commit-msg` hook that refuses: `printf '#!/bin/sh\ntest -e .git/accept || exit 1\n' >
  .git/hooks/commit-msg && chmod +x .git/hooks/commit-msg`. Open `Rebase interactively
  from here…` on `debug printing`. Drag `Fix the typo…` by its handle down one place, so it
  sits between `wip` and `Add login form`, and set it `Squash`; in the joined field under
  `Add login form` type `Form and typo`. Set `wip` `Reword` with the message
  `More of the form`. Press `Rebase`. The dialog stays open, its lines as you sent them,
  and shows under the list `Git could not commit the message you typed: a hook or signing
  refused it. The rebase is still in progress: continue to try again, or abort it.` Press
  Escape: it asks `Discard the messages you typed?` with `The rebase Git began stays in
  progress: continue or abort it in the conflict banner. The messages you typed here are
  lost.`; it does not say the rebase is cancelled. Press `Discard`. The banner says
  `A hook or signing refused the message you typed for this commit, which Git made with
  its old message: Continue to try the message again, Skip to keep the commit with its old
  message, or Abort to end the rebase.` Press `Continue`: the same sentence again, and
  nothing is asked. Run `touch ~/Desktop/perseus-smoke-14/tidy/.git/accept` and press
  `Continue` until the rebase finishes. `git log --format=%s main..` shows
  `More of the form` and `Form and typo`, and `git show --stat` of `Form and typo` lists
  `typo.txt`. Cmd+Z, then `rm .git/hooks/commit-msg .git/accept`.
- [ ] The same refusal when Git did not fast-forward the commit (an earlier line changed):
  `printf '#!/bin/sh\ngrep -q OK "$1" || test -e .git/accept || exit 1\n' >
  .git/hooks/commit-msg && chmod +x .git/hooks/commit-msg` (it lets through a message with
  `OK` in it). Open `Rebase interactively from here…` on `debug printing`, set
  `debug printing` `Reword` with the message `Debug printing OK` and `wip` `Reword` with
  the message `More of the form`, and press `Rebase`. The dialog shows the same sentence as
  above; close it with Escape and `Discard`. The banner says the same refusal sentence.
  Press `Continue`: the same sentence again, and nothing is asked. Run
  `touch ~/Desktop/perseus-smoke-14/tidy/.git/accept` and press `Continue`. The rebase
  finishes, and `git log --format=%s main..` shows `Fix the typo in the login error`,
  `More of the form`, `Add login form`, `Debug printing OK`. Cmd+Z, then
  `rm .git/hooks/commit-msg .git/accept`.
- [ ] **Needs a real signing key** (skip it if you have none; do not make one for this):
  in `tidy`, `git config commit.gpgSign true` (with your usual `user.signingKey`, and
  `gpg.format` if you sign with SSH). Reword one commit and squash two others, `Rebase`.
  `git -C ~/Desktop/perseus-smoke-14/tidy log --show-signature -3` shows a good signature
  on each rewritten commit, and the messages are as the dialog showed. Then
  `git config --unset commit.gpgSign`.

## 8. Both streams at one stop

This runs the interactive rebase and the conflict editor together. It needs FileMerge
(Xcode's `opendiff`), as the conflict-resolution list does.

- [ ] In Terminal: `git -C ~/Desktop/perseus-smoke-14/clash config merge.tool opendiff`.
- [ ] In `clash`, open `Rebase interactively from here…` on `Two`, drag `Three` below
  `Two`, set `Other file` to `Squash` (it joins into `Two`) and type `Two and other` in
  the joined field. Press `Rebase`. The banner reads `The rebase stopped.` and
  `Rebasing: commit 1 of 3.`
- [ ] Open `a.txt` from the working changes. The block's line reads
  `Take branch being rebased onto · Take your commit · Take both · Take both, your commit
  first`. Press `Take your commit`: only that block changes. Press Cmd+Z: the block is
  back. Press `Side by side`: the panes are headed `Branch being rebased onto` and
  `Your commit`. Press `◂ Take` in the right pane, then `Save and mark resolved`.
- [ ] Press `Continue`. The next stop is on `Two` (`Rebasing: commit 2 of 3.`). Open
  `a.txt` and press `Open in opendiff`. In FileMerge choose the right side for each
  difference, save and quit. The editor closes and the app's notice reads
  `opendiff closed. Git marked a.txt resolved.`; the step list has `Merge tool: a.txt`.
- [ ] Press `Continue`. The rebase finishes; no question is asked and no editor window
  opens. `git -C ~/Desktop/perseus-smoke-14/clash log --format=%B -2` shows
  `Two and other` as typed and `Three`; `git show --stat HEAD` lists `b.txt`.
- [ ] The operation log holds the rebase's runs with no message text, and one
  `git mergetool` entry.
- [ ] Cmd+Z once: the whole rebase is undone and `topic` is back on `Three` as it was
  before section 8. Then
  `git -C ~/Desktop/perseus-smoke-14/clash config --unset merge.tool`.

When done, delete `~/Desktop/perseus-smoke-14`.

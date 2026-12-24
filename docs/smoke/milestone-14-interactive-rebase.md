# Milestone 14 smoke check: interactive rebase

This checks what only the real window shows of the interactive rebase dialog: the two
ways in from the menus and the palette, each action, reordering by drag and by keys, the
messages reaching Git exactly as typed, a conflict in the middle with `Continue`, `Skip`
and `Abort`, undo, the refusals, the speed with 200 commits, and which of your own Git
settings the run overrides. It takes about forty minutes. Tick each box when you see what
it describes. If something looks different, write down what you saw next to the step.

You need:

- memegit built: in the project folder, `npm ci && npm run tauri build` (see
  `README.md`). The app is `target/release/bundle/macos/memegit.app`; start it by
  double-clicking it in Finder or from the Dock, not from a terminal. Revert
  `src-tauri/Cargo.toml` afterwards if the build changed it.
- Three small repositories made for this session. Copy these lines into Terminal as they
  are. They set the repositories' own `user.name` and `user.email`, so your global Git
  settings are not used or changed.

  ```sh
  mkdir -p ~/Desktop/memegit-smoke-14 && cd ~/Desktop/memegit-smoke-14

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

Open `tidy`, `clash` and `long` in memegit (File > Open, or drag each folder onto the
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
- [ ] Right-click `origin/main` and the tag list (if any): each offers
  `Rebase interactively onto NAME…`.
- [ ] Cmd+K, type `interactively`. Two rows: `Rebase feature/login interactively from…`
  and `Rebase feature/login interactively onto…`. Choose the first: the commits of the
  branch are listed, newest first, as `short id subject`. Type `form`: only
  `Add login form` stays. Press Enter: the dialog opens from that commit, holding two
  lines. Cancel.
- [ ] Choose the second palette row: the branches, remote branches and tags are listed.
  Choose `main`: the dialog opens onto `main`. Cancel.
- [ ] Right-click the `Start` commit in `clash` after switching `clash` to a detached
  HEAD (`git -C ~/Desktop/memegit-smoke-14/clash switch -q --detach topic`):
  `Rebase interactively from here…` is disabled and says `HEAD is not on a branch.
  Switch to a branch to rebase its commits interactively.` Switch
  back: `git -C ~/Desktop/memegit-smoke-14/clash switch -q topic`.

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
- [ ] In Terminal: `git -C ~/Desktop/memegit-smoke-14/tidy log -1 --format=%B | cat -A`
  shows the message byte for byte, the `#` line and the three trailing spaces included.
- [ ] `git -C ~/Desktop/memegit-smoke-14/tidy show --stat HEAD` lists `form.txt` and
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
- [ ] Resolve `a.txt` (take either side), stage it, press `Continue`. Either the next
  stop shows `Rebasing: commit 2 of 3.` (or 3 of 3), or the rebase finishes. No editor
  window opens at any point.
- [ ] Finish with `Continue` on each stop. `git -C ~/Desktop/memegit-smoke-14/clash log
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
- [ ] Again, and on the first stop press `Abort`. The branch, the files and the graph are
  as before the rebase. `ls ~/Desktop/memegit-smoke-14/clash/.git` lists no
  `memegit-rebase` folder and no `rebase-merge` folder.

## 5. Refusals

- [ ] In `tidy`, change `base.txt` without committing, open `Rebase interactively onto
  main…`: the footer says `Commit or stash your changes first.` and `Rebase` is disabled.
  Undo the change. An untracked new file does not block it.
- [ ] Open the dialog, then in Terminal run
  `git -C ~/Desktop/memegit-smoke-14/tidy commit -q --allow-empty -m "Behind your back"`,
  then press `Rebase` in the dialog: the button reads `Rebasing…` for a moment, then the
  dialog itself says `The branch changed since you opened this. Open it again.`, stays
  open with the lines, actions and typed messages as they were, and nothing ran.
  While `Rebasing…` shows, nothing in the dialog can be changed and Cancel is disabled.
- [ ] In `long`, right-click `Commit 1`: the dialog says
  `That is more than 200 commits. memegit rebases up to 200 interactively.` and offers no
  `Rebase`.
- [ ] Make a merge in `tidy` (`git -C ~/Desktop/memegit-smoke-14/tidy merge -q --no-ff
  --no-edit main` after a commit on `main`), then right-click the merge commit:
  `Rebase interactively from here…` is disabled with `These commits include a merge.
  memegit does not rebase merges interactively.` Choosing it on a commit below the merge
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
cd ~/Desktop/memegit-smoke-14/tidy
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
- [ ] **Needs a real signing key** (skip it if you have none; do not make one for this):
  in `tidy`, `git config commit.gpgSign true` (with your usual `user.signingKey`, and
  `gpg.format` if you sign with SSH). Reword one commit and squash two others, `Rebase`.
  `git -C ~/Desktop/memegit-smoke-14/tidy log --show-signature -3` shows a good signature
  on each rewritten commit, and the messages are as the dialog showed. Then
  `git config --unset commit.gpgSign`.

When done, delete `~/Desktop/memegit-smoke-14`.
